use crate::core::process_win::{spawn_in_job, OutputLine};
use crate::core::security::sanitize_filename_stem;
use crate::engines::probe::{verify_completed_output, VerifyExpectations};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversionPreset {
    VideoToMp3,
    VideoToM4a,
    AudioToMp3,
    AudioToM4a,
    AudioToFlac,
    AudioToOpus,
    AudioToWav,
    RemuxMp4,
    RemuxMkv,
    Scale1080p,
    Scale720p,
    ExtractThumbnail,
    ExtractSubtitles,
}

impl ConversionPreset {
    pub fn output_ext(self) -> &'static str {
        match self {
            Self::VideoToMp3 | Self::AudioToMp3 => "mp3",
            Self::VideoToM4a | Self::AudioToM4a => "m4a",
            Self::AudioToFlac => "flac",
            Self::AudioToOpus => "opus",
            Self::AudioToWav => "wav",
            Self::RemuxMp4 | Self::Scale1080p | Self::Scale720p => "mp4",
            Self::RemuxMkv => "mkv",
            Self::ExtractThumbnail => "jpg",
            Self::ExtractSubtitles => "srt",
        }
    }

    pub fn is_media_audio_only(self) -> bool {
        matches!(
            self,
            Self::VideoToMp3
                | Self::VideoToM4a
                | Self::AudioToMp3
                | Self::AudioToM4a
                | Self::AudioToFlac
                | Self::AudioToOpus
                | Self::AudioToWav
        )
    }

    pub fn expects_video(self) -> bool {
        matches!(
            self,
            Self::RemuxMp4 | Self::RemuxMkv | Self::Scale1080p | Self::Scale720p
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionResult {
    pub source_path: String,
    pub output_path: String,
    pub preset: ConversionPreset,
    pub size_bytes: u64,
}

fn is_same_file_target(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        return ca == cb;
    }
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

pub fn pick_non_overwriting_output_path(
    source: &Path,
    dest_dir: &Path,
    ext: &str,
) -> Result<PathBuf, std::io::Error> {
    fs::create_dir_all(dest_dir)?;
    let raw_stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("converted");
    let stem = sanitize_filename_stem(raw_stem);

    let mut candidate = dest_dir.join(format!("{stem}.{ext}"));
    // Explicitly ensure we never overwrite the source path (case-insensitive/canonicalized on Windows)
    // OR any existing file.
    let mut counter = 1usize;
    loop {
        if is_same_file_target(&candidate, source) {
            candidate = dest_dir.join(format!("{stem} (converted).{ext}"));
            continue;
        }
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(placeholder) => {
                drop(placeholder);
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                candidate = dest_dir.join(format!("{stem} (converted {counter}).{ext}"));
                counter += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

pub fn build_conversion_ffmpeg_args(
    source: &Path,
    output: &Path,
    preset: ConversionPreset,
    audio_bitrate_kbps: u32,
) -> Vec<String> {
    let br = format!("{}k", audio_bitrate_kbps.clamp(64, 320));
    let mut args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-nostdin".to_string(),
        "-i".to_string(),
        source.display().to_string(),
    ];

    match preset {
        ConversionPreset::VideoToMp3 | ConversionPreset::AudioToMp3 => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "libmp3lame".into(),
                "-b:a".into(),
                br,
            ]);
        }
        ConversionPreset::VideoToM4a | ConversionPreset::AudioToM4a => {
            args.extend(["-vn".into(), "-c:a".into(), "aac".into(), "-b:a".into(), br]);
        }
        ConversionPreset::AudioToFlac => {
            args.extend(["-vn".into(), "-c:a".into(), "flac".into()]);
        }
        ConversionPreset::AudioToOpus => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "libopus".into(),
                "-b:a".into(),
                br,
            ]);
        }
        ConversionPreset::AudioToWav => {
            args.extend(["-vn".into(), "-c:a".into(), "pcm_s16le".into()]);
        }
        ConversionPreset::RemuxMp4 => {
            args.extend([
                "-c".into(),
                "copy".into(),
                "-movflags".into(),
                "+faststart".into(),
            ]);
        }
        ConversionPreset::RemuxMkv => {
            args.extend(["-c".into(), "copy".into()]);
        }
        ConversionPreset::Scale1080p => {
            args.extend([
                "-vf".into(),
                "scale=-2:min(ih\\,1080)".into(),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "veryfast".into(),
                "-crf".into(),
                "20".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                br,
            ]);
        }
        ConversionPreset::Scale720p => {
            args.extend([
                "-vf".into(),
                "scale=-2:min(ih\\,720)".into(),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "veryfast".into(),
                "-crf".into(),
                "21".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                br,
            ]);
        }
        ConversionPreset::ExtractThumbnail => {
            args.extend([
                "-ss".into(),
                "00:00:01".into(),
                "-frames:v".into(),
                "1".into(),
                "-q:v".into(),
                "2".into(),
            ]);
        }
        ConversionPreset::ExtractSubtitles => {
            args.extend(["-map".into(), "0:s:0".into(), "-c:s".into(), "srt".into()]);
        }
    }

    args.push(output.display().to_string());
    args
}

