use crate::core::security::{sanitize_filename_stem, validate_download_url};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

pub const DIRECT_EXTS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "mov", "avi", "mp3", "m4a", "aac", "opus", "ogg", "oga", "flac",
    "wav", "wmv", "flv", "ts",
];
pub const AUDIO_EXTS: &[&str] = &["mp3", "m4a", "aac", "opus", "ogg", "oga", "flac", "wav"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StreamHeaders {
    pub referer: Option<String>,
    pub user_agent: Option<String>,
}

impl StreamHeaders {
    pub fn sanitized(&self) -> Self {
        let clean = |s: &Option<String>, max: usize| -> Option<String> {
            let v = s.as_deref()?.trim();
            if v.is_empty()
                || v.len() > max
                || v.chars().any(|c| c == '\r' || c == '\n' || c == '\0')
            {
                return None;
            }
            Some(v.to_string())
        };
        let referer = clean(&self.referer, 2000).filter(|r| {
            let lower = r.to_ascii_lowercase();
            lower.starts_with("http://") || lower.starts_with("https://")
        });
        let user_agent = clean(&self.user_agent, 300);
        Self {
            referer,
            user_agent,
        }
    }
}

#[derive(Debug, Error)]
pub enum DirectError {
    #[error("{0}")]
    Invalid(String),
    #[error("Access denied or link expired (HTTP {status})")]
    Expired { status: u16 },
    #[error("That link opens a web page, not a media file.")]
    NotMedia,
    #[error("Could not reach the server: {0}")]
    Unreachable(String),
    #[error("The server took too long to answer.")]
    Timeout,
    #[error("Download cancelled")]
    Cancelled,
    #[error("Filesystem write error: {0}")]
    Io(#[from] std::io::Error),
}

impl DirectError {
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Unreachable(_) | Self::Timeout)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectInfo {
    pub url: String,
    pub filename: String,
    pub ext: String,
    pub size_bytes: Option<u64>,
    pub range_supported: bool,
    pub content_type: String,
    pub is_audio: bool,
    pub etag: String,
    #[serde(default)]
    pub last_modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PartialMeta {
    url: String,
    etag: String,
    #[serde(default)]
    last_modified: String,
    total_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
pub struct DirectProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
}

pub fn direct_ext(raw_url: &str) -> String {
    let Ok(u) = url::Url::parse(raw_url) else {
        return String::new();
    };
    let path = u.path();
    let Some(last_seg) = path.rsplit('/').next() else {
        return String::new();
    };
    let Some((_, ext)) = last_seg.rsplit_once('.') else {
        return String::new();
    };
    if (2..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        ext.to_ascii_lowercase()
    } else {
        String::new()
    }
}

pub fn is_direct_media_url(raw_url: &str) -> bool {
    let Ok(u) = validate_download_url(raw_url) else {
        return false;
    };
    if u.path().to_ascii_lowercase().contains(".m3u8") {
        return false;
    }
    let ext = direct_ext(u.as_str());
    DIRECT_EXTS.contains(&ext.as_str())
}

fn filename_from_headers(headers: &reqwest::header::HeaderMap, final_url: &str) -> String {
    let cd = headers
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let mut raw_name = String::new();
    if let Some(idx) = cd.to_ascii_lowercase().find("filename=") {
        let rest = &cd[idx + 9..];
        let trimmed = rest
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"');
        raw_name = trimmed.to_string();
    }

    if raw_name.is_empty() {
        if let Ok(u) = url::Url::parse(final_url) {
            if let Some(seg) = u
                .path_segments()
                .and_then(|mut s| s.rfind(|p| !p.is_empty()))
            {
                raw_name = seg.to_string();
            }
        }
    }

    let ext = direct_ext_from_name(&raw_name);
    let stem = if ext.is_empty() {
        sanitize_filename_stem(&raw_name)
    } else {
        let cut = raw_name.len().saturating_sub(ext.len() + 1);
        sanitize_filename_stem(&raw_name[..cut])
    };
    if ext.is_empty() {
        stem
    } else {
        format!("{stem}.{ext}")
    }
}

fn direct_ext_from_name(name: &str) -> String {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return String::new();
    };
    if (2..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        ext.to_ascii_lowercase()
    } else {
        String::new()
    }
}

fn apply_headers(
    mut req: reqwest::RequestBuilder,
    h: &StreamHeaders,
    range: Option<&str>,
    if_range: Option<&str>,
) -> reqwest::RequestBuilder {
    let clean = h.sanitized();
    if let Some(r) = clean.referer {
        req = req.header(reqwest::header::REFERER, r);
    }
    if let Some(ua) = clean.user_agent {
        req = req.header(reqwest::header::USER_AGENT, ua);
    }
    if let Some(rg) = range {
        req = req.header(reqwest::header::RANGE, rg);
    }
    if let Some(ir) = if_range {
        req = req.header(reqwest::header::IF_RANGE, ir);
    }
    req
}

fn parse_content_range(val: &str) -> Option<(u64, u64, Option<u64>)> {
    let trimmed = val.trim();
    let rest = trimmed
        .strip_prefix("bytes ")
        .or_else(|| trimmed.strip_prefix("BYTES "))?;
    let (range_part, total_part) = rest.split_once('/')?;
    let (start_s, end_s) = range_part.split_once('-')?;
    let start = start_s.trim().parse::<u64>().ok()?;
    let end = end_s.trim().parse::<u64>().ok()?;
    if end < start {
        return None;
    }
    let total = if total_part.trim() == "*" {
        None
    } else {
        Some(total_part.trim().parse::<u64>().ok()?)
    };
    Some((start, end, total))
}

fn parse_content_range_total(val: &str) -> Option<u64> {
    if let Some((_, _, total)) = parse_content_range(val) {
        return total;
    }
    let (_, total_part) = val.rsplit_once('/')?;
    total_part.trim().parse::<u64>().ok()
}

fn is_unexpected_text_or_error_content_type(ct: &str) -> bool {
    let lower = ct.to_ascii_lowercase();
    lower.starts_with("text/html")
        || lower.starts_with("application/xhtml")
        || lower.contains("json")
        || lower.starts_with("text/plain")
        || lower.starts_with("application/xml")
        || lower.starts_with("text/xml")
}

pub async fn inspect_direct(
    client: &reqwest::Client,
    raw_url: &str,
    headers: &StreamHeaders,
    timeout: Duration,
) -> Result<DirectInfo, DirectError> {
    let url = validate_download_url(raw_url).map_err(|e| DirectError::Invalid(e.to_string()))?;

    let mut resp = apply_headers(
        client.head(url.as_str()).timeout(timeout),
        headers,
        None,
        None,
    )
    .send()
    .await
    .map_err(map_reqwest_err)?;

    let st = resp.status().as_u16();
    if matches!(st, 405 | 501 | 403) {
        resp = apply_headers(
            client.get(url.as_str()).timeout(timeout),
            headers,
            Some("bytes=0-0"),
            None,
        )
        .send()
        .await
        .map_err(map_reqwest_err)?;
    }

    let code = resp.status().as_u16();
    if matches!(code, 401 | 403 | 404 | 410) {
        return Err(DirectError::Expired { status: code });
    }
    if !resp.status().is_success() && code != 206 {
        return Err(DirectError::Unreachable(format!(
            "The server answered HTTP {code}."
        )));
    }

    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if is_unexpected_text_or_error_content_type(&ct) {
        return Err(DirectError::NotMedia);
    }

    let final_url = resp.url().to_string();
    let cr_total = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range_total);
    let cl_total = resp
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n > 0);
    let size_bytes = cr_total.or(cl_total);

    let accept_ranges = resp
        .headers()
        .get(reqwest::header::ACCEPT_RANGES)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let range_supported = code == 206 || accept_ranges.to_ascii_lowercase().contains("bytes");
    let etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let last_modified = resp
        .headers()
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let filename = filename_from_headers(resp.headers(), &final_url);
    let ext = {
        let e = direct_ext_from_name(&filename);
        if !e.is_empty() {
            e
        } else {
            let e2 = direct_ext(url.as_str());
            if e2.is_empty() {
                "mp4".to_string()
            } else {
                e2
            }
        }
    };
    let final_filename = if direct_ext_from_name(&filename).is_empty() {
        format!("{filename}.{ext}")
    } else {
        filename
    };

    Ok(DirectInfo {
        url: final_url,
        filename: final_filename,
        is_audio: AUDIO_EXTS.contains(&ext.as_str()) || ct.starts_with("audio/"),
        ext,
        size_bytes,
        range_supported,
        content_type: ct,
        etag,
        last_modified,
    })
}

