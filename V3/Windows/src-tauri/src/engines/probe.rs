use crate::core::process_win::{spawn_in_job, OutputLine};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("The output file does not exist")]
    MissingFile,
    #[error("The downloaded file is empty (0 bytes)")]
    EmptyFile,
    #[error("The downloaded file could not be verified as valid media: {0}")]
    InvalidMedia(String),
    #[error("The output has no video stream")]
    MissingVideoStream,
    #[error("The output has no audio stream")]
    MissingAudioStream,
    #[error("The download is incomplete ({actual_secs:.0}s of {expected_secs:.0}s)")]
    IncompleteDuration {
        actual_secs: f64,
        expected_secs: f64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActualMediaInfo {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub resolution_label: Option<String>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub size_bytes: u64,
    pub duration_secs: Option<f64>,
    pub thumbnail_embedded: bool,
    pub ffprobe_verified: bool,
    #[serde(default)]
    pub verification_note: Option<String>,
    pub verified_at_ms: i64,
}

fn validate_container_magic_without_ffprobe(file_path: &Path) -> Result<(), ProbeError> {
    use std::io::Read;
    let mut f = fs::File::open(file_path).map_err(|_| ProbeError::MissingFile)?;
    let mut head = [0u8; 64];
    let n = f
        .read(&mut head)
        .map_err(|e| ProbeError::InvalidMedia(format!("Could not read downloaded file: {e}")))?;
    if n == 0 {
        return Err(ProbeError::EmptyFile);
    }
    let slice = &head[..n];
    let trimmed = String::from_utf8_lossy(slice)
        .trim_start()
        .to_ascii_lowercase();
    if trimmed.starts_with("<!doctype")
        || trimmed.starts_with("<html")
        || trimmed.starts_with("<script")
        || trimmed.starts_with("<?xml")
        || trimmed.starts_with('{')
        || trimmed.starts_with('[')
    {
        return Err(ProbeError::InvalidMedia(
            "Downloaded content appears to be HTML/JSON/XML instead of media (ffprobe unavailable)."
                .to_string(),
        ));
    }
    if n >= 2 && &slice[..2] == b"MZ" {
        return Err(ProbeError::InvalidMedia(
            "Refused executable PE header in media output.".to_string(),
        ));
    }
    if n >= 4 && &slice[..4] == b"\x7fELF" {
        return Err(ProbeError::InvalidMedia(
            "Refused executable ELF header in media output.".to_string(),
        ));
    }

    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let sig_ok = match ext.as_str() {
        "mp4" | "m4a" | "m4v" | "mov" => slice.windows(4).any(|w| w == b"ftyp"),
        "mkv" | "webm" => n >= 4 && slice[..4] == [0x1a, 0x45, 0xdf, 0xa3],
        "mp3" => {
            (n >= 3 && &slice[..3] == b"ID3")
                || (n >= 2 && slice[0] == 0xFF && (slice[1] & 0xE0) == 0xE0)
        }
        "aac" => {
            (n >= 2 && slice[0] == 0xFF && (slice[1] & 0xF6) == 0xF0)
                || slice.windows(4).any(|w| w == b"ftyp")
        }
        "ogg" | "oga" | "opus" => n >= 4 && &slice[..4] == b"OggS",
        "flac" => n >= 4 && &slice[..4] == b"fLaC",
        "wav" | "avi" => n >= 4 && &slice[..4] == b"RIFF",
        "flv" => n >= 3 && &slice[..3] == b"FLV",
        "ts" => slice[0] == 0x47,
        _ => true,
    };
    if !sig_ok {
        return Err(ProbeError::InvalidMedia(format!(
            "FFprobe is unavailable and '.{ext}' file failed container header verification."
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct VerifyExpectations {
    pub want_video: bool,
    pub want_audio: bool,
    pub expected_duration_secs: Option<f64>,
    pub min_duration_ratio: f64,
}

impl Default for VerifyExpectations {
    fn default() -> Self {
        Self {
            want_video: false,
            want_audio: false,
            expected_duration_secs: None,
            min_duration_ratio: 0.95,
        }
    }
}

pub fn height_to_label(height: u32) -> String {
    if height >= 4320 {
        "8K".to_string()
    } else if height >= 2160 {
        "4K".to_string()
    } else if height >= 1440 {
        "1440p".to_string()
    } else if height > 0 {
        format!("{height}p")
    } else {
        "Unknown".to_string()
    }
}

/// Computes effective resolution tier, accounting for portrait (e.g. 2160x3840 -> 2160)
/// and ultrawide (e.g. 3840x1600 -> 2160) aspect ratios.
pub fn effective_format_height(width: u32, height: u32) -> u32 {
    if height > 0 && width > 0 {
        if height > width {
            width
        } else {
            height.max(((width as f64) * 9.0 / 16.0).round() as u32)
        }
    } else {
        height
    }
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    disposition: Option<FfprobeDisposition>,
    tags: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct FfprobeDisposition {
    attached_pic: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
    size: Option<String>,
}

/// Probes `file_path` using `ffprobe` (if available) inside a Win32 Job Object with timeout.
pub async fn probe_media(
    ffprobe_path: Option<&Path>,
    file_path: &Path,
) -> Result<ActualMediaInfo, ProbeError> {
    let meta = fs::metadata(file_path).map_err(|_| ProbeError::MissingFile)?;
    if !meta.is_file() {
        return Err(ProbeError::MissingFile);
    }
    let size_bytes = meta.len();
    if size_bytes == 0 {
        return Err(ProbeError::EmptyFile);
    }

    let now_ms = chrono::Utc::now().timestamp_millis();
    let Some(probe_bin) = ffprobe_path.filter(|p| p.is_file()) else {
        validate_container_magic_without_ffprobe(file_path)?;
        return Ok(ActualMediaInfo {
            width: None,
            height: None,
            resolution_label: None,
            vcodec: None,
            acodec: None,
            size_bytes,
            duration_secs: None,
            thumbnail_embedded: false,
            ffprobe_verified: false,
            verification_note: Some(
                "FFprobe not installed: verified file size and container header only (stream integrity not deeply checked)."
                    .to_string(),
            ),
            verified_at_ms: now_ms,
        });
    };

    let args = vec![
        "-v".to_string(),
        "quiet".to_string(),
        "-print_format".to_string(),
        "json".to_string(),
        "-show_format".to_string(),
        "-show_streams".to_string(),
        "--".to_string(),
        file_path.display().to_string(),
    ];

    let prog_str = probe_bin.display().to_string();
    let mut spawned = spawn_in_job(&prog_str, &args, None)
        .map_err(|e| ProbeError::InvalidMedia(format!("Failed to launch ffprobe: {e}")))?;

    let mut stdout_buf = String::new();
    let mut stderr_buf = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);

    loop {
        match tokio::time::timeout_at(deadline, spawned.output_rx.recv()).await {
            Ok(Some(OutputLine::Stdout(line))) => {
                stdout_buf.push_str(&line);
                stdout_buf.push('\n');
            }
            Ok(Some(OutputLine::Stderr(line))) => {
                if stderr_buf.len() < 2048 {
                    stderr_buf.push_str(&line);
                    stderr_buf.push('\n');
                }
            }
            Ok(None) => break,
            Err(_) => {
                spawned.handle.terminate_tree();
                return Err(ProbeError::InvalidMedia(
                    "ffprobe verification timed out after 15 seconds".to_string(),
                ));
            }
        }
    }

    let handle = spawned.handle;
    let status = tokio::task::spawn_blocking(move || handle.wait_blocking())
        .await
        .map_err(|e| ProbeError::InvalidMedia(e.to_string()))?;

    if !status.success {
        return Err(ProbeError::InvalidMedia(stderr_buf.trim().to_string()));
    }

    let parsed: FfprobeOutput = serde_json::from_str(&stdout_buf)
        .map_err(|e| ProbeError::InvalidMedia(format!("Invalid ffprobe JSON output: {e}")))?;

    if parsed.streams.is_empty() {
        return Err(ProbeError::InvalidMedia(
            "File contains no recognizable audio or video streams".to_string(),
        ));
    }

    let mut primary_video: Option<&FfprobeStream> = None;
    let mut primary_audio: Option<&FfprobeStream> = None;
    let mut has_attached_pic = false;

    for s in &parsed.streams {
        let ctype = s.codec_type.as_deref().unwrap_or("");
        let cname = s.codec_name.as_deref().unwrap_or("");
        let is_pic = s.disposition.as_ref().and_then(|d| d.attached_pic) == Some(1)
            || (ctype == "attachment"
                && s.tags
                    .as_ref()
                    .and_then(|t| t.get("filename"))
                    .and_then(|f| f.as_str())
                    .map(|f| f.to_ascii_lowercase().contains("cover"))
                    .unwrap_or(false));

        if is_pic {
            has_attached_pic = true;
            continue;
        }
        if ctype == "video" {
            if primary_video.is_none() {
                if ["mjpeg", "png", "webp"].contains(&cname)
                    && parsed
                        .streams
                        .iter()
                        .any(|x| x.codec_type.as_deref() == Some("audio"))
                {
                    has_attached_pic = true;
                } else {
                    primary_video = Some(s);
                }
            }
        } else if ctype == "audio" && primary_audio.is_none() {
            primary_audio = Some(s);
        }
    }

    let width = primary_video.and_then(|v| v.width);
    let height = primary_video.and_then(|v| v.height);
    let eff_h = match (width, height) {
        (Some(w), Some(h)) => effective_format_height(w, h),
        (None, Some(h)) => h,
        _ => 0,
    };

    let duration_secs = parsed
        .format
        .as_ref()
        .and_then(|f| f.duration.as_deref())
        .and_then(|d| d.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0);

    let probed_size = parsed
        .format
        .as_ref()
        .and_then(|f| f.size.as_deref())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(size_bytes);

    Ok(ActualMediaInfo {
        width,
        height,
        resolution_label: if eff_h > 0 {
            Some(height_to_label(eff_h))
        } else {
            None
        },
        vcodec: primary_video.and_then(|v| v.codec_name.clone()),
        acodec: primary_audio.and_then(|a| a.codec_name.clone()),
        size_bytes: size_bytes.max(probed_size),
        duration_secs,
        thumbnail_embedded: has_attached_pic,
        ffprobe_verified: true,
        verification_note: None,
        verified_at_ms: now_ms,
    })
}

/// Verifies a finished media file before promoting it from temp storage to final destination.
pub async fn verify_completed_output(
    ffprobe_path: Option<&Path>,
    file_path: &Path,
    expect: VerifyExpectations,
) -> Result<ActualMediaInfo, ProbeError> {
    let info = probe_media(ffprobe_path, file_path).await?;
    if info.ffprobe_verified {
        if expect.want_video && info.height.unwrap_or(0) == 0 {
            return Err(ProbeError::MissingVideoStream);
        }
        if expect.want_audio && info.acodec.is_none() {
            return Err(ProbeError::MissingAudioStream);
        }
        if let (Some(expected), Some(actual)) = (expect.expected_duration_secs, info.duration_secs)
        {
            if expected > 0.0 && actual < expected * expect.min_duration_ratio {
                return Err(ProbeError::IncompleteDuration {
                    actual_secs: actual,
                    expected_secs: expected,
                });
            }
        }
    }
    Ok(info)
}
