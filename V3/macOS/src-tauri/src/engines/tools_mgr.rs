use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use thiserror::Error;
use zip::ZipArchive;

#[cfg(target_os = "macos")]
pub const PINNED_FFMPEG_ID: &str = "evermeet-macos-9.1";
#[cfg(not(target_os = "macos"))]
pub const PINNED_FFMPEG_ID: &str = "gyan-essentials-9.1";

#[cfg(target_os = "macos")]
pub const PINNED_FFMPEG_SHA256: &str =
    "9962f7b3c01af9ac89673c91df9ef998343a280ac0857c295e2d2a301820598a";
#[cfg(not(target_os = "macos"))]
pub const PINNED_FFMPEG_SHA256: &str =
    "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";

#[cfg(target_os = "macos")]
pub const PINNED_FFMPEG_ZIP_URL: &str = "https://evermeet.cx/ffmpeg/ffmpeg-9.1.zip";
#[cfg(not(target_os = "macos"))]
pub const PINNED_FFMPEG_ZIP_URL: &str =
    "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip";

pub const PINNED_FFPROBE_MACOS_SHA256: &str =
    "fe81b028c213d6387a5c6b315692b3ceddcd31eb6dae55bbcae257a862573918";
pub const PINNED_FFPROBE_MACOS_ZIP_URL: &str = "https://evermeet.cx/ffmpeg/ffprobe-9.1.zip";

pub const YTDLP_RELEASE_ASSET: &str = if cfg!(target_os = "macos") {
    "yt-dlp_macos"
} else if cfg!(windows) {
    "yt-dlp.exe"
} else {
    "yt-dlp"
};

pub const YTDLP_BINARY_NAME: &str = if cfg!(windows) {
    "yt-dlp.exe"
} else {
    "yt-dlp"
};
pub const YTDLP_PREV_NAME: &str = if cfg!(windows) {
    "yt-dlp.prev.exe"
} else {
    "yt-dlp.prev"
};
pub const FFMPEG_BINARY_NAME: &str = if cfg!(windows) {
    "ffmpeg.exe"
} else {
    "ffmpeg"
};
pub const FFPROBE_BINARY_NAME: &str = if cfg!(windows) {
    "ffprobe.exe"
} else {
    "ffprobe"
};

pub const YTDLP_RELEASE_BASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";

