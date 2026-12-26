use crate::core::process_win::{
    spawn_in_job, spawn_in_job_with_limit, ManagedProcess, OutputLine, JSON_MAX_LINE_BYTES,
};
use crate::core::security::{
    redact_secrets, sanitize_filename_stem, validate_custom_format_expr, validate_download_url,
    validate_ytdlp_extra_args,
};
use crate::db::repository::{
    FormatDetailMeta, LinkMetadata, OutputKind, PlaylistEntryMeta, QualityOptionMeta,
};
use crate::engines::probe::{effective_format_height, height_to_label};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalUrlInfo {
    pub canonical_url: String,
    pub platform: String,
    pub video_id: String,
    pub playlist_id: String,
    pub is_combined_video_playlist: bool,
}

pub fn quality_to_height(quality: &str) -> Option<u32> {
    let s = quality.trim().to_ascii_lowercase();
    if s.is_empty() || s == "best" || s == "best available" || s == "max" || s == "source" {
        return None;
    }
    if s == "8k" || s == "4320p" || s == "4320" {
        return Some(4320);
    }
    if s == "4k" || s == "2160p" || s == "2160" || s == "uhd" {
        return Some(2160);
    }
    if s == "2k" || s == "1440p" || s == "1440" || s == "qhd" {
        return Some(1440);
    }
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok().filter(|&n| n >= 144)
}

pub fn canonicalize_url(raw_url: &str) -> CanonicalUrlInfo {
    let Ok(mut u) = url::Url::parse(raw_url.trim()) else {
        return CanonicalUrlInfo {
            canonical_url: raw_url.to_string(),
            platform: "web".to_string(),
            video_id: raw_url.to_string(),
            playlist_id: String::new(),
            is_combined_video_playlist: false,
        };
    };

    let host = u
        .host_str()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_ascii_lowercase();

    if host == "youtu.be" || host.ends_with("youtube.com") || host.ends_with("youtube-nocookie.com")
    {
        let mut video_id = String::new();
        if host == "youtu.be" {
            video_id = u
                .path()
                .trim_start_matches('/')
                .split('/')
                .next()
                .unwrap_or("")
                .to_string();
        } else if u.path() == "/watch" {
            for (k, v) in u.query_pairs() {
                if k == "v" {
                    video_id = v.to_string();
                    break;
                }
            }
        } else {
            let parts: Vec<&str> = u.path().trim_start_matches('/').split('/').collect();
            if parts.len() >= 2 && ["shorts", "live", "embed", "v"].contains(&parts[0]) {
                video_id = parts[1].to_string();
            }
        }

        let mut playlist_id = String::new();
        for (k, v) in u.query_pairs() {
            if k == "list" {
                playlist_id = v.to_string();
                break;
            }
        }

        let is_combined =
            !video_id.is_empty() && !playlist_id.is_empty() && !playlist_id.starts_with("RD");
        let canonical_url = if !video_id.is_empty() {
            format!("https://www.youtube.com/watch?v={video_id}")
        } else if !playlist_id.is_empty() {
            format!("https://www.youtube.com/playlist?list={playlist_id}")
        } else {
            format!(
                "{}://{}{}",
                u.scheme(),
                u.host_str().unwrap_or(""),
                u.path()
            )
        };

        return CanonicalUrlInfo {
            canonical_url,
            platform: "youtube".to_string(),
            video_id,
            playlist_id,
            is_combined_video_playlist: is_combined,
        };
    }

    // Strip common tracking query params on generic websites.
    let kept_pairs: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| {
            !matches!(
                k.as_ref(),
                "si" | "pp"
                    | "feature"
                    | "utm_source"
                    | "utm_medium"
                    | "utm_campaign"
                    | "utm_content"
            )
        })
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    if kept_pairs.is_empty() {
        u.set_query(None);
    } else {
        let mut pairs = u.query_pairs_mut();
        pairs.clear();
        for (k, v) in kept_pairs {
            pairs.append_pair(&k, &v);
        }
    }
    let clean = u.to_string();
    CanonicalUrlInfo {
        canonical_url: clean.clone(),
        platform: if host.is_empty() { "web".into() } else { host },
        video_id: clean,
        playlist_id: String::new(),
        is_combined_video_playlist: false,
    }
}

pub fn build_format_sort(height: Option<u32>, format_ext: &str) -> String {
    let mut parts = Vec::new();
    if let Some(h) = height {
        parts.push(format!("res:{h}"));
    } else {
        parts.push("res".to_string());
    }

    if format_ext.eq_ignore_ascii_case("webm") {
        parts.push("vcodec:vp9".to_string());
        parts.push("vext:webm".to_string());
        parts.push("acodec:opus".to_string());
        parts.push("aext:webm".to_string());
    } else if format_ext.eq_ignore_ascii_case("mkv") {
        // Let MKV muxer keep highest quality stream with best audio regardless of codec.
    } else {
        // For MP4 up to 1080p prefer H.264 for wide player compatibility; for 2K/4K/8K or Best allow VP9/AV1.
        if height.is_some_and(|h| h <= 1080) {
            parts.push("vcodec:h264".to_string());
        }
        parts.push("vext:mp4".to_string());
        parts.push("acodec:aac".to_string());
        parts.push("aext:m4a".to_string());
    }
    parts.join(",")
}

