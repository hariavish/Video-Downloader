use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopNoticeKind {
    DownloadCompleted,
    DownloadFailed,
    QueueCompleted,
}

pub struct NotificationRateLimiter {
    last_sent: Mutex<Option<Instant>>,
    cooldown: Duration,
}

impl NotificationRateLimiter {
    pub fn new(cooldown: Duration) -> Self {
        Self {
            last_sent: Mutex::new(None),
            cooldown,
        }
    }

    pub fn should_send(
        &self,
        kind: DesktopNoticeKind,
        notify_complete: bool,
        notify_failure: bool,
        notify_queue: bool,
    ) -> bool {
        let allowed_by_pref = match kind {
            DesktopNoticeKind::DownloadCompleted => notify_complete,
            DesktopNoticeKind::DownloadFailed => notify_failure,
            DesktopNoticeKind::QueueCompleted => notify_queue,
        };
        if !allowed_by_pref {
            return false;
        }

        let mut guard = self.last_sent.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        // Queue completion summary always bypasses cooldown if not redundant
        if kind != DesktopNoticeKind::QueueCompleted {
            if let Some(prev) = *guard {
                if now.duration_since(prev) < self.cooldown {
                    return false;
                }
            }
        }
        *guard = Some(now);
        true
    }
}

/// Sends a Windows desktop balloon/toast notification cleanly without spawning any shell process.
#[cfg(windows)]
pub fn show_windows_balloon_notification(hwnd: isize, title: &str, message: &str) {
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    };

    fn copy_wide_clipped(dst: &mut [u16], src: &str) {
        let mut idx = 0usize;
        for u in src.encode_utf16() {
            if idx + 1 >= dst.len() {
                break;
            }
            dst[idx] = u;
            idx += 1;
        }
        if idx < dst.len() {
            dst[idx] = 0;
        }
    }

    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd as _;
    data.uID = 0x4752_4142; // 'GRAB' ephemeral notification id
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_INFO;
    copy_wide_clipped(&mut data.szInfoTitle, title);
    copy_wide_clipped(&mut data.szInfo, message);

    unsafe {
        // NIM_MODIFY updates if already present; otherwise NIM_ADD presents it once cleanly.
        if Shell_NotifyIconW(NIM_MODIFY, &data) == 0 {
            let _ = Shell_NotifyIconW(NIM_ADD, &data);
        }
        let _ = NIM_DELETE;
    }
}

#[cfg(not(windows))]
pub fn show_windows_balloon_notification(_hwnd: isize, _title: &str, _message: &str) {}

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "GrabberV3";

#[cfg(windows)]
pub fn set_windows_run_at_startup(enabled: bool, exe_path: &Path) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    let subkey_w: Vec<u16> = RUN_SUBKEY.encode_utf16().chain(Some(0)).collect();
    let val_name_w: Vec<u16> = RUN_VALUE_NAME.encode_utf16().chain(Some(0)).collect();
    let mut hkey: HKEY = std::ptr::null_mut();

    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if rc != 0 {
        return Err(format!(
            "Could not open Windows Startup registry key (code {rc})"
        ));
    }

    let op_res = if enabled {
        let quoted = format!("\"{}\" --minimized", exe_path.display());
        let val_w: Vec<u16> = quoted.encode_utf16().chain(Some(0)).collect();
        let byte_len = (val_w.len() * 2) as u32;
        let set_rc = unsafe {
            RegSetValueExW(
                hkey,
                val_name_w.as_ptr(),
                0,
                REG_SZ,
                val_w.as_ptr() as *const u8,
                byte_len,
            )
        };
        if set_rc == 0 {
            Ok(())
        } else {
            Err(format!(
                "Failed writing Startup registry value (code {set_rc})"
            ))
        }
    } else {
        let del_rc = unsafe { RegDeleteValueW(hkey, val_name_w.as_ptr()) };
        // ERROR_FILE_NOT_FOUND (2) means already absent
        if del_rc == 0 || del_rc == 2 {
            Ok(())
        } else {
            Err(format!(
                "Failed clearing Startup registry value (code {del_rc})"
            ))
        }
    };

    unsafe {
        RegCloseKey(hkey);
    }
    op_res
}

#[cfg(not(windows))]
pub fn set_windows_run_at_startup(_enabled: bool, _exe_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
pub fn is_windows_run_at_startup_enabled() -> bool {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
    };

    let subkey_w: Vec<u16> = RUN_SUBKEY.encode_utf16().chain(Some(0)).collect();
    let val_name_w: Vec<u16> = RUN_VALUE_NAME.encode_utf16().chain(Some(0)).collect();
    let mut hkey: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if rc != 0 {
        return false;
    }
    let mut len: u32 = 0;
    let q = unsafe {
        RegQueryValueExW(
            hkey,
            val_name_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut len,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    q == 0 && len > 0
}

#[cfg(not(windows))]
pub fn is_windows_run_at_startup_enabled() -> bool {
    false
}
