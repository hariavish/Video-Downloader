use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_PROXY_CRED_TARGET: &str = "GrabberV3:proxy_auth";
const KEYCHAIN_ACCOUNT_NAME: &str = "proxy_credentials";
const MAX_COOKIE_FILE_BYTES: u64 = 5 * 1024 * 1024; // 5 MB safety limit
pub const SUPPORTED_BROWSERS: &[&str] = &[
    "safari", "chrome", "edge", "firefox", "brave", "opera", "vivaldi", "chromium",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthStatusInfo {
    pub auth_mode: String,
    pub browser_name: String,
    pub cookie_file_present: bool,
    pub cookie_entry_count: usize,
    pub has_proxy_credentials: bool,
    pub proxy_username: Option<String>,
}

pub fn secrets_cookie_path(secrets_dir: &Path) -> PathBuf {
    secrets_dir.join("cookies.txt")
}

/// Validates that `content` looks like a genuine Netscape HTTP Cookie File
/// (not HTML, JSON, executable binary, or empty noise) and returns parsed cookie entry count.
pub fn validate_netscape_cookie_text(content: &str) -> Result<usize, String> {
    if content.trim().is_empty() {
        return Err("The selected cookie file is empty.".to_string());
    }
    if content.contains('\0') {
        return Err("Invalid binary content in cookie file.".to_string());
    }
    let trimmed_start = content.trim_start();
    if trimmed_start.starts_with('<') || trimmed_start.starts_with('{') {
        return Err("Expected a Netscape cookies.txt file, not HTML or JSON.".to_string());
    }

    let mut cookie_count = 0usize;
    let mut saw_header = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            if line.to_ascii_lowercase().contains("netscape") {
                saw_header = true;
            }
            if let Some(stripped) = line.strip_prefix("#HttpOnly_") {
                let cols: Vec<&str> = stripped.split('\t').collect();
                if cols.len() >= 7 {
                    cookie_count += 1;
                }
            }
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 7 {
            return Err("Cookie file must use Netscape 7-column tab-separated format.".to_string());
        }
        cookie_count += 1;
    }

    if cookie_count == 0 {
        return Err(if saw_header {
            "The Netscape cookie file contains zero cookie entries.".to_string()
        } else {
            "No valid Netscape cookie rows were found.".to_string()
        });
    }

    Ok(cookie_count)
}

/// Rejects symlinks when inspecting cookie paths.
fn reject_symlink(path: &Path, label: &str) -> Result<fs::Metadata, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Cannot inspect {label}: {e}"))?;
    if meta.file_type().is_symlink() {
        return Err(format!("Refusing {label}: symbolic links are not allowed."));
    }
    Ok(meta)
}

/// Validates and copies an external Netscape cookie file into `secrets_dir/cookies.txt`
/// with restrictive POSIX `0o700` / `0o600` owner-only permissions.
pub fn import_netscape_cookie_file(secrets_dir: &Path, source: &Path) -> Result<usize, String> {
    let meta = reject_symlink(source, "cookie file")?;
    if !meta.is_file() {
        return Err("Selected cookie path is not a regular file.".to_string());
    }
    if meta.len() > MAX_COOKIE_FILE_BYTES {
        return Err("Cookie file exceeds the 5 MB safety limit.".to_string());
    }
    let content = fs::read_to_string(source)
        .map_err(|_| "Cookie file must be valid UTF-8 Netscape cookies.txt text.".to_string())?;
    let count = validate_netscape_cookie_text(&content)?;

    if fs::symlink_metadata(secrets_dir).is_ok() {
        let dir_meta = reject_symlink(secrets_dir, "secrets folder")?;
        if !dir_meta.is_dir() {
            return Err("Secrets path exists and is not a directory.".to_string());
        }
    } else {
        fs::create_dir_all(secrets_dir)
            .map_err(|e| format!("Failed to prepare secrets folder: {e}"))?;
    }
    harden_secret_permissions(secrets_dir)?;

    let dest = secrets_cookie_path(secrets_dir);
    if fs::symlink_metadata(&dest).is_ok() {
        let _ = reject_symlink(&dest, "existing cookie destination")?;
    }
    let tmp = secrets_dir.join("cookies.tmp");
    if fs::symlink_metadata(&tmp).is_ok() {
        let _ = reject_symlink(&tmp, "staging cookie path")?;
        let _ = fs::remove_file(&tmp);
    }
    fs::write(&tmp, content.as_bytes())
        .map_err(|e| format!("Failed to write protected cookie copy: {e}"))?;
    harden_secret_permissions(&tmp)?;
    fs::rename(&tmp, &dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to finalize cookie file: {e}")
    })?;
    harden_secret_permissions(&dest)?;
    Ok(count)
}