#[derive(Debug, Error)]
pub enum ToolError {
    #[error("Cannot update or modify tools while {0} download/check job(s) are active")]
    JobsActive(usize),
    #[error("Another tool installation or rollback is already in progress")]
    MutationInProgress,
    #[error("Network error while fetching tool: {0}")]
    Http(#[from] reqwest::Error),
    #[error("HTTP {status} from {url}")]
    HttpStatus { status: u16, url: String },
    #[error("Filesystem error: {0}")]
    Io(#[from] io::Error),
    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("Checksum manifest did not list an entry for '{0}'")]
    ManifestMissingEntry(String),
    #[error("Checksum verification failed (expected {expected}, got {actual})")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("Archive did not contain required binary '{0}'")]
    BinaryMissingInArchive(String),
    #[error("Archive entry '{0}' exceeds safe extraction size limit")]
    ArchiveEntryTooLarge(String),
    #[error("No previous yt-dlp version is available for rollback")]
    NoRollbackAvailable,
    #[error("Invalid URL '{0}': only http/https are allowed")]
    InvalidUrl(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolsStatus {
    pub tools_dir: String,
    pub ytdlp_path: String,
    pub ytdlp_present: bool,
    pub can_rollback_ytdlp: bool,
    pub ffmpeg_path: String,
    pub ffmpeg_present: bool,
    pub ffprobe_path: String,
    pub ffprobe_present: bool,
    pub ffmpeg_pin_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolVersionsInfo {
    pub ytdlp_version: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_version: Option<String>,
}

static VERIFIED_PATH_CACHE: OnceLock<Mutex<HashMap<PathBuf, bool>>> = OnceLock::new();
static TOOL_MUTATION_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

fn verified_cache() -> &'static Mutex<HashMap<PathBuf, bool>> {
    VERIFIED_PATH_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn tool_mutation_lock() -> &'static tokio::sync::Mutex<()> {
    TOOL_MUTATION_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

const MAX_EXTRACTED_BINARY_BYTES: u64 = 512 * 1024 * 1024; // 512 MB safety cap

struct MutationFlagGuard {
    flag: Arc<AtomicBool>,
}

impl MutationFlagGuard {
    fn try_enter(flag: &Arc<AtomicBool>) -> Result<Self, ToolError> {
        if flag
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(ToolError::MutationInProgress);
        }
        Ok(Self {
            flag: Arc::clone(flag),
        })
    }
}

impl Drop for MutationFlagGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

#[derive(Clone)]
pub struct ToolsManager {
    tools_dir: PathBuf,
    custom_ffmpeg: Option<PathBuf>,
    active_jobs: Arc<AtomicUsize>,
    mutation_in_progress: Arc<AtomicBool>,
}

impl ToolsManager {
    pub fn new(tools_dir: PathBuf, active_jobs: Arc<AtomicUsize>) -> Self {
        Self {
            tools_dir,
            custom_ffmpeg: None,
            active_jobs,
            mutation_in_progress: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn with_mutation_flag(mut self, flag: Arc<AtomicBool>) -> Self {
        self.mutation_in_progress = flag;
        self
    }

    pub fn mutation_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.mutation_in_progress)
    }

    pub fn invalidate_cache(&self) {
        if let Ok(mut guard) = verified_cache().lock() {
            guard.clear();
        }
    }

    fn is_working_path_candidate(&self, candidate: &Path, version_flag: &str) -> bool {
        if let Ok(guard) = verified_cache().lock() {
            if let Some(&ok) = guard.get(candidate) {
                return ok;
            }
        }
        let ok = probe_binary_works(candidate, version_flag);
        if let Ok(mut guard) = verified_cache().lock() {
            guard.insert(candidate.to_path_buf(), ok);
        }
        ok
    }

    pub fn with_custom_ffmpeg(mut self, path: Option<PathBuf>) -> Self {
        self.custom_ffmpeg = path;
        self
    }

    pub fn tools_dir(&self) -> &Path {
        &self.tools_dir
    }

    pub fn ytdlp_path(&self) -> PathBuf {
        self.tools_dir.join(YTDLP_BINARY_NAME)
    }

    pub fn ytdlp_prev_path(&self) -> PathBuf {
        self.tools_dir.join(YTDLP_PREV_NAME)
    }

    pub fn ffmpeg_path(&self) -> PathBuf {
        if let Some(custom) = &self.custom_ffmpeg {
            if custom.exists() {
                return custom.clone();
            }
        }
        self.tools_dir.join(FFMPEG_BINARY_NAME)
    }

    pub fn ffprobe_path(&self) -> PathBuf {
        if let Some(custom) = &self.custom_ffmpeg {
            if let Some(parent) = custom.parent() {
                let sibling = parent.join(FFPROBE_BINARY_NAME);
                if sibling.exists() {
                    return sibling;
                }
            }
        }
        self.tools_dir.join(FFPROBE_BINARY_NAME)
    }

    pub fn resolve_ytdlp(&self) -> Option<PathBuf> {
        let managed = self.ytdlp_path();
        if managed.is_file() {
            return Some(managed);
        }
        find_working_on_path(YTDLP_BINARY_NAME, |p| {
            self.is_working_path_candidate(p, "--version")
        })
    }

    pub fn resolve_ffmpeg(&self) -> Option<PathBuf> {
        let managed = self.ffmpeg_path();
        if managed.is_file() {
            return Some(managed);
        }
        find_working_on_path(FFMPEG_BINARY_NAME, |p| {
            self.is_working_path_candidate(p, "-version")
        })
    }

    pub fn resolve_ffprobe(&self) -> Option<PathBuf> {
        let managed = self.ffprobe_path();
        if managed.is_file() {
            return Some(managed);
        }
        find_working_on_path(FFPROBE_BINARY_NAME, |p| {
            self.is_working_path_candidate(p, "-version")
        })
    }

    pub fn status(&self) -> ToolsStatus {
        let ytdlp = self.resolve_ytdlp();
        let ffmpeg = self.resolve_ffmpeg();
        let ffprobe = self.resolve_ffprobe();
        let pin_file = self.tools_dir.join("ffmpeg.pin");
        let ffmpeg_pin_id = fs::read_to_string(pin_file)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        ToolsStatus {
            tools_dir: self.tools_dir.display().to_string(),
            ytdlp_present: ytdlp.is_some(),
            ytdlp_path: ytdlp
                .unwrap_or_else(|| self.ytdlp_path())
                .display()
                .to_string(),
            can_rollback_ytdlp: self.ytdlp_prev_path().is_file(),
            ffmpeg_present: ffmpeg.is_some(),
            ffmpeg_path: ffmpeg
                .unwrap_or_else(|| self.ffmpeg_path())
                .display()
                .to_string(),
            ffprobe_present: ffprobe.is_some(),
            ffprobe_path: ffprobe
                .unwrap_or_else(|| self.ffprobe_path())
                .display()
                .to_string(),
            ffmpeg_pin_id,
        }
    }

    pub fn query_versions(&self) -> ToolVersionsInfo {
        let read_ver = |path: PathBuf, flag: &str| -> Option<String> {
            let mut cmd = Command::new(path);
            cmd.arg(flag);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let out = cmd.output().ok()?;
            if !out.status.success() {
                return None;
            }
            let text = String::from_utf8_lossy(&out.stdout);
            text.lines()
                .next()
                .map(|l| l.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        ToolVersionsInfo {
            ytdlp_version: self.resolve_ytdlp().and_then(|p| read_ver(p, "--version")),
            ffmpeg_version: self.resolve_ffmpeg().and_then(|p| read_ver(p, "-version")),
            ffprobe_version: self.resolve_ffprobe().and_then(|p| read_ver(p, "-version")),
        }
    }

    fn ensure_no_active_jobs(&self) -> Result<(), ToolError> {
        let count = self.active_jobs.load(Ordering::SeqCst);
        if count > 0 {
            return Err(ToolError::JobsActive(count));
        }
        Ok(())
    }

    /// Downloads and activates `yt-dlp` using an explicit `SHA2-256SUMS` manifest URL
    /// for that release, keeping the prior binary for safe rollback.
    pub async fn install_or_update_ytdlp_from(
        &self,
        client: &reqwest::Client,
        binary_url: &str,
        sums_url: &str,
    ) -> Result<PathBuf, ToolError> {
        let _op_guard = tool_mutation_lock().lock().await;
        self.ensure_no_active_jobs()?;
        validate_http_url(binary_url)?;
        validate_http_url(sums_url)?;
        fs::create_dir_all(&self.tools_dir)?;

        let sums_resp = client.get(sums_url).send().await?;
        if !sums_resp.status().is_success() {
            return Err(ToolError::HttpStatus {
                status: sums_resp.status().as_u16(),
                url: sums_url.to_string(),
            });
        }
        let sums_text = sums_resp.text().await?;
        let expected_sha = parse_sha256_sums(&sums_text, YTDLP_RELEASE_ASSET)
            .or_else(|| parse_sha256_sums(&sums_text, YTDLP_BINARY_NAME))
            .ok_or_else(|| ToolError::ManifestMissingEntry(YTDLP_RELEASE_ASSET.to_string()))?;

        let tmp_bin = self
            .tools_dir
            .join(format!("{YTDLP_BINARY_NAME}.download.tmp"));
        let _ = fs::remove_file(&tmp_bin);
        if let Err(e) = download_to_file_verified(client, binary_url, &tmp_bin, &expected_sha).await
        {
            let _ = fs::remove_file(&tmp_bin);
            return Err(e);
        }
        if let Err(e) = set_executable_permissions(&tmp_bin) {
            let _ = fs::remove_file(&tmp_bin);
            return Err(ToolError::Io(e));
        }

        // Hold mutation flag BEFORE checking active_jobs so new workers defer cleanly during swap.
        let _mut_guard = match MutationFlagGuard::try_enter(&self.mutation_in_progress) {
            Ok(g) => g,
            Err(e) => {
                let _ = fs::remove_file(&tmp_bin);
                return Err(e);
            }
        };
        if let Err(e) = self.ensure_no_active_jobs() {
            let _ = fs::remove_file(&tmp_bin);
            return Err(e);
        }

        let target = self.ytdlp_path();
        let prev = self.ytdlp_prev_path();
        let mut had_prev_backup = false;
        if target.is_file() {
            let prev_tmp = self.tools_dir.join(format!("{YTDLP_PREV_NAME}.tmp"));
            fs::copy(&target, &prev_tmp)?;
            #[cfg(unix)]
            {
                let _ = set_executable_permissions(&prev_tmp);
            }
            #[cfg(windows)]
            {
                let _ = fs::remove_file(&prev);
            }
            fs::rename(&prev_tmp, &prev)?;
            #[cfg(windows)]
            {
                let _ = fs::remove_file(&target);
            }
            had_prev_backup = true;
        }

        if let Err(e) = fs::rename(&tmp_bin, &target) {
            let _ = fs::remove_file(&tmp_bin);
            if had_prev_backup && prev.is_file() && !target.is_file() {
                let _ = fs::copy(&prev, &target);
                let _ = set_executable_permissions(&target);
            }
            return Err(ToolError::Io(e));
        }
        self.invalidate_cache();
        Ok(target)
    }

    pub async fn install_or_update_ytdlp(
        &self,
        client: &reqwest::Client,
    ) -> Result<PathBuf, ToolError> {
        let bin_url = format!("{YTDLP_RELEASE_BASE}/{YTDLP_RELEASE_ASSET}");
        let sums_url = format!("{YTDLP_RELEASE_BASE}/SHA2-256SUMS");
        self.install_or_update_ytdlp_from(client, &bin_url, &sums_url)
            .await
    }

    /// Rolls back `yt-dlp` to the saved previous build, refusing while jobs are running.
    pub fn rollback_ytdlp(&self) -> Result<PathBuf, ToolError> {
        let _mut_guard = MutationFlagGuard::try_enter(&self.mutation_in_progress)?;
        self.ensure_no_active_jobs()?;
        let prev = self.ytdlp_prev_path();
        if !prev.is_file() {
            return Err(ToolError::NoRollbackAvailable);
        }
        let target = self.ytdlp_path();
        let tmp = self
            .tools_dir
            .join(format!("{YTDLP_BINARY_NAME}.rollback.tmp"));
        fs::copy(&prev, &tmp)?;
        if let Err(e) = set_executable_permissions(&tmp) {
            let _ = fs::remove_file(&tmp);
            return Err(ToolError::Io(e));
        }
        #[cfg(windows)]
        if target.is_file() {
            let _ = fs::remove_file(&target);
        }
        fs::rename(&tmp, &target).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            ToolError::Io(e)
        })?;
        self.invalidate_cache();
        Ok(target)
    }

    /// Downloads, verifies SHA-256, and extracts pinned FFmpeg + FFprobe safely.
    /// Keeps any existing working FFmpeg untouched if verification or extraction fails.
    pub async fn install_pinned_ffmpeg_from(
        &self,
        client: &reqwest::Client,
        zip_url: &str,
        expected_sha256: &str,
        pin_id: &str,
    ) -> Result<(PathBuf, PathBuf), ToolError> {
        let _op_guard = tool_mutation_lock().lock().await;
        self.ensure_no_active_jobs()?;
        validate_http_url(zip_url)?;
        fs::create_dir_all(&self.tools_dir)?;

        let tmp_zip = self.tools_dir.join("ffmpeg-download.zip.tmp");
        let _ = fs::remove_file(&tmp_zip);
        if let Err(e) = download_to_file_verified(client, zip_url, &tmp_zip, expected_sha256).await
        {
            let _ = fs::remove_file(&tmp_zip);
            return Err(e);
        }

        let staging_ffmpeg = self
            .tools_dir
            .join(format!("{FFMPEG_BINARY_NAME}.stage.tmp"));
        let staging_ffprobe = self
            .tools_dir
            .join(format!("{FFPROBE_BINARY_NAME}.stage.tmp"));
        let _ = fs::remove_file(&staging_ffmpeg);
        let _ = fs::remove_file(&staging_ffprobe);

        let extract_res = extract_ffmpeg_binaries(&tmp_zip, &staging_ffmpeg, &staging_ffprobe);
        let _ = fs::remove_file(&tmp_zip);
        if let Err(e) = extract_res {
            let _ = fs::remove_file(&staging_ffmpeg);
            let _ = fs::remove_file(&staging_ffprobe);
            return Err(e);
        }

        if let Err(e) = set_executable_permissions(&staging_ffmpeg)
            .and_then(|()| set_executable_permissions(&staging_ffprobe))
        {
            let _ = fs::remove_file(&staging_ffmpeg);
            let _ = fs::remove_file(&staging_ffprobe);
            return Err(ToolError::Io(e));
        }

        let _mut_guard = match MutationFlagGuard::try_enter(&self.mutation_in_progress) {
            Ok(g) => g,
            Err(e) => {
                let _ = fs::remove_file(&staging_ffmpeg);
                let _ = fs::remove_file(&staging_ffprobe);
                return Err(e);
            }
        };
        if let Err(e) = self.ensure_no_active_jobs() {
            let _ = fs::remove_file(&staging_ffmpeg);
            let _ = fs::remove_file(&staging_ffprobe);
            return Err(e);
        }

        // Snapshot BOTH prior binaries before replacing either so a half-swap can never leave
        // a mixed ffmpeg/ffprobe pair or lose both binaries.
        let final_ffmpeg = self.tools_dir.join(FFMPEG_BINARY_NAME);
        let final_ffprobe = self.tools_dir.join(FFPROBE_BINARY_NAME);
        let bak_ffmpeg = self.tools_dir.join(format!("{FFMPEG_BINARY_NAME}.bak.tmp"));
        let bak_ffprobe = self
            .tools_dir
            .join(format!("{FFPROBE_BINARY_NAME}.bak.tmp"));
        let _ = fs::remove_file(&bak_ffmpeg);
        let _ = fs::remove_file(&bak_ffprobe);

        let had_ffmpeg = final_ffmpeg.is_file() && fs::rename(&final_ffmpeg, &bak_ffmpeg).is_ok();
        let had_ffprobe =
            final_ffprobe.is_file() && fs::rename(&final_ffprobe, &bak_ffprobe).is_ok();

        let swap_res = (|| -> Result<(), io::Error> {
            fs::rename(&staging_ffmpeg, &final_ffmpeg)?;
            fs::rename(&staging_ffprobe, &final_ffprobe)?;
            Ok(())
        })();

        if let Err(e) = swap_res {
            let _ = fs::remove_file(&staging_ffmpeg);
            let _ = fs::remove_file(&staging_ffprobe);
            if had_ffmpeg && bak_ffmpeg.is_file() {
                let _ = fs::remove_file(&final_ffmpeg);
                let _ = fs::rename(&bak_ffmpeg, &final_ffmpeg);
            }
            if had_ffprobe && bak_ffprobe.is_file() {
                let _ = fs::remove_file(&final_ffprobe);
                let _ = fs::rename(&bak_ffprobe, &final_ffprobe);
            }
            return Err(ToolError::Io(e));
        }

        let _ = fs::remove_file(&bak_ffmpeg);
        let _ = fs::remove_file(&bak_ffprobe);

        let pin_tmp = self.tools_dir.join("ffmpeg.pin.tmp");
        fs::write(&pin_tmp, pin_id)?;
        fs::rename(&pin_tmp, self.tools_dir.join("ffmpeg.pin"))?;
        self.invalidate_cache();

        Ok((final_ffmpeg, final_ffprobe))
    }

    /// Downloads, verifies SHA-256, and extracts separate macOS static FFmpeg and FFprobe ZIPs atomically.
    pub async fn install_split_ffmpeg_and_ffprobe_from(
        &self,
        client: &reqwest::Client,
        ffmpeg_zip_url: &str,
        ffmpeg_sha256: &str,
        ffprobe_zip_url: &str,
        ffprobe_sha256: &str,
        pin_id: &str,
    ) -> Result<(PathBuf, PathBuf), ToolError> {
        let _op_guard = tool_mutation_lock().lock().await;
        self.ensure_no_active_jobs()?;
        validate_http_url(ffmpeg_zip_url)?;
        validate_http_url(ffprobe_zip_url)?;
        fs::create_dir_all(&self.tools_dir)?;

        let tmp_ff_zip = self.tools_dir.join("ffmpeg-download.zip.tmp");
        let tmp_fp_zip = self.tools_dir.join("ffprobe-download.zip.tmp");
        let _ = fs::remove_file(&tmp_ff_zip);
        let _ = fs::remove_file(&tmp_fp_zip);

        if let Err(e) =
            download_to_file_verified(client, ffmpeg_zip_url, &tmp_ff_zip, ffmpeg_sha256).await
        {
            let _ = fs::remove_file(&tmp_ff_zip);
            return Err(e);
        }
        if let Err(e) =
            download_to_file_verified(client, ffprobe_zip_url, &tmp_fp_zip, ffprobe_sha256).await
        {
            let _ = fs::remove_file(&tmp_ff_zip);
            let _ = fs::remove_file(&tmp_fp_zip);
            return Err(e);
        }

        let staging_ffmpeg = self
            .tools_dir
            .join(format!("{FFMPEG_BINARY_NAME}.stage.tmp"));
        let staging_ffprobe = self
            .tools_dir
            .join(format!("{FFPROBE_BINARY_NAME}.stage.tmp"));
        let _ = fs::remove_file(&staging_ffmpeg);
        let _ = fs::remove_file(&staging_ffprobe);

        let ex_ff = extract_single_binary(&tmp_ff_zip, FFMPEG_BINARY_NAME, &staging_ffmpeg);
        let ex_fp = extract_single_binary(&tmp_fp_zip, FFPROBE_BINARY_NAME, &staging_ffprobe);
        let _ = fs::remove_file(&tmp_ff_zip);
        let _ = fs::remove_file(&tmp_fp_zip);
        if let Err(e) = ex_ff.and(ex_fp) {
            let _ = fs::remove_file(&staging_ffmpeg);
            let _ = fs::remove_file(&staging_ffprobe);
            return Err(e);
        }

        if let Err(e) = set_executable_permissions(&staging_ffmpeg)
            .and_then(|()| set_executable_permissions(&staging_ffprobe))
        {
            let _ = fs::remove_file(&staging_ffmpeg);
            let _ = fs::remove_file(&staging_ffprobe);
            return Err(ToolError::Io(e));
        }

        let _mut_guard = match MutationFlagGuard::try_enter(&self.mutation_in_progress) {
            Ok(g) => g,
            Err(e) => {
                let _ = fs::remove_file(&staging_ffmpeg);
                let _ = fs::remove_file(&staging_ffprobe);
                return Err(e);
            }
        };
        if let Err(e) = self.ensure_no_active_jobs() {
            let _ = fs::remove_file(&staging_ffmpeg);
            let _ = fs::remove_file(&staging_ffprobe);
            return Err(e);
        }

        let final_ffmpeg = self.tools_dir.join(FFMPEG_BINARY_NAME);
        let final_ffprobe = self.tools_dir.join(FFPROBE_BINARY_NAME);
        let bak_ffmpeg = self.tools_dir.join(format!("{FFMPEG_BINARY_NAME}.bak.tmp"));
        let bak_ffprobe = self
            .tools_dir
            .join(format!("{FFPROBE_BINARY_NAME}.bak.tmp"));
        let _ = fs::remove_file(&bak_ffmpeg);
        let _ = fs::remove_file(&bak_ffprobe);

        let had_ffmpeg = final_ffmpeg.is_file() && fs::rename(&final_ffmpeg, &bak_ffmpeg).is_ok();
        let had_ffprobe =
            final_ffprobe.is_file() && fs::rename(&final_ffprobe, &bak_ffprobe).is_ok();

        let swap_res = (|| -> Result<(), io::Error> {
            fs::rename(&staging_ffmpeg, &final_ffmpeg)?;
            fs::rename(&staging_ffprobe, &final_ffprobe)?;
            Ok(())
        })();

        if let Err(e) = swap_res {
            let _ = fs::remove_file(&staging_ffmpeg);
            let _ = fs::remove_file(&staging_ffprobe);
            if had_ffmpeg && bak_ffmpeg.is_file() {
                let _ = fs::remove_file(&final_ffmpeg);
                let _ = fs::rename(&bak_ffmpeg, &final_ffmpeg);
            }
            if had_ffprobe && bak_ffprobe.is_file() {
                let _ = fs::remove_file(&final_ffprobe);
                let _ = fs::rename(&bak_ffprobe, &final_ffprobe);
            }
            return Err(ToolError::Io(e));
        }

        let _ = fs::remove_file(&bak_ffmpeg);
        let _ = fs::remove_file(&bak_ffprobe);

        let pin_tmp = self.tools_dir.join("ffmpeg.pin.tmp");
        fs::write(&pin_tmp, pin_id)?;
        fs::rename(&pin_tmp, self.tools_dir.join("ffmpeg.pin"))?;
        self.invalidate_cache();

        Ok((final_ffmpeg, final_ffprobe))
    }

    pub async fn install_pinned_ffmpeg(
        &self,
        client: &reqwest::Client,
    ) -> Result<(PathBuf, PathBuf), ToolError> {
        #[cfg(target_os = "macos")]
        {
            return self
                .install_split_ffmpeg_and_ffprobe_from(
                    client,
                    PINNED_FFMPEG_ZIP_URL,
                    PINNED_FFMPEG_SHA256,
                    PINNED_FFPROBE_MACOS_ZIP_URL,
                    PINNED_FFPROBE_MACOS_SHA256,
                    PINNED_FFMPEG_ID,
                )
                .await;
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.install_pinned_ffmpeg_from(
                client,
                PINNED_FFMPEG_ZIP_URL,
                PINNED_FFMPEG_SHA256,
                PINNED_FFMPEG_ID,
            )
            .await
        }
    }
}

pub fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client, ToolError> {
    let connect = timeout_secs.clamp(5, 120);
    let read = timeout_secs.max(60).clamp(30, 300);
    Ok(reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(connect))
        .read_timeout(Duration::from_secs(read))
        .user_agent(format!("Grabber/{}", env!("CARGO_PKG_VERSION")))
        .build()?)
}

pub fn build_http_client_with_proxy(
    connect_timeout_secs: u64,
    read_timeout_secs: u64,
    proxy_url: Option<&str>,
    proxy_auth: Option<(&str, &str)>,
) -> Result<reqwest::Client, ToolError> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(connect_timeout_secs.clamp(5, 120)))
        .read_timeout(Duration::from_secs(read_timeout_secs.clamp(5, 300)))
        .user_agent(format!("Grabber/{}", env!("CARGO_PKG_VERSION")));
    if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        if raw_proxy.starts_with("http://") || raw_proxy.starts_with("https://") {
            let mut proxy = reqwest::Proxy::all(raw_proxy)?;
            if let Some((user, pass)) = proxy_auth {
                if !user.is_empty() {
                    proxy = proxy.basic_auth(user, pass);
                }
            }
            builder = builder.proxy(proxy);
        }
    }
    Ok(builder.build()?)
}