pub fn build_ytdlp_check_args(raw_url: &str, timeout_secs: u64) -> Result<Vec<String>, String> {
    let url = validate_download_url(raw_url).map_err(|e| e.to_string())?;
    let canon = canonicalize_url(url.as_str());
    let playlist_flag = if !canon.playlist_id.is_empty()
        || raw_url.to_ascii_lowercase().contains("/playlist")
        || raw_url.to_ascii_lowercase().contains("/watch_videos")
    {
        "--yes-playlist"
    } else {
        "--no-playlist"
    };
    Ok(vec![
        "--dump-single-json".to_string(),
        "--flat-playlist".to_string(),
        "--no-warnings".to_string(),
        playlist_flag.to_string(),
        "--socket-timeout".to_string(),
        timeout_secs.clamp(5, 120).to_string(),
        "--".to_string(),
        url.to_string(),
    ])
}

#[derive(Debug, Clone, Default)]
pub struct YtdlpRuntimeOptions {
    pub proxy_url: Option<String>,
    pub cookie_file: Option<std::path::PathBuf>,
    pub cookies_from_browser: Option<String>,
    pub custom_format_expr: Option<String>,
    pub embed_metadata: bool,
    pub embed_thumbnail: bool,
    pub embed_chapters: bool,
    pub fragment_concurrency: Option<u32>,
    pub audio_bitrate_kbps: Option<u32>,
}

pub struct YtdlpDownloadParams<'a> {
    pub url: &'a str,
    pub temp_dir: &'a Path,
    pub ffmpeg_path: Option<&'a Path>,
    pub output_kind: OutputKind,
    pub quality: &'a str,
    pub format_ext: &'a str,
    pub save_subtitles: bool,
    pub limit_rate: Option<&'a str>,
    pub socket_timeout_secs: u64,
    pub extra_args: &'a [String],
}

/// Builds safe argument vector for `yt-dlp`, keeping all partial/intermediate files strictly
/// inside `temp_dir`, enabling `--continue`, and placing `--` before the validated URL.
pub fn build_ytdlp_download_args(params: &YtdlpDownloadParams<'_>) -> Result<Vec<String>, String> {
    build_ytdlp_download_args_with_options(params, &YtdlpRuntimeOptions::default())
}