pub fn count_stored_cookies(secrets_dir: &Path) -> usize {
    let path = secrets_cookie_path(secrets_dir);
    if reject_symlink(&path, "cookie file").is_err() {
        return 0;
    }
    let Ok(content) = fs::read_to_string(&path) else {
        return 0;
    };
    validate_netscape_cookie_text(&content).unwrap_or(0)
}

pub fn remove_stored_cookie_file(secrets_dir: &Path) -> Result<(), String> {
    if fs::symlink_metadata(secrets_dir).is_ok() {
        let _ = reject_symlink(secrets_dir, "secrets folder")?;
    }
    let path = secrets_cookie_path(secrets_dir);
    if fs::symlink_metadata(&path).is_ok() {
        reject_symlink(&path, "stored cookie file")?;
        if let Ok(len) = fs::symlink_metadata(&path).map(|m| m.len()) {
            let zeroes = vec![0u8; len.min(MAX_COOKIE_FILE_BYTES) as usize];
            let _ = fs::write(&path, zeroes);
        }
        fs::remove_file(&path).map_err(|e| format!("Failed to remove cookie file: {e}"))?;
    }
    Ok(())
}

pub fn validate_browser_name(raw: &str) -> Result<String, String> {
    let lower = raw.trim().to_ascii_lowercase();
    if SUPPORTED_BROWSERS.contains(&lower.as_str()) {
        Ok(lower)
    } else {
        Err(format!(
            "Unsupported browser '{raw}'. Choose Safari, Chrome, Edge, Firefox, Brave, Opera, or Vivaldi."
        ))
    }
}

/// Applies strict owner-only POSIX permissions (`0o700` on directories, `0o600` on files).
#[cfg(unix)]
pub fn harden_secret_permissions(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed reading permissions for secret path: {e}"))?;
    let mode = if meta.is_dir() { 0o700 } else { 0o600 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|e| format!("Failed enforcing POSIX {mode:o} permissions: {e}"))
}

#[cfg(not(unix))]
pub fn harden_secret_permissions(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
#[derive(Serialize, Deserialize)]
struct KeychainCredPayload {
    u: String,
    p: String,
}

/// Saves proxy username/password securely in the native macOS Keychain (never in SQLite or logs).
#[cfg(target_os = "macos")]
pub fn save_proxy_credentials(target: &str, username: &str, password: &str) -> Result<(), String> {
    use security_framework::passwords::set_generic_password;

    let payload = KeychainCredPayload {
        u: username.trim().to_string(),
        p: password.to_string(),
    };
    let mut json_bytes =
        serde_json::to_vec(&payload).map_err(|e| format!("Failed encoding credentials: {e}"))?;
    let res = set_generic_password(target, KEYCHAIN_ACCOUNT_NAME, &json_bytes);
    json_bytes.fill(0);
    res.map_err(|e| format!("Could not store proxy credentials in macOS Keychain: {e}"))
}

#[cfg(not(target_os = "macos"))]
pub fn save_proxy_credentials(
    _target: &str,
    _username: &str,
    _password: &str,
) -> Result<(), String> {
    Err("macOS Keychain integration is only available on macOS.".to_string())
}

#[cfg(target_os = "macos")]
pub fn load_proxy_credentials(target: &str) -> Option<(String, String)> {
    use security_framework::passwords::get_generic_password;

    let mut bytes = get_generic_password(target, KEYCHAIN_ACCOUNT_NAME).ok()?;
    let parsed = serde_json::from_slice::<KeychainCredPayload>(&bytes).ok();
    bytes.fill(0);
    parsed.map(|p| (p.u, p.p))
}

#[cfg(not(target_os = "macos"))]
pub fn load_proxy_credentials(_target: &str) -> Option<(String, String)> {
    None
}

#[cfg(target_os = "macos")]
pub fn delete_proxy_credentials(target: &str) -> Result<(), String> {
    use security_framework::passwords::delete_generic_password;

    match delete_generic_password(target, KEYCHAIN_ACCOUNT_NAME) {
        Ok(()) => Ok(()),
        // errSecItemNotFound (-25300): already absent
        Err(e) if e.code() == -25300 => Ok(()),
        Err(e) => Err(format!("Could not remove Keychain proxy credentials: {e}")),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn delete_proxy_credentials(_target: &str) -> Result<(), String> {
    let _ = KEYCHAIN_ACCOUNT_NAME;
    Ok(())
}