pub fn build_http_client_no_proxy(timeout_secs: u64) -> Result<reqwest::Client, ToolError> {
    Ok(reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(timeout_secs.clamp(5, 120)))
        .user_agent(format!("Grabber/{}", env!("CARGO_PKG_VERSION")))
        .build()?)
}

pub fn sha256_file(path: &Path) -> Result<String, io::Error> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn parse_sha256_sums(manifest: &str, target_filename: &str) -> Option<String> {
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file_col) = parts.next() else {
            continue;
        };
        let clean_name = file_col.trim_start_matches('*');
        let base_name = Path::new(clean_name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(clean_name);

        if base_name.eq_ignore_ascii_case(target_filename)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

async fn download_to_file_verified(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_sha256: &str,
) -> Result<(), ToolError> {
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(ToolError::HttpStatus {
            status: resp.status().as_u16(),
            url: url.to_string(),
        });
    }

    let mut file = File::create(dest)?;
    let mut hasher = Sha256::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        file.write_all(&bytes)?;
        hasher.update(&bytes);
    }
    file.flush()?;
    drop(file);

    let actual = hex::encode(hasher.finalize());
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if actual != expected {
        return Err(ToolError::ChecksumMismatch { expected, actual });
    }
    Ok(())
}

fn copy_zip_entry_bounded(
    entry: &mut zip::read::ZipFile<'_, File>,
    dest: &Path,
    label: &str,
) -> Result<(), ToolError> {
    let mut out = File::create(dest)?;
    let mut limited = entry.take(MAX_EXTRACTED_BINARY_BYTES + 1);
    let copied = io::copy(&mut limited, &mut out)?;
    if copied > MAX_EXTRACTED_BINARY_BYTES {
        drop(out);
        let _ = fs::remove_file(dest);
        return Err(ToolError::ArchiveEntryTooLarge(label.to_string()));
    }
    out.flush()?;
    Ok(())
}

