use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_PROXY_CRED_TARGET: &str = "GrabberV3:proxy_auth";
const MAX_COOKIE_FILE_BYTES: u64 = 5 * 1024 * 1024; // 5 MB safety limit
pub const SUPPORTED_BROWSERS: &[&str] = &[
    "chrome", "edge", "firefox", "brave", "opera", "vivaldi", "chromium",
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
            // Some extensions write `#HttpOnly_.youtube.com\tTRUE\t...`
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

/// Rejects symlinks, junctions, and Windows reparse points when checking cookie paths.
fn reject_reparse_or_symlink(path: &Path, label: &str) -> Result<fs::Metadata, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Cannot inspect {label}: {e}"))?;
    if meta.file_type().is_symlink() {
        return Err(format!("Refusing {label}: symbolic links are not allowed."));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return Err(format!(
                "Refusing {label}: NTFS reparse points/junctions are not allowed."
            ));
        }
    }
    Ok(meta)
}

/// Validates and copies an external Netscape cookie file into `secrets_dir/cookies.txt`
/// with restrictive per-user Windows DACL permissions, without exposing raw contents to SQLite or frontend state.
pub fn import_netscape_cookie_file(secrets_dir: &Path, source: &Path) -> Result<usize, String> {
    let meta = reject_reparse_or_symlink(source, "cookie file")?;
    if !meta.is_file() {
        return Err("Selected cookie path is not a regular file.".to_string());
    }
    if meta.len() > MAX_COOKIE_FILE_BYTES {
        return Err("Cookie file exceeds the 5 MB safety limit.".to_string());
    }
    let content = fs::read_to_string(source)
        .map_err(|_| "Cookie file must be valid UTF-8 Netscape cookies.txt text.".to_string())?;
    let count = validate_netscape_cookie_text(&content)?;

    if secrets_dir.exists() {
        let dir_meta = reject_reparse_or_symlink(secrets_dir, "secrets folder")?;
        if !dir_meta.is_dir() {
            return Err("Secrets path exists and is not a directory.".to_string());
        }
    } else {
        fs::create_dir_all(secrets_dir)
            .map_err(|e| format!("Failed to prepare secrets folder: {e}"))?;
    }
    harden_secret_permissions(secrets_dir)?;

    let dest = secrets_cookie_path(secrets_dir);
    if dest.exists() {
        let _ = reject_reparse_or_symlink(&dest, "existing cookie destination")?;
    }
    let tmp = secrets_dir.join("cookies.tmp");
    if tmp.exists() {
        let _ = reject_reparse_or_symlink(&tmp, "staging cookie path")?;
        let _ = fs::remove_file(&tmp);
    }
    fs::write(&tmp, content.as_bytes())
        .map_err(|e| format!("Failed to write protected cookie copy: {e}"))?;
    harden_secret_permissions(&tmp)?;
    fs::rename(&tmp, &dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to finalize cookie file: {e}")
    })?;
    harden_secret_file_attributes(&dest);
    harden_secret_permissions(&dest)?;
    Ok(count)
}

pub fn count_stored_cookies(secrets_dir: &Path) -> usize {
    let path = secrets_cookie_path(secrets_dir);
    if reject_reparse_or_symlink(&path, "cookie file").is_err() {
        return 0;
    }
    let Ok(content) = fs::read_to_string(&path) else {
        return 0;
    };
    validate_netscape_cookie_text(&content).unwrap_or(0)
}

pub fn remove_stored_cookie_file(secrets_dir: &Path) -> Result<(), String> {
    if secrets_dir.exists() {
        let _ = reject_reparse_or_symlink(secrets_dir, "secrets folder")?;
    }
    let path = secrets_cookie_path(secrets_dir);
    if fs::symlink_metadata(&path).is_ok() {
        reject_reparse_or_symlink(&path, "stored cookie file")?;
        // Best-effort overwrite before unlinking (note: SSD wear-leveling and volume snapshots
        // mean standard file overwrite+unlink cannot guarantee physical storage erasure).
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
            "Unsupported browser '{raw}'. Choose Chrome, Edge, Firefox, Brave, Opera, or Vivaldi."
        ))
    }
}

#[cfg(windows)]
fn current_user_sid_string() -> Result<String, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(format!(
                "OpenProcessToken failed ({})",
                std::io::Error::last_os_error()
            ));
        }

        let mut needed: u32 = 0;
        let _ = GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return Err("Failed sizing user token info".to_string());
        }

        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr() as *mut _,
            needed,
            &mut needed,
        );
        let _ = CloseHandle(token);
        if ok == 0 {
            return Err(format!(
                "GetTokenInformation failed ({})",
                std::io::Error::last_os_error()
            ));
        }

        let token_user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut sid_str: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(token_user.User.Sid, &mut sid_str) == 0 || sid_str.is_null() {
            return Err(format!(
                "ConvertSidToStringSidW failed ({})",
                std::io::Error::last_os_error()
            ));
        }

        let mut len = 0usize;
        while *sid_str.add(len) != 0 {
            len += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(sid_str, len));
        let _ = LocalFree(sid_str as _);
        Ok(sid)
    }
}

