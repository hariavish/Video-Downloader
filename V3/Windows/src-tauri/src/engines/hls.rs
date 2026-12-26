use crate::core::process_win::{spawn_in_job, OutputLine};
use crate::core::security::validate_download_url;
use crate::engines::direct::StreamHeaders;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tokio_util::sync::CancellationToken;

const MAX_PLAYLIST_BYTES: usize = 2 * 1024 * 1024;
const ALLOWED_PROTOCOLS: &str = "http,https,tcp,tls,crypto";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HlsErrorKind {
    Invalid,
    NotHls,
    Expired,
    Unreachable,
    Timeout,
    Drm,
    Live,
    TooLarge,
    Blocked,
}

#[derive(Debug, Error)]
#[error("{message}")]
pub struct HlsError {
    pub kind: HlsErrorKind,
    pub message: String,
}

impl HlsError {
    pub fn new(kind: HlsErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn is_retryable(&self) -> bool {
        matches!(self.kind, HlsErrorKind::Unreachable | HlsErrorKind::Timeout)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HlsVariant {
    pub index: usize,
    pub url: String,
    pub bandwidth: u64,
    pub avg_bandwidth: u64,
    pub width: u32,
    pub height: u32,
    pub fps: Option<u32>,
    pub codecs: String,
    pub video_codec: String,
    pub audio_codec: String,
    pub audio_group: String,
    pub audio_only: bool,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HlsAudioTrack {
    pub group_id: String,
    pub name: String,
    pub language: String,
    pub uri: Option<String>,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HlsEncryption {
    pub method: String,
    pub drm: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistKind {
    Master,
    Media,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HlsInfo {
    pub url: String,
    pub kind: PlaylistKind,
    pub variants: Vec<HlsVariant>,
    pub audio_tracks: Vec<HlsAudioTrack>,
    pub duration_secs: Option<f64>,
    pub live: bool,
    pub segment_count: usize,
    pub encryption: Option<HlsEncryption>,
    pub has_separate_audio: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HlsContainer {
    Mp4,
    Mkv,
    M4a,
    Mka,
}

impl HlsContainer {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::M4a => "m4a",
            Self::Mka => "mka",
        }
    }

    pub fn muxer(self) -> &'static str {
        match self {
            Self::Mp4 | Self::M4a => "mp4",
            Self::Mkv | Self::Mka => "matroska",
        }
    }
}

pub fn is_hls_url(raw_url: &str) -> bool {
    let Ok(u) = validate_download_url(raw_url) else {
        return false;
    };
    let lower = u.path().to_ascii_lowercase();
    lower.ends_with(".m3u8") || lower.contains(".m3u8/") || lower.contains(".m3u8;")
}

pub fn canonical_stream_url(raw_url: &str) -> String {
    match url::Url::parse(raw_url) {
        Ok(u) => format!(
            "{}://{}{}",
            u.scheme(),
            u.host_str().unwrap_or(""),
            u.path()
        ),
        Err(_) => raw_url.to_string(),
    }
}

pub fn parse_attr_list(s: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b',') {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key = s[key_start..i].trim().to_string();
        i += 1; // skip '='
        if i < bytes.len() && bytes[i] == b'"' {
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            map.insert(key, s[val_start..i].to_string());
            if i < bytes.len() {
                i += 1;
            }
        } else {
            let val_start = i;
            while i < bytes.len() && bytes[i] != b',' {
                i += 1;
            }
            map.insert(key, s[val_start..i].trim().to_string());
        }
    }
    map
}

fn split_codecs(codecs: &str) -> (String, String) {
    let mut video = String::new();
    let mut audio = String::new();
    for raw in codecs.split(',') {
        let p = raw.trim();
        let lower = p.to_ascii_lowercase();
        if video.is_empty()
            && (lower.starts_with("avc1")
                || lower.starts_with("avc3")
                || lower.starts_with("hvc1")
                || lower.starts_with("hev1")
                || lower.starts_with("dvh1")
                || lower.starts_with("dvhe")
                || lower.starts_with("av01")
                || lower.starts_with("vp09")
                || lower.starts_with("vp9")
                || lower.starts_with("vp08"))
        {
            video = p.to_string();
        } else if audio.is_empty()
            && (lower.starts_with("mp4a")
                || lower.starts_with("ac-3")
                || lower.starts_with("ec-3")
                || lower.starts_with("opus")
                || lower.starts_with("flac")
                || lower.starts_with("mp3")
                || lower.starts_with("alac"))
        {
            audio = p.to_string();
        }
    }
    (video, audio)
}

fn height_label(h: u32) -> String {
    if h >= 4320 {
        "8K".to_string()
    } else if h >= 2160 {
        "4K".to_string()
    } else {
        format!("{h}p")
    }
}

fn is_drm_key(attrs: &HashMap<String, String>) -> (bool, Option<String>) {
    let method = attrs
        .get("METHOD")
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_default();
    let fmt = attrs
        .get("KEYFORMAT")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "identity".to_string());
    if method == "NONE" {
        return (false, None);
    }
    if method.starts_with("SAMPLE-AES") {
        return (true, Some(format!("{method} (DRM) encryption")));
    }
    if fmt != "identity" {
        return (true, Some(format!("a DRM key system ({fmt})")));
    }
    (false, None)
}

pub fn parse_playlist(text: &str, base_url: &str) -> Result<HlsInfo, HlsError> {
    let clean = text.trim_start_matches('\u{FEFF}').trim();
    if !clean.starts_with("#EXTM3U") {
        return Err(HlsError::new(
            HlsErrorKind::NotHls,
            "This link is not an HLS playlist (it does not start with #EXTM3U).",
        ));
    }

    let base = url::Url::parse(base_url)
        .map_err(|_| HlsError::new(HlsErrorKind::Invalid, "Invalid playlist base URL."))?;
    let resolve = |u: &str| -> Result<String, HlsError> {
        let joined = base
            .join(u)
            .map_err(|_| HlsError::new(HlsErrorKind::Invalid, "Invalid stream URL in playlist."))?;
        Ok(joined.to_string())
    };

    let lines: Vec<&str> = clean.lines().map(str::trim).collect();
    let is_master = lines.iter().any(|l| l.starts_with("#EXT-X-STREAM-INF"));
    let mut encryption: Option<HlsEncryption> = None;

    let mut note_key = |attrs: HashMap<String, String>| {
        let method = attrs
            .get("METHOD")
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| "NONE".to_string());
        if method == "NONE" {
            return;
        }
        let (drm, reason) = is_drm_key(&attrs);
        if encryption.is_none() || drm {
            encryption = Some(HlsEncryption {
                method,
                drm,
                reason,
            });
        }
    };

    if is_master {
        let mut variants = Vec::new();
        let mut audio_tracks = Vec::new();
        let mut i = 0;

        while i < lines.len() {
            let l = lines[i];
            if let Some(rest) = l.strip_prefix("#EXT-X-MEDIA:") {
                let a = parse_attr_list(rest);
                if a.get("TYPE").map(|s| s.to_ascii_uppercase()).as_deref() == Some("AUDIO") {
                    let uri = match a.get("URI") {
                        Some(u) if !u.is_empty() => Some(resolve(u)?),
                        _ => None,
                    };
                    audio_tracks.push(HlsAudioTrack {
                        group_id: a.get("GROUP-ID").cloned().unwrap_or_default(),
                        name: a
                            .get("NAME")
                            .or_else(|| a.get("LANGUAGE"))
                            .cloned()
                            .unwrap_or_else(|| "audio".to_string()),
                        language: a.get("LANGUAGE").cloned().unwrap_or_default(),
                        uri,
                        is_default: a
                            .get("DEFAULT")
                            .map(|s| s.eq_ignore_ascii_case("YES"))
                            .unwrap_or(false),
                    });
                }
            } else if let Some(rest) = l.strip_prefix("#EXT-X-SESSION-KEY:") {
                note_key(parse_attr_list(rest));
            } else if let Some(rest) = l.strip_prefix("#EXT-X-STREAM-INF:") {
                let a = parse_attr_list(rest);
                let mut j = i + 1;
                while j < lines.len() && (lines[j].is_empty() || lines[j].starts_with('#')) {
                    j += 1;
                }
                if j >= lines.len() {
                    break;
                }
                let uri = lines[j];
                let (width, height) = a
                    .get("RESOLUTION")
                    .and_then(|r| r.split_once(['x', 'X']))
                    .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
                    .unwrap_or((0, 0));
                let codecs = a.get("CODECS").cloned().unwrap_or_default();
                let (video_codec, audio_codec) = split_codecs(&codecs);
                let bandwidth = a
                    .get("BANDWIDTH")
                    .and_then(|b| b.parse::<u64>().ok())
                    .unwrap_or(0);
                let avg_bandwidth = a
                    .get("AVERAGE-BANDWIDTH")
                    .and_then(|b| b.parse::<u64>().ok())
                    .unwrap_or(0);
                let audio_only = height == 0 && !audio_codec.is_empty() && video_codec.is_empty();
                let fps = a
                    .get("FRAME-RATE")
                    .and_then(|f| f.parse::<f64>().ok())
                    .map(|f| f.round() as u32)
                    .filter(|&f| f > 0);

                let label = if height > 0 {
                    height_label(height)
                } else if audio_only {
                    if bandwidth > 0 {
                        format!("Audio only ({} kbps)", (bandwidth + 500) / 1000)
                    } else {
                        "Audio only".to_string()
                    }
                } else if bandwidth > 0 {
                    format!("{} kbps", (bandwidth + 500) / 1000)
                } else {
                    "Stream".to_string()
                };

                variants.push(HlsVariant {
                    index: variants.len(),
                    url: resolve(uri)?,
                    bandwidth,
                    avg_bandwidth,
                    width,
                    height,
                    fps,
                    codecs,
                    video_codec,
                    audio_codec,
                    audio_group: a.get("AUDIO").cloned().unwrap_or_default(),
                    audio_only,
                    label,
                });
                i = j;
            }
            i += 1;
        }

        if variants.is_empty() {
            return Err(HlsError::new(
                HlsErrorKind::Invalid,
                "The playlist lists no playable streams.",
            ));
        }
        return Ok(HlsInfo {
            url: base_url.to_string(),
            kind: PlaylistKind::Master,
            variants,
            audio_tracks,
            duration_secs: None,
            live: false,
            segment_count: 0,
            encryption,
            has_separate_audio: false,
        });
    }

    let mut dur = 0.0f64;
    let mut segs = 0usize;
    let mut ended = false;
    for l in lines {
        if let Some(rest) = l.strip_prefix("#EXTINF:") {
            let num_part = rest.split(',').next().unwrap_or("0").trim();
            dur += num_part.parse::<f64>().unwrap_or(0.0);
            segs += 1;
        } else if l.starts_with("#EXT-X-ENDLIST") {
            ended = true;
        } else if let Some(rest) = l.strip_prefix("#EXT-X-KEY:") {
            note_key(parse_attr_list(rest));
        }
    }

    if segs == 0 {
        return Err(HlsError::new(
            HlsErrorKind::Invalid,
            "The playlist contains no media segments.",
        ));
    }

    Ok(HlsInfo {
        url: base_url.to_string(),
        kind: PlaylistKind::Media,
        variants: Vec::new(),
        audio_tracks: Vec::new(),
        duration_secs: Some(dur),
        live: !ended,
        segment_count: segs,
        encryption,
        has_separate_audio: false,
    })
}

pub async fn fetch_playlist_text(
    client: &reqwest::Client,
    raw_url: &str,
    headers: &StreamHeaders,
    timeout: Duration,
) -> Result<(String, String), HlsError> {
    let url = validate_download_url(raw_url).map_err(|_| {
        HlsError::new(
            HlsErrorKind::Blocked,
            "Only http(s) playlist links are supported.",
        )
    })?;
    let clean = headers.sanitized();
    let mut req = client.get(url.as_str()).timeout(timeout).header(
        reqwest::header::ACCEPT,
        "application/vnd.apple.mpegurl, application/x-mpegURL, */*",
    );
    if let Some(r) = clean.referer {
        req = req.header(reqwest::header::REFERER, r);
    }
    if let Some(ua) = clean.user_agent {
        req = req.header(reqwest::header::USER_AGENT, ua);
    }

    let resp = req.send().await.map_err(|e| {
        if e.is_timeout() {
            HlsError::new(HlsErrorKind::Timeout, "The server took too long to answer.")
        } else {
            HlsError::new(
                HlsErrorKind::Unreachable,
                format!("Could not reach the server: {e}"),
            )
        }
    })?;

    let st = resp.status().as_u16();
    if st == 401 || st == 403 {
        return Err(HlsError::new(
            HlsErrorKind::Expired,
            format!("Access denied (HTTP {st}). The link may have expired, or the stream needs a Referer."),
        ));
    }
    if st == 404 || st == 410 {
        return Err(HlsError::new(
            HlsErrorKind::Expired,
            format!("Playlist not found (HTTP {st}). The link may have expired."),
        ));
    }
    if !resp.status().is_success() {
        return Err(HlsError::new(
            HlsErrorKind::Unreachable,
            format!("The server answered HTTP {st}."),
        ));
    }

    let final_url = resp.url().to_string();
    let mut bytes = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let c = chunk.map_err(|e| HlsError::new(HlsErrorKind::Unreachable, e.to_string()))?;
        if bytes.len() + c.len() > MAX_PLAYLIST_BYTES {
            return Err(HlsError::new(
                HlsErrorKind::TooLarge,
                "The playlist is unexpectedly large, so it was not read.",
            ));
        }
        bytes.extend_from_slice(&c);
    }

    let text = String::from_utf8_lossy(&bytes).to_string();
    Ok((text, final_url))
}

pub async fn inspect_hls(
    client: &reqwest::Client,
    raw_url: &str,
    headers: &StreamHeaders,
    timeout: Duration,
) -> Result<HlsInfo, HlsError> {
    let (first_text, first_url) = fetch_playlist_text(client, raw_url, headers, timeout).await?;
    let mut top = parse_playlist(&first_text, &first_url)?;

    if top.kind == PlaylistKind::Master {
        top.variants.sort_by(|a, b| {
            b.height
                .cmp(&a.height)
                .then_with(|| b.bandwidth.cmp(&a.bandwidth))
        });
        for (idx, v) in top.variants.iter_mut().enumerate() {
            v.index = idx;
        }
        let probe_url = top.variants[0].url.clone();
        let (sub_text, sub_url) = fetch_playlist_text(client, &probe_url, headers, timeout).await?;
        let media = parse_playlist(&sub_text, &sub_url)?;
        if media.kind != PlaylistKind::Media {
            return Err(HlsError::new(
                HlsErrorKind::Invalid,
                "A stream entry points to another master playlist, which is not supported.",
            ));
        }
        top.duration_secs = media.duration_secs;
        top.live = media.live;
        top.segment_count = media.segment_count;
        if let Some(m_enc) = media.encryption {
            if top.encryption.is_none() || m_enc.drm {
                top.encryption = Some(m_enc);
            }
        }
    }

    if let Some(enc) = &top.encryption {
        if enc.drm {
            return Err(HlsError::new(
                HlsErrorKind::Drm,
                format!(
                    "This stream uses {}. Grabber does not download DRM-protected streams.",
                    enc.reason.as_deref().unwrap_or("DRM protection")
                ),
            ));
        }
    }
    if top.live {
        return Err(HlsError::new(
            HlsErrorKind::Live,
            "This is a live (or still-growing) stream. Grabber only downloads finished streams.",
        ));
    }

    top.has_separate_audio = top.variants.iter().any(|v| {
        !v.audio_group.is_empty()
            && top
                .audio_tracks
                .iter()
                .any(|t| t.group_id == v.audio_group && t.uri.is_some())
    });
    top.url = first_url;
    Ok(top)
}

pub fn quality_labels(info: &HlsInfo) -> Vec<String> {
    if info.kind == PlaylistKind::Media {
        return vec!["Best available".to_string()];
    }
    let mut seen = Vec::new();
    for v in &info.variants {
        if !seen.contains(&v.label) {
            seen.push(v.label.clone());
        }
    }
    seen
}

pub fn select_variant<'a>(info: &'a HlsInfo, quality: &str) -> Option<&'a HlsVariant> {
    if info.kind == PlaylistKind::Media {
        return None;
    }
    let q = quality.trim();
    if q.is_empty()
        || q.eq_ignore_ascii_case("best")
        || q.eq_ignore_ascii_case("best available")
        || q.eq_ignore_ascii_case("best quality")
    {
        return info.variants.first();
    }
    info.variants
        .iter()
        .filter(|v| v.label == q)
        .max_by_key(|v| v.bandwidth)
}