fn extract_ffmpeg_binaries(
    zip_path: &Path,
    ffmpeg_dest: &Path,
    ffprobe_dest: &Path,
) -> Result<(), ToolError> {
    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut found_ffmpeg = false;
    let mut found_ffprobe = false;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        // `enclosed_name()` rejects `..` path traversal entries in untrusted archives.
        let Some(safe_path) = entry.enclosed_name() else {
            continue;
        };
        let Some(name) = safe_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        if name.eq_ignore_ascii_case(FFMPEG_BINARY_NAME) && !found_ffmpeg {
            copy_zip_entry_bounded(&mut entry, ffmpeg_dest, FFMPEG_BINARY_NAME)?;
            found_ffmpeg = true;
        } else if name.eq_ignore_ascii_case(FFPROBE_BINARY_NAME) && !found_ffprobe {
            copy_zip_entry_bounded(&mut entry, ffprobe_dest, FFPROBE_BINARY_NAME)?;
            found_ffprobe = true;
        }

        if found_ffmpeg && found_ffprobe {
            break;
        }
    }

    if !found_ffmpeg {
        return Err(ToolError::BinaryMissingInArchive(
            FFMPEG_BINARY_NAME.to_string(),
        ));
    }
    if !found_ffprobe {
        return Err(ToolError::BinaryMissingInArchive(
            FFPROBE_BINARY_NAME.to_string(),
        ));
    }
    Ok(())
}