pub fn build_ytdlp_download_args_with_options(
    params: &YtdlpDownloadParams<'_>,
    opts: &YtdlpRuntimeOptions,
) -> Result<Vec<String>, String> {
    let url = validate_download_url(params.url).map_err(|e| e.to_string())?;
    let safe_extra = validate_ytdlp_extra_args(params.extra_args).map_err(|e| e.to_string())?;
    let custom_f = match opts.custom_format_expr.as_deref() {
        Some(expr) if !expr.trim().is_empty() => {
            Some(validate_custom_format_expr(expr).map_err(|e| e.to_string())?)
        }
        _ => None,
    };

    let out_template = params.temp_dir.join("%(id)s.%(ext)s");
    let mut args = vec![
        "--newline".to_string(),
        "--continue".to_string(),
        "--progress".to_string(),
        "--progress-template".to_string(),
        "download:GRABBER_PROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s".to_string(),
        "--no-playlist".to_string(),
        "--no-warnings".to_string(),
        "--socket-timeout".to_string(),
        params.socket_timeout_secs.clamp(5, 300).to_string(),
        "--retries".to_string(),
        "0".to_string(),
        "--no-overwrites".to_string(),
        "--paths".to_string(),
        format!("temp:{}", params.temp_dir.display()),
        "-o".to_string(),
        out_template.display().to_string(),
        "--print".to_string(),
        "after_move:GRABBER_FILEPATH:%(filepath)s".to_string(),
    ];

    if cfg!(windows) {
        args.push("--windows-filenames".to_string());
    }
    if let Some(ff) = params.ffmpeg_path.filter(|p| p.is_file()) {
        args.push("--ffmpeg-location".to_string());
        args.push(ff.display().to_string());
    }
    if let Some(limit) = params.limit_rate.filter(|s| !s.trim().is_empty()) {
        args.push("--limit-rate".to_string());
        args.push(limit.trim().to_string());
    }
    if let Some(px) = opts
        .proxy_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--proxy".to_string());
        args.push(px.to_string());
    }
    if let Some(cf) = opts.cookie_file.as_deref().filter(|p| p.is_file()) {
        args.push("--cookies".to_string());
        args.push(cf.display().to_string());
    } else if let Some(br) = opts
        .cookies_from_browser
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--cookies-from-browser".to_string());
        args.push(br.to_string());
    }
    if let Some(fc) = opts.fragment_concurrency.filter(|&n| n > 1 && n <= 8) {
        args.push("-N".to_string());
        args.push(fc.to_string());
    }
    if opts.embed_metadata {
        args.push("--embed-metadata".to_string());
    }
    if opts.embed_thumbnail {
        args.push("--embed-thumbnail".to_string());
    }
    if opts.embed_chapters {
        args.push("--embed-chapters".to_string());
    }

    args.extend(safe_extra);

    match params.output_kind {
        OutputKind::Audio => {
            let afmt = if params.format_ext.is_empty() {
                "m4a"
            } else {
                params.format_ext
            };
            let selector = custom_f.unwrap_or_else(|| {
                if afmt.eq_ignore_ascii_case("webm") || afmt.eq_ignore_ascii_case("opus") {
                    "bestaudio[ext=webm]/bestaudio/best".to_string()
                } else {
                    "bestaudio[ext=m4a]/bestaudio/best".to_string()
                }
            });
            let aq = opts
                .audio_bitrate_kbps
                .filter(|&b| (64..=320).contains(&b))
                .map(|b| format!("{b}K"))
                .unwrap_or_else(|| "0".to_string());
            args.extend([
                "-f".to_string(),
                selector,
                "-x".to_string(),
                "--audio-format".to_string(),
                afmt.to_string(),
                "--audio-quality".to_string(),
                aq,
            ]);
        }
        OutputKind::Video => {
            let ext = if params.format_ext.is_empty() {
                "mp4"
            } else {
                params.format_ext
            };
            let sort = build_format_sort(quality_to_height(params.quality), ext);
            let selector = custom_f.unwrap_or_else(|| {
                if ext.eq_ignore_ascii_case("webm") {
                    "bv*[ext=webm]+ba[ext=webm]/bv*+ba/b".to_string()
                } else {
                    "bv*+ba/b".to_string()
                }
            });
            args.extend([
                "-f".to_string(),
                selector,
                "-S".to_string(),
                sort,
                "--merge-output-format".to_string(),
                ext.to_string(),
            ]);
            if params.save_subtitles {
                args.extend([
                    "--write-subs".to_string(),
                    "--write-auto-subs".to_string(),
                    "--sub-langs".to_string(),
                    "en.*,en".to_string(),
                ]);
                if params.ffmpeg_path.is_some_and(|p| p.is_file()) {
                    args.push("--embed-subs".to_string());
                }
            }
        }
    }

    args.push("--".to_string());
    args.push(url.to_string());
    Ok(args)
}

#[derive(Debug, Clone, Copy)]
pub struct YtdlpProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
}

pub fn parse_progress_template(line: &str) -> Option<YtdlpProgress> {
    let idx = line.find("GRABBER_PROG|")?;
    let fields: Vec<&str> = line[idx..].trim().split('|').collect();
    if fields.len() < 6 {
        return None;
    }
    let parse_u64 = |s: &str| -> Option<u64> {
        let t = s.trim();
        if t.is_empty() || t == "None" || t == "NA" {
            return None;
        }
        t.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.round() as u64)
    };

    let downloaded_bytes = parse_u64(fields[1]).unwrap_or(0);
    let total_bytes = parse_u64(fields[2]).or_else(|| parse_u64(fields[3]));
    let speed_bps = parse_u64(fields[4]).unwrap_or(0);
    let eta_secs = parse_u64(fields[5]);

    Some(YtdlpProgress {
        downloaded_bytes,
        total_bytes,
        speed_bps,
        eta_secs,
    })
}

