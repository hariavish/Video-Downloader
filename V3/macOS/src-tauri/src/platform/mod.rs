pub mod mac_integration;

use crate::core::security::{ensure_path_inside_root, ensure_safe_to_open, validate_download_url};
use serde::Serialize;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error(transparent)]
    Security(#[from] crate::core::security::SecurityError),
    #[error("File was not found on disk")]
    FileMissing,
    #[error("Failed to open path: {0}")]
    LaunchFailed(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskSpaceInfo {
    pub supported: bool,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

/// Returns free and total disk space for `target_dir` (walking up to the nearest existing ancestor
/// folder if `target_dir` has not been created yet) using POSIX `statvfs`.
#[cfg(unix)]
pub fn get_disk_space(target_dir: &Path) -> DiskSpaceInfo {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let mut cur = target_dir.to_path_buf();
    for _ in 0..40 {
        if cur.exists() {
            break;
        }
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent.to_path_buf();
    }

    if !cur.exists() {
        return DiskSpaceInfo {
            supported: false,
            free_bytes: 0,
            total_bytes: 0,
        };
    }

    let Ok(c_path) = CString::new(cur.as_os_str().as_bytes()) else {
        return DiskSpaceInfo {
            supported: false,
            free_bytes: 0,
            total_bytes: 0,
        };
    };

    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc == 0 {
        let block = if stat.f_frsize > 0 {
            stat.f_frsize as u64
        } else {
            stat.f_bsize as u64
        };
        let total_bytes = (stat.f_blocks as u64).saturating_mul(block);
        let free_bytes = (stat.f_bavail as u64).saturating_mul(block);
        if total_bytes > 0 {
            return DiskSpaceInfo {
                supported: true,
                free_bytes,
                total_bytes,
            };
        }
    }

    DiskSpaceInfo {
        supported: false,
        free_bytes: 0,
        total_bytes: 0,
    }
}

#[cfg(not(unix))]
pub fn get_disk_space(_target_dir: &Path) -> DiskSpaceInfo {
    DiskSpaceInfo {
        supported: false,
        free_bytes: 0,
        total_bytes: 0,
    }
}

fn verify_file_access(
    file_path: &Path,
    approved_roots: &[PathBuf],
    exact_verified_path: Option<&Path>,
) -> Result<PathBuf, PlatformError> {
    if !file_path.exists() {
        return Err(PlatformError::FileMissing);
    }
    ensure_safe_to_open(file_path)?;

    let inside_approved = approved_roots
        .iter()
        .any(|root| ensure_path_inside_root(file_path, root).is_ok());

    let matches_task_output = exact_verified_path
        .and_then(|p| {
            let a = std::fs::canonicalize(p).ok()?;
            let b = std::fs::canonicalize(file_path).ok()?;
            Some(a == b)
        })
        .unwrap_or(false);

    if !inside_approved && !matches_task_output {
        return Err(PlatformError::Security(
            crate::core::security::SecurityError::PathOutsideApprovedRoot(
                file_path.display().to_string(),
            ),
        ));
    }

    Ok(std::fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf()))
}

#[cfg(target_os = "macos")]
pub fn open_media_file(
    file_path: &Path,
    approved_roots: &[PathBuf],
    exact_verified_path: Option<&Path>,
) -> Result<(), PlatformError> {
    let safe_path = verify_file_access(file_path, approved_roots, exact_verified_path)?;
    let status = std::process::Command::new("/usr/bin/open")
        .arg("--")
        .arg(&safe_path)
        .status()
        .map_err(|e| PlatformError::LaunchFailed(e.to_string()))?;
    if !status.success() {
        return Err(PlatformError::LaunchFailed(format!(
            "macOS open exited with code {:?}",
            status.code()
        )));
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn open_media_file(
    file_path: &Path,
    approved_roots: &[PathBuf],
    exact_verified_path: Option<&Path>,
) -> Result<(), PlatformError> {
    let _ = verify_file_access(file_path, approved_roots, exact_verified_path)?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn show_in_folder(
    file_path: &Path,
    approved_roots: &[PathBuf],
    exact_verified_path: Option<&Path>,
) -> Result<(), PlatformError> {
    let safe_path = verify_file_access(file_path, approved_roots, exact_verified_path)?;
    let status = std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg("--")
        .arg(&safe_path)
        .status()
        .map_err(|e| PlatformError::LaunchFailed(e.to_string()))?;
    if !status.success() {
        return Err(PlatformError::LaunchFailed(format!(
            "Finder reveal exited with code {:?}",
            status.code()
        )));
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn show_in_folder(
    file_path: &Path,
    approved_roots: &[PathBuf],
    exact_verified_path: Option<&Path>,
) -> Result<(), PlatformError> {
    let _ = verify_file_access(file_path, approved_roots, exact_verified_path)?;
    Ok(())
}

/// Extracts all valid `http://` and `https://` URLs from raw text, multi-URL drops,
/// or `.webloc`/`.url` text content while preserving input order.
pub fn extract_valid_urls_from_text(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cleaned = trimmed
            .strip_prefix("URL=")
            .or_else(|| trimmed.strip_prefix("url="))
            .unwrap_or(trimmed)
            .trim();
        if let Ok(parsed) = validate_download_url(cleaned) {
            let s = parsed.to_string();
            if !out.contains(&s) {
                out.push(s);
            }
            continue;
        }
        for token in cleaned.split_whitespace() {
            if token.starts_with("http://") || token.starts_with("https://") {
                if let Ok(parsed) = validate_download_url(token) {
                    let s = parsed.to_string();
                    if !out.contains(&s) {
                        out.push(s);
                    }
                }
            }
        }
    }
    out
}

/// Reads the macOS clipboard cleanly using `/usr/bin/pbpaste` and extracts http(s) links.
#[cfg(target_os = "macos")]
pub fn read_clipboard_http_urls() -> Vec<String> {
    let Ok(out) = std::process::Command::new("/usr/bin/pbpaste")
        .env("LANG", "en_US.UTF-8")
        .stdin(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() || out.stdout.is_empty() {
        return Vec::new();
    }
    let slice = if out.stdout.len() > 65536 {
        &out.stdout[..65536]
    } else {
        &out.stdout[..]
    };
    let text = String::from_utf8_lossy(slice);
    extract_valid_urls_from_text(&text)
}

#[cfg(not(target_os = "macos"))]
pub fn read_clipboard_http_urls() -> Vec<String> {
    Vec::new()
}

pub fn read_clipboard_http_url() -> Option<String> {
    read_clipboard_http_urls().into_iter().next()
}