fn extract_single_binary(
    zip_path: &Path,
    binary_name: &str,
    dest_path: &Path,
) -> Result<(), ToolError> {
    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let Some(safe_path) = entry.enclosed_name() else {
            continue;
        };
        let Some(name) = safe_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.eq_ignore_ascii_case(binary_name) {
            copy_zip_entry_bounded(&mut entry, dest_path, binary_name)?;
            return Ok(());
        }
    }
    Err(ToolError::BinaryMissingInArchive(binary_name.to_string()))
}

fn validate_http_url(raw: &str) -> Result<(), ToolError> {
    let parsed = url::Url::parse(raw).map_err(|_| ToolError::InvalidUrl(raw.to_string()))?;
    match parsed.scheme() {
        "http" | "https" => Ok(()),
        _ => Err(ToolError::InvalidUrl(raw.to_string())),
    }
}

fn probe_binary_works(path: &Path, version_flag: &str) -> bool {
    let mut cmd = Command::new(path);
    cmd.arg(version_flag);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match cmd.output() {
        Ok(out) => out.status.success(),
        Err(_) => false,
    }
}

fn find_working_on_path<F>(binary_name: &str, check: F) -> Option<PathBuf>
where
    F: Fn(&Path) -> bool,
{
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(binary_name);
            if cand.is_file() && check(&cand) {
                return Some(cand);
            }
        }
    }
    // GUI .app bundles on macOS do not inherit shell Homebrew PATH entries.
    #[cfg(target_os = "macos")]
    for extra_dir in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"] {
        let cand = Path::new(extra_dir).join(binary_name);
        if cand.is_file() && check(&cand) {
            return Some(cand);
        }
    }
    None
}

#[cfg(unix)]
fn set_executable_permissions(path: &Path) -> Result<(), io::Error> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms)
}

#[cfg(not(unix))]
fn set_executable_permissions(_path: &Path) -> Result<(), io::Error> {
    Ok(())
}