pub fn classify_ytdlp_error(stderr: &str) -> (String, String, bool) {
    let s = stderr.to_ascii_lowercase();
    if s.contains("unsupported url") {
        return (
            "unsupported_url".into(),
            "This website or link format is not supported.".into(),
            false,
        );
    }
    if s.contains("private video")
        || s.contains("sign in to confirm")
        || s.contains("login required")
    {
        return (
            "auth_required".into(),
            "This video is private or requires sign-in.".into(),
            false,
        );
    }
    if s.contains("video unavailable")
        || s.contains("this video is not available")
        || s.contains("has been removed")
        || s.contains("http error 404")
        || s.contains("http error 410")
    {
        return (
            "unavailable".into(),
            "This video is unavailable or has been removed.".into(),
            false,
        );
    }
    if s.contains("http error 401") || s.contains("http error 403") {
        return (
            "access_denied".into(),
            "Access denied by the server (HTTP 401/403).".into(),
            false,
        );
    }
    if s.contains("ffmpeg is not installed")
        || s.contains("ffmpeg not found")
        || s.contains("ffprobe and ffmpeg not found")
        || s.contains("merging formats") && s.contains("ffmpeg")
    {
        return (
            "missing_ffmpeg".into(),
            "FFmpeg is missing. Repair tools to download and merge video and audio.".into(),
            false,
        );
    }
    if s.contains("drm") {
        return (
            "drm_protected".into(),
            "This video uses DRM protection and cannot be downloaded.".into(),
            false,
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
        "Download failed.".to_string()
    } else {
        tail.trim().chars().take(280).collect()
    };
    ("network_or_ytdlp_error".into(), msg, true)
}

#[derive(Debug)]
pub struct YtdlpCheckInfo {
    pub title: Option<String>,
    pub uploader: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_secs: Option<i64>,
    pub metadata: LinkMetadata,
}

const STANDARD_LADDER: &[(u32, &str, &str)] = &[
    (4320, "4320p", "4320p (8K)"),
    (2160, "2160p", "2160p (4K / UHD)"),
    (1440, "1440p", "1440p (2K / QHD)"),
    (1080, "1080p", "1080p (Full HD)"),
    (720, "720p", "720p (HD)"),
    (480, "480p", "480p"),
    (360, "360p", "360p"),
    (240, "240p", "240p"),
    (144, "144p", "144p"),
];

fn normalize_resolution_tier(eff_h: u32) -> u32 {
    for &(std_h, _, _) in STANDARD_LADDER {
        let diff = (eff_h as i64 - std_h as i64).abs();
        if diff <= (std_h as i64 / 20).max(4) {
            return std_h;
        }
    }
    eff_h
}

fn estimate_format_bytes(f: &serde_json::Value, duration_secs: Option<f64>) -> Option<i64> {
    if let Some(sz) = f
        .get("filesize")
        .and_then(|v| v.as_i64())
        .or_else(|| f.get("filesize_approx").and_then(|v| v.as_i64()))
        .filter(|&b| b > 0)
    {
        return Some(sz);
    }
    let dur = duration_secs.filter(|&d| d > 0.0)?;
    let kbps = f
        .get("tbr")
        .and_then(|v| v.as_f64())
        .or_else(|| f.get("vbr").and_then(|v| v.as_f64()))
        .or_else(|| f.get("abr").and_then(|v| v.as_f64()))
        .filter(|&b| b > 0.0)?;
    Some(((kbps * 1000.0 / 8.0) * dur).round() as i64)
}

fn build_ytdlp_detailed_formats(parsed: &serde_json::Value) -> Vec<FormatDetailMeta> {
    let duration = parsed.get("duration").and_then(|v| v.as_f64());
    let Some(formats) = parsed.get("formats").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut details = Vec::new();
    for f in formats {
        let format_id = f
            .get("format_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if format_id.is_empty() {
            continue;
        }
        let vcodec = f
            .get("vcodec")
            .and_then(|v| v.as_str())
            .unwrap_or("none")
            .to_string();
        let acodec = f
            .get("acodec")
            .and_then(|v| v.as_str())
            .unwrap_or("none")
            .to_string();
        if vcodec == "none" && acodec == "none" {
            continue;
        }
        let ext = f
            .get("ext")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if ext == "mhtml" {
            continue;
        }
        let h = f.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
        let w = f.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
        let resolution = match (w, h) {
            (Some(width), Some(height)) if width > 0 && height > 0 => format!("{width}x{height}"),
            _ if vcodec == "none" => "Audio only".to_string(),
            _ => f
                .get("resolution")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown")
                .to_string(),
        };
        let fps = f.get("fps").and_then(|v| v.as_f64());
        let hdr = f
            .get("dynamic_range")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty() && *s != "SDR")
            .map(str::to_string);
        let tbr_kbps = f.get("tbr").and_then(|v| v.as_f64());
        let filesize_bytes = estimate_format_bytes(f, duration);
        details.push(FormatDetailMeta {
            format_id,
            ext,
            resolution,
            height: h,
            fps,
            vcodec,
            acodec,
            hdr,
            tbr_kbps,
            filesize_bytes,
        });
    }
    details.reverse();
    details.truncate(40);
    details
}