/// Executes a verified FFmpeg conversion without ever overwriting `source_path`.
pub async fn run_ffmpeg_conversion(
    ffmpeg_bin: &Path,
    ffprobe_bin: Option<&Path>,
    source_path: &Path,
    dest_dir: &Path,
    preset: ConversionPreset,
    audio_bitrate_kbps: u32,
) -> Result<ConversionResult, String> {
    if !source_path.is_file() {
        return Err("Selected source media file does not exist.".to_string());
    }
    let ext = preset.output_ext();
    let final_dest = pick_non_overwriting_output_path(source_path, dest_dir, ext)
        .map_err(|e| format!("Failed to reserve output filename: {e}"))?;

    let stage_path =
        final_dest.with_file_name(format!(".grabber_conv_{}.{ext}", uuid::Uuid::new_v4()));

    let args = build_conversion_ffmpeg_args(source_path, &stage_path, preset, audio_bitrate_kbps);
    let prog = ffmpeg_bin.display().to_string();
    let mut spawned = spawn_in_job(&prog, &args, Some(dest_dir)).map_err(|e| {
        let _ = fs::remove_file(&final_dest);
        format!("Failed to launch FFmpeg: {e}")
    })?;
    let proc_handle = std::sync::Arc::clone(&spawned.handle);

    let mut stderr_buf = String::new();
    while let Some(msg) = spawned.output_rx.recv().await {
        if let OutputLine::Stderr(l) = msg {
            if stderr_buf.len() < 4096 {
                stderr_buf.push_str(&l);
                stderr_buf.push('\n');
            }
        }
    }

    let status = tokio::task::spawn_blocking(move || proc_handle.wait_blocking())
        .await
        .map_err(|e| {
            let _ = fs::remove_file(&stage_path);
            let _ = fs::remove_file(&final_dest);
            format!("FFmpeg process error: {e}")
        })?;

    if !status.success {
        let _ = fs::remove_file(&stage_path);
        let _ = fs::remove_file(&final_dest);
        let hint = stderr_buf
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("Conversion failed.");
        return Err(format!("FFmpeg conversion failed: {hint}"));
    }

    let size_bytes = if preset.expects_video() || preset.is_media_audio_only() {
        let expect = VerifyExpectations {
            want_video: preset.expects_video(),
            want_audio: preset.is_media_audio_only(),
            expected_duration_secs: None,
            min_duration_ratio: 0.9,
        };
        match verify_completed_output(ffprobe_bin, &stage_path, expect).await {
            Ok(info) => info.size_bytes,
            Err(e) => {
                let _ = fs::remove_file(&stage_path);
                let _ = fs::remove_file(&final_dest);
                return Err(format!("Converted file verification failed: {e}"));
            }
        }
    } else {
        let meta = fs::metadata(&stage_path).map_err(|e| {
            let _ = fs::remove_file(&stage_path);
            let _ = fs::remove_file(&final_dest);
            format!("Converted output missing: {e}")
        })?;
        if meta.len() == 0 {
            let _ = fs::remove_file(&stage_path);
            let _ = fs::remove_file(&final_dest);
            return Err("Converted output file is empty.".to_string());
        }
        meta.len()
    };

    if let Err(e) = fs::rename(&stage_path, &final_dest) {
        let _ = fs::remove_file(&stage_path);
        let _ = fs::remove_file(&final_dest);
        return Err(format!("Could not finalize converted file: {e}"));
    }

    Ok(ConversionResult {
        source_path: source_path.display().to_string(),
        output_path: final_dest.display().to_string(),
        preset,
        size_bytes,
    })
}