pub fn pick_audio_track<'a>(info: &'a HlsInfo, v: &HlsVariant) -> Option<&'a HlsAudioTrack> {
    if v.audio_group.is_empty() {
        return None;
    }
    let matching: Vec<&HlsAudioTrack> = info
        .audio_tracks
        .iter()
        .filter(|t| t.group_id == v.audio_group && t.uri.is_some())
        .collect();
    matching
        .iter()
        .copied()
        .find(|t| t.is_default)
        .or_else(|| matching.first().copied())
}

pub fn pick_container(v: Option<&HlsVariant>, preference: &str) -> HlsContainer {
    if v.map(|x| x.audio_only).unwrap_or(false) {
        let ac = v
            .map(|x| x.audio_codec.to_ascii_lowercase())
            .unwrap_or_default();
        return if ac.is_empty() || ac.starts_with("mp4a") {
            HlsContainer::M4a
        } else {
            HlsContainer::Mka
        };
    }
    if preference.eq_ignore_ascii_case("mkv") {
        return HlsContainer::Mkv;
    }
    let v_ok = v
        .map(|x| {
            let vc = x.video_codec.to_ascii_lowercase();
            vc.is_empty()
                || vc.starts_with("avc1")
                || vc.starts_with("avc3")
                || vc.starts_with("hvc1")
                || vc.starts_with("hev1")
                || vc.starts_with("av01")
                || vc.starts_with("vp09")
                || vc.starts_with("vp9")
        })
        .unwrap_or(true);
    let a_ok = v
        .map(|x| {
            let ac = x.audio_codec.to_ascii_lowercase();
            ac.is_empty()
                || ac.starts_with("mp4a")
                || ac.starts_with("ac-3")
                || ac.starts_with("ec-3")
                || ac.starts_with("opus")
                || ac.starts_with("flac")
                || ac.starts_with("mp3")
        })
        .unwrap_or(true);
    if v_ok && a_ok {
        HlsContainer::Mp4
    } else {
        HlsContainer::Mkv
    }
}

