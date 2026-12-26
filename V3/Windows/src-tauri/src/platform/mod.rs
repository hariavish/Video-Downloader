pub mod win_integration;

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
/// folder if `target_dir` has not been created yet) using native Win32 `GetDiskFreeSpaceExW` (no PowerShell).
#[cfg(windows)]
pub fn get_disk_space(target_dir: &Path) -> DiskSpaceInfo {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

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

    let wide: Vec<u16> = OsStr::new(&cur)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free: u64 = 0;

    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_avail,
            &mut total_bytes,
            &mut total_free,
        )
    };

    if ok != 0 && total_bytes > 0 {
        DiskSpaceInfo {
            supported: true,
            free_bytes: free_avail,
            total_bytes,
        }
    } else {
        DiskSpaceInfo {
            supported: false,
            free_bytes: 0,
            total_bytes: 0,
        }
    }
}

#[cfg(not(windows))]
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

#[cfg(windows)]
pub fn open_media_file(
    file_path: &Path,
    approved_roots: &[PathBuf],
    exact_verified_path: Option<&Path>,
) -> Result<(), PlatformError> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let safe_path = verify_file_access(file_path, approved_roots, exact_verified_path)?;
    let verb: Vec<u16> = OsStr::new("open")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let target: Vec<u16> = safe_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let res = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) <= 32 {
        return Err(PlatformError::LaunchFailed(format!(
            "Windows ShellExecute returned code {}",
            res as isize
        )));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn open_media_file(
    file_path: &Path,
    approved_roots: &[PathBuf],
    exact_verified_path: Option<&Path>,
) -> Result<(), PlatformError> {
    let _ = verify_file_access(file_path, approved_roots, exact_verified_path)?;
    Ok(())
}

#[cfg(windows)]
pub fn show_in_folder(
    file_path: &Path,
    approved_roots: &[PathBuf],
    exact_verified_path: Option<&Path>,
) -> Result<(), PlatformError> {
    let safe_path = verify_file_access(file_path, approved_roots, exact_verified_path)?;
    // Strip Windows verbatim \\?\ prefix for explorer.exe /select,
    let display = safe_path.display().to_string();
    let clean = display.strip_prefix(r"\\?\").unwrap_or(&display);
    std::process::Command::new("explorer.exe")
        .arg(format!("/select,{clean}"))
        .spawn()
        .map_err(|e| PlatformError::LaunchFailed(e.to_string()))?;
    Ok(())
}

#[cfg(not(windows))]
pub fn show_in_folder(
    file_path: &Path,
    approved_roots: &[PathBuf],
    exact_verified_path: Option<&Path>,
) -> Result<(), PlatformError> {
    let _ = verify_file_access(file_path, approved_roots, exact_verified_path)?;
    Ok(())
}

/// Extracts all valid `http://` and `https://` URLs from raw text, multi-URL drops,
/// or Windows `.url` bookmark content while preserving input order.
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
        // Handle whitespace-separated multiple URLs on a single line (e.g. text/x-moz-url or pasted text)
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

/// Reads clipboard text if and only if it contains at least one valid http(s) URL (never auto-downloads).
#[cfg(windows)]
pub fn read_clipboard_http_urls() -> Vec<String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};

    const CF_UNICODETEXT: u32 = 13;

    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return Vec::new();
        }
        if OpenClipboard(null_mut()) == 0 {
            return Vec::new();
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let text = if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 32768 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let decoded = String::from_utf16_lossy(slice);
                GlobalUnlock(handle);
                Some(decoded)
            } else {
                None
            }
        } else {
            None
        };
        CloseClipboard();

        text.map(|t| extract_valid_urls_from_text(&t))
            .unwrap_or_default()
    }
}

#[cfg(not(windows))]
pub fn read_clipboard_http_urls() -> Vec<String> {
    Vec::new()
}

pub fn read_clipboard_http_url() -> Option<String> {
    read_clipboard_http_urls().into_iter().next()
}