fn build_ytdlp_quality_options(
    parsed: &serde_json::Value,
) -> (Vec<QualityOptionMeta>, Vec<u32>, Vec<String>) {
    let duration = parsed.get("duration").and_then(|v| v.as_f64());
    // Track per (tier, ext_bucket): ext_bucket in {"mp4", "webm"}
    let mut video_by_tier_mp4: BTreeMap<u32, i64> = BTreeMap::new();
    let mut video_by_tier_webm: BTreeMap<u32, i64> = BTreeMap::new();
    let mut seen_tiers: BTreeSet<u32> = BTreeSet::new();
    let mut best_audio_m4a: Option<i64> = None;
    let mut best_audio_webm: Option<i64> = None;
    let mut best_audio_any: Option<i64> = None;

    if let Some(formats) = parsed.get("formats").and_then(|v| v.as_array()) {
        for f in formats {
            let vcodec = f.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
            let acodec = f.get("acodec").and_then(|v| v.as_str()).unwrap_or("none");
            let ext = f.get("ext").and_then(|v| v.as_str()).unwrap_or("");
            let est = estimate_format_bytes(f, duration);

            if vcodec == "none" && acodec != "none" {
                if let Some(sz) = est {
                    best_audio_any = Some(best_audio_any.map_or(sz, |p| p.max(sz)));
                    if ext.eq_ignore_ascii_case("m4a")
                        || ext.eq_ignore_ascii_case("mp4")
                        || acodec.contains("mp4a")
                    {
                        best_audio_m4a = Some(best_audio_m4a.map_or(sz, |p| p.max(sz)));
                    }
                    if ext.eq_ignore_ascii_case("webm") || acodec.contains("opus") {
                        best_audio_webm = Some(best_audio_webm.map_or(sz, |p| p.max(sz)));
                    }
                }
            } else if vcodec != "none" {
                let raw_h = f
                    .get("height")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u32)
                    .unwrap_or(0);
                let raw_w = f
                    .get("width")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u32)
                    .unwrap_or(0);
                let eff_h = effective_format_height(raw_w, raw_h);
                if eff_h >= 144 {
                    let tier = normalize_resolution_tier(eff_h);
                    seen_tiers.insert(tier);
                    let video_only_est = est.unwrap_or(0);
                    let target_map = if ext.eq_ignore_ascii_case("webm") {
                        &mut video_by_tier_webm
                    } else {
                        &mut video_by_tier_mp4
                    };
                    let prev = target_map.get(&tier).copied().unwrap_or(0);
                    if video_only_est > prev || !target_map.contains_key(&tier) {
                        target_map.insert(tier, video_only_est);
                    }
                }
            }
        }
    }

    // Fallback for extractors that omit `formats` but provide top-level `width`/`height`
    if seen_tiers.is_empty() {
        let top_h = parsed
            .get("height")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32)
            .unwrap_or(0);
        let top_w = parsed
            .get("width")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32)
            .unwrap_or(0);
        let eff = effective_format_height(top_w, top_h);
        if eff >= 144 {
            let tier = normalize_resolution_tier(eff);
            seen_tiers.insert(tier);
            if let Some(sz) = estimate_format_bytes(parsed, duration) {
                video_by_tier_mp4.insert(tier, sz);
            }
        }
    }

    let audio_m4a = best_audio_m4a.or(best_audio_any).unwrap_or(0);
    let audio_webm = best_audio_webm.or(best_audio_any).unwrap_or(0);

    let estimates_for_tier = |tier: u32| -> (Option<i64>, BTreeMap<String, i64>) {
        let mut by_ext = BTreeMap::new();
        let v_mp4 = video_by_tier_mp4
            .get(&tier)
            .copied()
            .filter(|&b| b > 0)
            .or_else(|| video_by_tier_webm.get(&tier).copied().filter(|&b| b > 0));
        let v_webm = video_by_tier_webm
            .get(&tier)
            .copied()
            .filter(|&b| b > 0)
            .or(v_mp4);

        if let Some(vm) = v_mp4 {
            let total = vm + audio_m4a;
            by_ext.insert("mp4".to_string(), total);
            by_ext.insert("mkv".to_string(), vm + best_audio_any.unwrap_or(audio_m4a));
        }
        if let Some(vw) = v_webm {
            by_ext.insert("webm".to_string(), vw + audio_webm);
        }
        let default_est = by_ext
            .get("mp4")
            .copied()
            .or_else(|| by_ext.values().next().copied());
        (default_est, by_ext)
    };

    let available_heights: Vec<u32> = seen_tiers.iter().copied().rev().collect();
    let max_seen_height = available_heights.first().copied();

    let (best_est, best_by_ext) = max_seen_height
        .map(estimates_for_tier)
        .unwrap_or((estimate_format_bytes(parsed, duration), BTreeMap::new()));

    let mut out = vec![QualityOptionMeta {
        id: "best".to_string(),
        label: match max_seen_height {
            Some(h) => format!("Best available ({})", height_to_label(h)),
            None => "Best available".to_string(),
        },
        height: max_seen_height,
        output_kind: OutputKind::Video,
        estimate_bytes: best_est,
        format_ext: "mp4".to_string(),
        estimates_by_ext: best_by_ext,
    }];

    for &tier in &available_heights {
        let label = STANDARD_LADDER
            .iter()
            .find(|(h, _, _)| *h == tier)
            .map(|(_, _, lbl)| (*lbl).to_string())
            .unwrap_or_else(|| format!("{tier}p"));
        let (est, by_ext) = estimates_for_tier(tier);
        out.push(QualityOptionMeta {
            id: format!("{tier}p"),
            label,
            height: Some(tier),
            output_kind: OutputKind::Video,
            estimate_bytes: est,
            format_ext: "mp4".to_string(),
            estimates_by_ext: by_ext,
        });
    }

    let unavailable_qualities: Vec<String> = if available_heights.is_empty() {
        Vec::new()
    } else {
        STANDARD_LADDER
            .iter()
            .filter(|(h, _, _)| !seen_tiers.contains(h))
            .map(|(_, _, lbl)| (*lbl).to_string())
            .collect()
    };

    let mut audio_by_ext = BTreeMap::new();
    if let Some(m4a) = best_audio_m4a.or(best_audio_any) {
        audio_by_ext.insert("m4a".to_string(), m4a);
    }
    if let Some(webm) = best_audio_webm.or(best_audio_any) {
        audio_by_ext.insert("opus".to_string(), webm);
    }
    if let Some(dur) = duration.filter(|&d| d > 0.0) {
        // Re-encoded audio rough bitrate estimate for MP3 (~192 kbps) / FLAC (~850 kbps) / WAV (1411 kbps)
        audio_by_ext.insert("mp3".to_string(), ((192_000.0 / 8.0) * dur).round() as i64);
        audio_by_ext.insert("flac".to_string(), ((850_000.0 / 8.0) * dur).round() as i64);
        audio_by_ext.insert(
            "wav".to_string(),
            ((1_411_200.0 / 8.0) * dur).round() as i64,
        );
    } else if let Some(any) = best_audio_any {
        audio_by_ext.entry("mp3".to_string()).or_insert(any);
    }

    out.push(QualityOptionMeta {
        id: "best".to_string(),
        label: "Best audio quality".to_string(),
        height: None,
        output_kind: OutputKind::Audio,
        estimate_bytes: audio_by_ext.get("m4a").copied().or(best_audio_any),
        format_ext: "m4a".to_string(),
        estimates_by_ext: audio_by_ext,
    });

    (out, available_heights, unavailable_qualities)
}