pub fn readrate_for_limit(limit_bps: u64, bandwidth_bits_per_sec: u64) -> Option<f64> {
    if limit_bps == 0 || bandwidth_bits_per_sec == 0 {
        return None;
    }
    let ratio = (limit_bps as f64 * 8.0) / (bandwidth_bits_per_sec as f64);
    Some(((ratio.clamp(0.05, 100.0)) * 1000.0).round() / 1000.0)
}

pub fn build_hls_ffmpeg_args(
    video_url: &str,
    audio_url: Option<&str>,
    headers: &StreamHeaders,
    part_path: &Path,
    container: HlsContainer,
    readrate: Option<f64>,
) -> Vec<String> {
    let clean = headers.sanitized();
    let push_input_opts = |args: &mut Vec<String>| {
        args.extend([
            "-protocol_whitelist".to_string(),
            ALLOWED_PROTOCOLS.to_string(),
            "-rw_timeout".to_string(),
            "30000000".to_string(),
            "-reconnect".to_string(),
            "1".to_string(),
            "-reconnect_streamed".to_string(),
            "1".to_string(),
            "-reconnect_delay_max".to_string(),
            "5".to_string(),
            "-seg_max_retry".to_string(),
            "3".to_string(),
        ]);
        if let Some(ua) = &clean.user_agent {
            args.push("-user_agent".to_string());
            args.push(ua.clone());
        }
        if let Some(r) = &clean.referer {
            args.push("-referer".to_string());
            args.push(r.clone());
        }
        if let Some(rr) = readrate {
            args.push("-readrate".to_string());
            args.push(rr.to_string());
        }
    };

    let mut args = vec![
        "-hide_banner".to_string(),
        "-nostdin".to_string(),
        "-v".to_string(),
        "warning".to_string(),
        "-nostats".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-stats_period".to_string(),
        "0.5".to_string(),
    ];
    push_input_opts(&mut args);
    args.push("-i".to_string());
    args.push(video_url.to_string());

    if let Some(au) = audio_url {
        push_input_opts(&mut args);
        args.push("-i".to_string());
        args.push(au.to_string());
    }

    if matches!(container, HlsContainer::M4a | HlsContainer::Mka) {
        args.extend(["-map".into(), "0:a:0".into(), "-vn".into()]);
    } else {
        args.extend([
            "-map".into(),
            "0:v:0?".into(),
            "-map".into(),
            if audio_url.is_some() {
                "1:a:0?".into()
            } else {
                "0:a?".into()
            },
        ]);
    }

    args.extend([
        "-sn".into(),
        "-dn".into(),
        "-c".into(),
        "copy".into(),
        "-f".into(),
        container.muxer().into(),
        "-y".into(),
        part_path.display().to_string(),
    ]);
    args
}