/// Restricts Windows DACL on secret storage directories and cookie files exclusively to
/// the current user and Local SYSTEM (protected DACL strips broad inherited Users access).
#[cfg(windows)]
pub fn harden_secret_permissions(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        SetFileSecurityW, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    };

    let sid = current_user_sid_string()?;
    let sddl = format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)");
    let sddl_w: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
    let path_w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();

    unsafe {
        let mut psd = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_w.as_ptr(),
            SDDL_REVISION_1,
            &mut psd,
            std::ptr::null_mut(),
        ) == 0
            || psd.is_null()
        {
            return Err(format!(
                "ConvertStringSecurityDescriptorToSecurityDescriptorW failed ({})",
                std::io::Error::last_os_error()
            ));
        }

        let ok = SetFileSecurityW(
            path_w.as_ptr(),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            psd,
        );
        let err = std::io::Error::last_os_error();
        let _ = LocalFree(psd);
        if ok == 0 {
            return Err(format!("SetFileSecurityW failed for cookie store: {err}"));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn harden_secret_permissions(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn harden_secret_file_attributes(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NOT_CONTENT_INDEXED,
    };
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        SetFileAttributesW(
            wide.as_mut_ptr(),
            FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED,
        );
    }
}

#[cfg(not(windows))]
fn harden_secret_file_attributes(_path: &Path) {}

/// Saves proxy username/password securely in Windows Credential Manager (never in SQLite or logs).
#[cfg(windows)]
pub fn save_proxy_credentials(target: &str, username: &str, password: &str) -> Result<(), String> {
    use std::ffi::c_void;
    use windows_sys::Win32::Security::Credentials::{
        CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    let mut target_w: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let mut user_w: Vec<u16> = username.trim().encode_utf16().chain(Some(0)).collect();
    let mut secret_bytes = password.as_bytes().to_vec();

    let cred = CREDENTIALW {
        Flags: 0,
        Type: CRED_TYPE_GENERIC,
        TargetName: target_w.as_mut_ptr(),
        Comment: std::ptr::null_mut(),
        LastWritten: Default::default(),
        CredentialBlobSize: secret_bytes.len() as u32,
        CredentialBlob: if secret_bytes.is_empty() {
            std::ptr::null_mut()
        } else {
            secret_bytes.as_mut_ptr()
        },
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: std::ptr::null_mut(),
        UserName: user_w.as_mut_ptr(),
    };

    let ok = unsafe { CredWriteW(&cred as *const CREDENTIALW, 0) };
    // Scrub local secret buffers after API call
    secret_bytes.fill(0);
    user_w.fill(0);
    target_w.fill(0);
    let _ = std::mem::size_of::<c_void>();
    if ok == 0 {
        return Err(format!(
            "Could not save proxy credentials in Windows Credential Manager (error {})",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn save_proxy_credentials(
    _target: &str,
    _username: &str,
    _password: &str,
) -> Result<(), String> {
    Err("Windows Credential Manager is only available on Windows.".to_string())
}

#[cfg(windows)]
pub fn load_proxy_credentials(target: &str) -> Option<(String, String)> {
    use windows_sys::Win32::Security::Credentials::{
        CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
    };

    let target_w: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let mut pcred: *mut CREDENTIALW = std::ptr::null_mut();
    let ok = unsafe { CredReadW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0, &mut pcred) };
    if ok == 0 || pcred.is_null() {
        return None;
    }

    let result = unsafe {
        let c = &*pcred;
        let username = if !c.UserName.is_null() {
            let mut len = 0usize;
            while *c.UserName.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(c.UserName, len))
        } else {
            String::new()
        };
        let password = if !c.CredentialBlob.is_null() && c.CredentialBlobSize > 0 {
            let slice = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            String::from_utf8_lossy(slice).into_owned()
        } else {
            String::new()
        };
        CredFree(pcred as *const _);
        (username, password)
    };
    Some(result)
}

#[cfg(not(windows))]
pub fn load_proxy_credentials(_target: &str) -> Option<(String, String)> {
    None
}

#[cfg(windows)]
pub fn delete_proxy_credentials(target: &str) -> Result<(), String> {
    use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
    use windows_sys::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

    let target_w: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let ok = unsafe { CredDeleteW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0) };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
            return Ok(());
        }
        return Err(format!("Could not remove proxy credentials: {err}"));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn delete_proxy_credentials(_target: &str) -> Result<(), String> {
    Ok(())
}