pub fn parse_ytdlp_check_json(raw_url: &str, parsed: &serde_json::Value) -> YtdlpCheckInfo {
    let canon = canonicalize_url(raw_url);
    let title = parsed
        .get("title")
        .and_then(|v| v.as_str())
        .map(sanitize_filename_stem)
        .or_else(|| {
            parsed
                .get("title")
                .and_then(|v| v.as_str())
                .map(str::to_string)
        });

    let uploader = parsed
        .get("channel")
        .or_else(|| parsed.get("uploader"))
        .or_else(|| parsed.get("playlist_uploader"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let thumbnail_url = parsed
        .get("thumbnail")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            parsed
                .get("thumbnails")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.last())
                .and_then(|t| t.get("url"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });

    let duration_secs = parsed
        .get("duration")
        .and_then(|v| v.as_f64())
        .map(|d| d.round() as i64);

    let subtitles_available = parsed
        .get("subtitles")
        .and_then(|v| v.as_object())
        .is_some_and(|m| !m.is_empty())
        || parsed
            .get("automatic_captions")
            .and_then(|v| v.as_object())
            .is_some_and(|m| !m.is_empty());

    let raw_entries = parsed.get("entries").and_then(|v| v.as_array());
    let is_playlist =
        parsed.get("_type").and_then(|v| v.as_str()) == Some("playlist") || raw_entries.is_some();

    let mut entries = Vec::new();
    if let Some(arr) = raw_entries {
        for (pos, entry) in arr.iter().enumerate() {
            let idx = (pos + 1) as i64;
            let entry_title = entry
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Untitled video")
                .to_string();
            let entry_id = entry
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let raw_entry_url = entry
                .get("webpage_url")
                .or_else(|| entry.get("url"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let entry_url =
                if raw_entry_url.starts_with("http://") || raw_entry_url.starts_with("https://") {
                    raw_entry_url
                } else if !entry_id.is_empty() && canon.platform == "youtube" {
                    format!("https://www.youtube.com/watch?v={entry_id}")
                } else {
                    String::new()
                };

            let lower_title = entry_title.to_ascii_lowercase();
            let unavailable = entry_url.is_empty()
                || lower_title == "[private video]"
                || lower_title == "[deleted video]"
                || lower_title == "[unavailable video]";

            let entry_dur = entry
                .get("duration")
                .and_then(|v| v.as_f64())
                .map(|d| d.round() as i64);
            let entry_uploader = entry
                .get("channel")
                .or_else(|| entry.get("uploader"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let entry_thumb = entry
                .get("thumbnail")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or_else(|| {
                    entry
                        .get("thumbnails")
                        .and_then(|v| v.as_array())
                        .and_then(|a| a.last())
                        .and_then(|t| t.get("url"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                });

            entries.push(PlaylistEntryMeta {
                index: idx,
                id: if entry_id.is_empty() {
                    format!("entry-{idx}")
                } else {
                    entry_id
                },
                url: entry_url,
                title: entry_title,
                duration_secs: entry_dur,
                uploader: entry_uploader,
                thumbnail_url: entry_thumb,
                unavailable,
            });
        }
    }

    let (quality_options, available_heights, unavailable_qualities) =
        build_ytdlp_quality_options(parsed);
    let detailed_formats = build_ytdlp_detailed_formats(parsed);

    let metadata = LinkMetadata {
        is_playlist,
        playlist_title: if is_playlist { title.clone() } else { None },
        is_combined_video_playlist: canon.is_combined_video_playlist,
        entries,
        quality_options,
        available_heights,
        unavailable_qualities,
        detailed_formats,
        subtitles_available,
        platform: canon.platform,
        canonical_video_id: canon.video_id,
        playlist_id: canon.playlist_id,
    };

    YtdlpCheckInfo {
        title,
        uploader,
        thumbnail_url,
        duration_secs,
        metadata,
    }
}

pub async fn run_ytdlp_check<R>(
    ytdlp_path: &Path,
    raw_url: &str,
    timeout_secs: u64,
    cancel: CancellationToken,
    register_proc: R,
) -> Result<YtdlpCheckInfo, (String, String, String, bool)>
where
    R: FnOnce(Arc<ManagedProcess>),
{
    run_ytdlp_check_with_options(
        ytdlp_path,
        raw_url,
        timeout_secs,
        &YtdlpRuntimeOptions::default(),
        cancel,
        register_proc,
    )
    .await
}

pub async fn run_ytdlp_check_with_options<R>(
    ytdlp_path: &Path,
    raw_url: &str,
    timeout_secs: u64,
    opts: &YtdlpRuntimeOptions,
    cancel: CancellationToken,
    register_proc: R,
) -> Result<YtdlpCheckInfo, (String, String, String, bool)>
where
    R: FnOnce(Arc<ManagedProcess>),
{
    let mut args = build_ytdlp_check_args(raw_url, timeout_secs)
        .map_err(|m| ("invalid_url".into(), m.clone(), m, false))?;
    // Insert proxy / cookies safely before `--` URL delimiter
    let mut prefix = Vec::new();
    if let Some(px) = opts
        .proxy_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        prefix.push("--proxy".to_string());
        prefix.push(px.to_string());
    }
    if let Some(cf) = opts.cookie_file.as_deref().filter(|p| p.is_file()) {
        prefix.push("--cookies".to_string());
        prefix.push(cf.display().to_string());
    } else if let Some(br) = opts
        .cookies_from_browser
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        prefix.push("--cookies-from-browser".to_string());
        prefix.push(br.to_string());
    }
    if !prefix.is_empty() {
        let pos = args.iter().position(|a| a == "--").unwrap_or(args.len());
        args.splice(pos..pos, prefix);
    }
    let prog = ytdlp_path.display().to_string();
    let mut spawned = spawn_in_job_with_limit(&prog, &args, None, JSON_MAX_LINE_BYTES)
        .map_err(|e| ("spawn_failed".into(), e.to_string(), e.to_string(), false))?;
    let proc_handle = Arc::clone(&spawned.handle);
    register_proc(Arc::clone(&proc_handle));

    let mut stdout_buf = String::new();
    let mut stderr_buf = String::new();
    let mut stdout_truncated = false;

    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => {
                proc_handle.terminate_tree();
                return Err(("cancelled".into(), "Link check was cancelled.".into(), String::new(), false));
            }
            item = spawned.output_rx.recv() => item,
        };
        let Some(msg) = next else {
            break;
        };
        match msg {
            OutputLine::Stdout(l) => {
                if l.len() >= JSON_MAX_LINE_BYTES {
                    stdout_truncated = true;
                }
                if stdout_buf.len() + l.len() <= JSON_MAX_LINE_BYTES + 4096 {
                    stdout_buf.push_str(&l);
                    stdout_buf.push('\n');
                } else {
                    stdout_truncated = true;
                }
            }
            OutputLine::Stderr(l) => {
                if stderr_buf.len() < 4096 {
                    stderr_buf.push_str(&l);
                    stderr_buf.push('\n');
                }
            }
        }
    }

    let status = tokio::task::spawn_blocking(move || proc_handle.wait_blocking())
        .await
        .map_err(|e| ("process_wait".into(), e.to_string(), e.to_string(), true))?;

    if !status.success {
        let (code, msg, retryable) = classify_ytdlp_error(&stderr_buf);
        let safe_stderr = redact_secrets(stderr_buf.trim());
        let details = if safe_stderr.is_empty() {
            format!(
                "yt-dlp exited with code {:?} and produced no error text.",
                status.exit_code
            )
        } else {
            format!(
                "yt-dlp exited with code {:?}:\n{safe_stderr}",
                status.exit_code
            )
        };
        return Err((code, msg, details, retryable));
    }

    if stdout_truncated {
        return Err((
            "metadata_too_large".into(),
            "This link returned more metadata than the safe memory limit permits.".into(),
            format!("yt-dlp JSON output exceeded {} bytes.", JSON_MAX_LINE_BYTES),
            false,
        ));
    }

    let parsed: serde_json::Value = serde_json::from_str(stdout_buf.trim()).map_err(|e| {
        (
            "metadata_parse".into(),
            "Could not read information for this link.".into(),
            format!("JSON parse failed: {e}"),
            false,
        )
    })?;

    Ok(parse_ytdlp_check_json(raw_url, &parsed))
}

#[derive(Debug)]
pub struct YtdlpDownloadSuccess {
    pub temp_output_path: String,
}

pub async fn run_ytdlp_download<F, R>(
    ytdlp_path: &Path,
    params: &YtdlpDownloadParams<'_>,
    cancel: CancellationToken,
    register_proc: R,
    on_progress: F,
) -> Result<YtdlpDownloadSuccess, (String, String, String, bool)>
where
    R: FnOnce(Arc<ManagedProcess>),
    F: FnMut(f64, u64, Option<u64>, u64, Option<u64>),
{
    run_ytdlp_download_with_options(
        ytdlp_path,
        params,
        &YtdlpRuntimeOptions::default(),
        cancel,
        register_proc,
        on_progress,
    )
    .await
}

pub async fn run_ytdlp_download_with_options<F, R>(
    ytdlp_path: &Path,
    params: &YtdlpDownloadParams<'_>,
    opts: &YtdlpRuntimeOptions,
    cancel: CancellationToken,
    register_proc: R,
    mut on_progress: F,
) -> Result<YtdlpDownloadSuccess, (String, String, String, bool)>
where
    R: FnOnce(Arc<ManagedProcess>),
    F: FnMut(f64, u64, Option<u64>, u64, Option<u64>),
{
    let args = build_ytdlp_download_args_with_options(params, opts)
        .map_err(|m| ("invalid_args".into(), m.clone(), m, false))?;
    let prog = ytdlp_path.display().to_string();
    let mut spawned = spawn_in_job(&prog, &args, Some(params.temp_dir))
        .map_err(|e| ("spawn_failed".into(), e.to_string(), e.to_string(), false))?;
    let proc_handle = Arc::clone(&spawned.handle);
    register_proc(Arc::clone(&proc_handle));

    let mut stderr_buf = String::new();
    let mut reported_path: Option<String> = None;
    let mut finished_bytes: u64 = 0;
    let mut last_dl: u64 = 0;
    let mut last_tot: u64 = 0;
    let mut max_pct: f64 = 0.0;

    let mut handle_line = |raw: &str| {
        let line = raw.trim();
        if line.is_empty() {
            return;
        }
        if let Some(p) = line.strip_prefix("GRABBER_FILEPATH:") {
            reported_path = Some(p.trim().to_string());
            return;
        }
        if let Some(pt) = parse_progress_template(line) {
            if last_dl > 0 && pt.downloaded_bytes < last_dl / 2 {
                finished_bytes += last_tot.max(last_dl);
            }
            last_dl = pt.downloaded_bytes;
            if let Some(t) = pt.total_bytes {
                last_tot = t;
            }
            let cum_done = finished_bytes + pt.downloaded_bytes;
            let cum_total = pt.total_bytes.map(|t| finished_bytes + t);
            if let Some(tot) = cum_total {
                if tot > 0 {
                    let pct = ((cum_done as f64 / tot as f64) * 100.0).clamp(0.0, 99.0);
                    if pct > max_pct {
                        max_pct = pct;
                    }
                }
            }
            on_progress(max_pct, cum_done, cum_total, pt.speed_bps, pt.eta_secs);
        }
    };

    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => {
                proc_handle.terminate_tree();
                return Err(("cancelled".into(), "Download was cancelled.".into(), redact_secrets(&stderr_buf), false));
            }
            item = spawned.output_rx.recv() => item,
        };
        let Some(msg) = next else {
            break;
        };
        match msg {
            OutputLine::Stdout(l) => handle_line(&l),
            OutputLine::Stderr(l) => {
                if l.contains("GRABBER_PROG|") || l.contains("GRABBER_FILEPATH:") {
                    handle_line(&l);
                } else if stderr_buf.len() < 4096 {
                    stderr_buf.push_str(&l);
                    stderr_buf.push('\n');
                }
            }
        }
    }

    let status = tokio::task::spawn_blocking(move || proc_handle.wait_blocking())
        .await
        .map_err(|e| {
            (
                "process_wait".into(),
                redact_secrets(&e.to_string()),
                redact_secrets(&stderr_buf),
                true,
            )
        })?;

    if !status.success {
        let (code, msg, retryable) = classify_ytdlp_error(&stderr_buf);
        let safe_stderr = redact_secrets(stderr_buf.trim());
        return Err((code, redact_secrets(&msg), safe_stderr, retryable));
    }

    let out_path = reported_path.ok_or_else(|| {
        (
            "missing_output".into(),
            "Download finished without producing a verified file path.".into(),
            redact_secrets(stderr_buf.trim()),
            false,
        )
    })?;

    Ok(YtdlpDownloadSuccess {
        temp_output_path: out_path,
    })
}