#[derive(Debug, Clone, Copy)]
pub struct FfProgress {
    pub out_time_secs: Option<f64>,
    pub total_size_bytes: Option<u64>,
    pub end: bool,
}

#[derive(Default)]
pub struct FfProgressParser {
    cur: HashMap<String, String>,
}

impl FfProgressParser {
    pub fn push(&mut self, line: &str) -> Option<FfProgress> {
        let (k, v) = line.split_once('=')?;
        let key = k.trim().to_string();
        let val = v.trim().to_string();
        self.cur.insert(key.clone(), val.clone());
        if key != "progress" {
            return None;
        }
        let us = self
            .cur
            .get("out_time_us")
            .or_else(|| self.cur.get("out_time_ms"))
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v / 1_000_000.0);
        let size = self
            .cur
            .get("total_size")
            .and_then(|s| s.parse::<u64>().ok());
        let snap = FfProgress {
            out_time_secs: us,
            total_size_bytes: size,
            end: val == "end",
        };
        self.cur.clear();
        Some(snap)
    }
}

pub fn has_segment_failure(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("failed to open segment") || lower.contains("error when loading first segment")
}

pub fn classify_ffmpeg_error(stderr: &str) -> (String, bool) {
    let s = stderr.to_ascii_lowercase();
    if s.contains("http error 401")
        || s.contains("http error 403")
        || s.contains("server returned 401")
        || s.contains("server returned 403")
    {
        return (
            "Access denied (HTTP 401/403). The link may have expired, or the stream needs a Referer.".into(),
            false,
        );
    }
    if s.contains("http error 404")
        || s.contains("http error 410")
        || s.contains("server returned 404")
    {
        return (
            "A playlist or segment was not found (HTTP 404). The link may have expired.".into(),
            false,
        );
    }
    if s.contains("protocol not on whitelist") {
        return (
            "The playlist tried to use a blocked protocol, so the download was stopped for safety."
                .into(),
            false,
        );
    }
    if s.contains("unsafe file extension") || s.contains("detected unsafe") {
        return (
            "FFmpeg refused a segment type for safety reasons.".into(),
            false,
        );
    }
    if s.contains("invalid data found") || s.contains("moov atom") {
        return ("The stream data is invalid or incomplete.".into(), false);
    }
    if s.contains("could not write header") || s.contains("not currently supported in container") {
        return (
            "These codecs cannot be stored in the chosen container.".into(),
            false,
        );
    }
    if s.contains("failed to open segment") || s.contains("error when loading first segment") {
        return (
            "A video segment could not be downloaded (connection lost or the server stopped serving it).".into(),
            true,
        );
    }
    if s.contains("timed out")
        || s.contains("connection reset")
        || s.contains("connection refused")
        || s.contains("network is unreachable")
        || s.contains("end of file")
        || s.contains("i/o error")
    {
        return (
            "Network problem while downloading (connection lost or timed out).".into(),
            true,
        );
    }
    let tail: String = stderr
        .lines()
        .rev()
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" ");
    let msg = if tail.trim().is_empty() {
        "FFmpeg failed.".to_string()
    } else {
        tail.trim().chars().take(300).collect()
    };
    (msg, true)
}