/// Downloads `info.url` into `part_path`, safely resuming from existing partial data ONLY when
/// `meta_path` matches the same URL/ETag and the server supports HTTP Range (`206`).
/// Checks for short-writes, supports live speed limits (`get_limit()`), and emits throttled progress.
pub async fn download_direct<F, L>(
    client: &reqwest::Client,
    info: &DirectInfo,
    part_path: &Path,
    headers: &StreamHeaders,
    cancel: CancellationToken,
    mut get_limit_bps: L,
    mut on_progress: F,
) -> Result<(u64, u64), DirectError>
where
    F: FnMut(DirectProgress),
    L: FnMut() -> u64,
{
    let meta_path = Path::new(&format!("{}.meta.json", part_path.display())).to_path_buf();
    let mut resume_from: u64 = 0;

    // BUG-02 protection: never silently resume a stale partial belonging to a different link or ETag.
    if info.range_supported && part_path.is_file() {
        let existing_len = fs::metadata(part_path).map(|m| m.len()).unwrap_or(0);
        if existing_len > 0 {
            let meta_ok = fs::read_to_string(&meta_path)
                .ok()
                .and_then(|s| serde_json::from_str::<PartialMeta>(&s).ok())
                .map(|m| {
                    m.url == info.url
                        && (info.etag.is_empty() || m.etag.is_empty() || m.etag == info.etag)
                        && (info.last_modified.is_empty()
                            || m.last_modified.is_empty()
                            || m.last_modified == info.last_modified)
                        && info.size_bytes.map(|sz| existing_len <= sz).unwrap_or(true)
                })
                .unwrap_or(false);

            if meta_ok {
                resume_from = existing_len;
            } else {
                let _ = fs::remove_file(part_path);
            }
        }
    }

    // If our verified partial is already the exact expected file size, verify via Range/416 or finish cleanly.
    if let Some(expected) = info.size_bytes {
        if resume_from == expected && expected > 0 {
            on_progress(DirectProgress {
                downloaded_bytes: expected,
                total_bytes: Some(expected),
                speed_bps: 0,
            });
            return Ok((expected, resume_from));
        }
    }

    let range_hdr = (resume_from > 0).then(|| format!("bytes={resume_from}-"));
    let if_range = if resume_from > 0 {
        if !info.etag.is_empty() {
            Some(info.etag.as_str())
        } else if !info.last_modified.is_empty() {
            Some(info.last_modified.as_str())
        } else {
            None
        }
    } else {
        None
    };

    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(DirectError::Cancelled),
        res = apply_headers(client.get(&info.url), headers, range_hdr.as_deref(), if_range).send() => {
            res.map_err(map_reqwest_err)?
        }
    };

    let code = resp.status().as_u16();
    if matches!(code, 401 | 403 | 404 | 410) {
        return Err(DirectError::Expired { status: code });
    }
    if code == 416 {
        // Range not satisfiable: safe ONLY if existing file matches known total size.
        if let (Some(expected), Ok(st)) = (info.size_bytes, fs::metadata(part_path)) {
            if st.len() == expected {
                return Ok((expected, st.len()));
            }
        }
        let _ = fs::remove_file(part_path);
        let _ = fs::remove_file(&meta_path);
        return Err(DirectError::Invalid(
            "The server rejected the resume offset (HTTP 416); partial file reset.".to_string(),
        ));
    }
    if !resp.status().is_success() {
        return Err(DirectError::Unreachable(format!(
            "The server answered HTTP {code}."
        )));
    }

    let get_ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if is_unexpected_text_or_error_content_type(get_ct) {
        return Err(DirectError::NotMedia);
    }

    let mut actually_resumed = false;
    let mut parsed_range_total: Option<u64> = None;
    if resume_from > 0 && code == 206 {
        let cr_val = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok());
        let Some((cr_start, _cr_end, cr_total)) = cr_val.and_then(parse_content_range) else {
            return Err(DirectError::Invalid(
                "The server sent HTTP 206 without a valid Content-Range header.".to_string(),
            ));
        };
        if cr_start != resume_from {
            return Err(DirectError::Invalid(format!(
                "The server resumed from byte {cr_start} instead of {resume_from}."
            )));
        }
        if let (Some(expected), Some(actual_tot)) = (info.size_bytes, cr_total) {
            if actual_tot != expected {
                let _ = fs::remove_file(part_path);
                let _ = fs::remove_file(&meta_path);
                return Err(DirectError::Invalid(
                    "Remote file size changed; reset partial download so it can restart cleanly."
                        .to_string(),
                ));
            }
        }
        actually_resumed = true;
        parsed_range_total = cr_total;
    } else if resume_from > 0 {
        // Server responded HTTP 200 instead of 206 (or ignored Range/If-Range): discard partial & restart from 0.
        resume_from = 0;
    }

    let total_bytes = if actually_resumed {
        parsed_range_total.or(info.size_bytes)
    } else {
        resp.headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&n| n > 0)
            .or(info.size_bytes)
    };

    let meta_json = serde_json::to_string(&PartialMeta {
        url: info.url.clone(),
        etag: info.etag.clone(),
        last_modified: info.last_modified.clone(),
        total_bytes,
    })
    .unwrap_or_default();
    fs::write(&meta_path, meta_json)?;

    let mut file = if actually_resumed {
        let mut f = OpenOptions::new().write(true).open(part_path)?;
        f.seek(SeekFrom::Start(resume_from))?;
        f
    } else {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(part_path)?
    };

    let mut done = resume_from;
    let mut window_start = Instant::now();
    let mut window_bytes: u64 = 0;
    let mut speed_bps: u64 = 0;
    let mut last_report = Instant::now() - Duration::from_secs(1);

    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = file.flush();
                return Err(DirectError::Cancelled);
            }
            item = stream.next() => item,
        };

        let Some(chunk_res) = next else {
            break;
        };
        let chunk = chunk_res.map_err(|e| DirectError::Unreachable(e.to_string()))?;

        // BUG-24 protection: write_all ensures short writes never silently corrupt output.
        file.write_all(&chunk)?;
        let len = chunk.len() as u64;
        done += len;
        window_bytes += len;

        let limit_bps = get_limit_bps();
        if limit_bps > 0 {
            let elapsed_ms = window_start.elapsed().as_millis() as f64;
            let due_ms = (window_bytes as f64 / limit_bps as f64) * 1000.0 - elapsed_ms;
            if due_ms > 5.0 {
                let sleep_dur = Duration::from_millis(due_ms.min(2000.0) as u64);
                tokio::select! {
                    _ = cancel.cancelled() => {
                        let _ = file.flush();
                        return Err(DirectError::Cancelled);
                    }
                    _ = tokio::time::sleep(sleep_dur) => {}
                }
            }
        }

        let elapsed = window_start.elapsed();
        if elapsed >= Duration::from_millis(300) {
            speed_bps = ((window_bytes as f64) / elapsed.as_secs_f64()) as u64;
        }
        if elapsed >= Duration::from_millis(1500) {
            window_start = Instant::now();
            window_bytes = 0;
        }

        if last_report.elapsed() >= Duration::from_millis(250) {
            last_report = Instant::now();
            on_progress(DirectProgress {
                downloaded_bytes: done,
                total_bytes,
                speed_bps,
            });
        }
    }

    file.flush()?;
    drop(file);

    on_progress(DirectProgress {
        downloaded_bytes: done,
        total_bytes: total_bytes.or(Some(done)),
        speed_bps: 0,
    });

    if let Some(expected) = total_bytes {
        if done < expected {
            return Err(DirectError::Unreachable(format!(
                "The connection ended early ({done} of {expected} bytes)."
            )));
        }
        if done > expected {
            let _ = fs::remove_file(part_path);
            let _ = fs::remove_file(&meta_path);
            return Err(DirectError::Invalid(format!(
                "Downloaded byte count ({done}) exceeded expected length ({expected})."
            )));
        }
    } else if done == 0 {
        return Err(DirectError::Unreachable(
            "The server returned 0 bytes.".to_string(),
        ));
    }

    let _ = fs::remove_file(&meta_path);
    Ok((done, resume_from))
}

fn map_reqwest_err(e: reqwest::Error) -> DirectError {
    if e.is_timeout() {
        DirectError::Timeout
    } else {
        DirectError::Unreachable(e.to_string())
    }
}