#[derive(Debug)]
pub struct HlsRunOutcome {
    pub success: bool,
    pub segment_failed: bool,
    pub cancelled: bool,
    pub stderr: String,
}

/// Runs FFmpeg for an HLS download inside a Win32 Job Object, monitoring `-progress pipe:1`
/// and aborting immediately on `has_segment_failure` or `cancel`.
pub async fn run_ffmpeg_hls<F, R>(
    ffmpeg_path: &Path,
    args: &[String],
    duration_secs: Option<f64>,
    cancel: CancellationToken,
    register_proc: R,
    mut on_progress: F,
) -> Result<HlsRunOutcome, String>
where
    R: FnOnce(Arc<crate::core::process_win::ManagedProcess>),
    F: FnMut(f64, u64, u64, Option<u64>),
{
    let prog = ffmpeg_path.display().to_string();
    let mut spawned = spawn_in_job(&prog, args, None).map_err(|e| e.to_string())?;
    let proc_handle = Arc::clone(&spawned.handle);
    register_proc(Arc::clone(&proc_handle));

    let mut parser = FfProgressParser::default();
    let mut stderr_buf = String::new();
    let mut segment_failed = false;
    let mut cancelled = false;
    let mut last_sample: Option<(std::time::Instant, u64, f64)> = None;

    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => {
                cancelled = true;
                proc_handle.terminate_tree();
                break;
            }
            item = spawned.output_rx.recv() => item,
        };
        let Some(line_msg) = next else {
            break;
        };
        match line_msg {
            OutputLine::Stderr(line) => {
                if has_segment_failure(&line) && !segment_failed {
                    segment_failed = true;
                    proc_handle.terminate_tree();
                }
                let lower = line.to_ascii_lowercase();
                if !lower.contains("keepalive request failed")
                    && !lower.contains("retrying with new connection")
                    && stderr_buf.len() < 4096
                {
                    stderr_buf.push_str(&line);
                    stderr_buf.push('\n');
                }
            }
            OutputLine::Stdout(line) => {
                if let Some(snap) = parser.push(&line) {
                    let bytes = snap.total_size_bytes.unwrap_or(0);
                    let now = std::time::Instant::now();
                    let mut speed_bps = 0u64;
                    let mut eta_secs = None;
                    let mut pct = 0.0;

                    if let (Some(out_t), Some(dur)) = (snap.out_time_secs, duration_secs) {
                        if dur > 0.0 {
                            pct = ((out_t / dur) * 100.0).clamp(0.0, 99.0);
                        }
                        if let Some((prev_t, prev_b, prev_media)) = last_sample {
                            let dt = now.duration_since(prev_t).as_secs_f64();
                            if dt >= 0.9 {
                                speed_bps = ((bytes.saturating_sub(prev_b)) as f64 / dt) as u64;
                                let media_rate = (out_t - prev_media) / dt;
                                if media_rate > 0.01 && dur > out_t {
                                    eta_secs = Some(((dur - out_t) / media_rate).round() as u64);
                                }
                                last_sample = Some((now, bytes, out_t));
                            }
                        } else {
                            last_sample = Some((now, bytes, out_t));
                        }
                    } else if bytes > 0 {
                        if let Some((prev_t, prev_b, _)) = last_sample {
                            let dt = now.duration_since(prev_t).as_secs_f64();
                            if dt >= 0.9 {
                                speed_bps = ((bytes.saturating_sub(prev_b)) as f64 / dt) as u64;
                                last_sample = Some((now, bytes, 0.0));
                            }
                        } else {
                            last_sample = Some((now, bytes, 0.0));
                        }
                    }
                    on_progress(pct, bytes, speed_bps, eta_secs);
                }
            }
        }
    }

    let status = tokio::task::spawn_blocking(move || proc_handle.wait_blocking())
        .await
        .map_err(|e| e.to_string())?;

    Ok(HlsRunOutcome {
        success: status.success && !segment_failed && !cancelled,
        segment_failed,
        cancelled,
        stderr: stderr_buf,
    })
}
