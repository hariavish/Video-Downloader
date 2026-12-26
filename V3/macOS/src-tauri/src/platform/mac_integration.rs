#[cfg(target_os = "macos")]
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const LAUNCH_AGENT_LABEL: &str = "com.grabber.v3";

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

/// Sends a native macOS Notification Center alert via `/usr/bin/osascript` passing title & body
/// as AppleScript `argv` parameters (never interpolated into source text, preventing injection).
#[cfg(target_os = "macos")]
pub fn show_macos_notification(title: &str, message: &str) {
    let clean_title: String = title
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    let clean_body: String = message
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .take(260)
        .collect();
    let _ = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "-e",
            "end run",
            "--",
            &clean_title,
            &clean_body,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

#[cfg(not(target_os = "macos"))]
pub fn show_macos_notification(_title: &str, _message: &str) {}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if !c.is_control() => out.push(c),
            _ => {}
        }
    }
    out
}

pub fn render_launch_agent_plist(exe_path: &Path) -> String {
    let escaped_exe = xml_escape(&exe_path.display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LAUNCH_AGENT_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{escaped_exe}</string>
    <string>--minimized</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>ProcessType</key>
  <string>Interactive</string>
</dict>
</plist>
"#
    )
}

pub fn launch_agent_plist_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| {
        PathBuf::from(h)
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{LAUNCH_AGENT_LABEL}.plist"))
    })
}

/// Manages per-user macOS LaunchAgent login startup (`~/Library/LaunchAgents/com.grabber.v3.plist`).
#[cfg(target_os = "macos")]
pub fn set_macos_run_at_startup(enabled: bool, exe_path: &Path) -> Result<(), String> {
    let plist_path = launch_agent_plist_path()
        .ok_or_else(|| "Could not resolve macOS HOME directory for LaunchAgents.".to_string())?;

    if enabled {
        let Some(parent) = plist_path.parent() else {
            return Err("Invalid LaunchAgents path.".to_string());
        };
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating LaunchAgents directory: {e}"))?;
        let content = render_launch_agent_plist(exe_path);
        let tmp = parent.join(format!("{LAUNCH_AGENT_LABEL}.plist.tmp"));
        fs::write(&tmp, content.as_bytes())
            .map_err(|e| format!("Failed writing LaunchAgent plist: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644));
        }
        fs::rename(&tmp, &plist_path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("Failed activating LaunchAgent plist: {e}")
        })?;
        Ok(())
    } else if plist_path.exists() {
        fs::remove_file(&plist_path).map_err(|e| format!("Failed removing LaunchAgent plist: {e}"))
    } else {
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn set_macos_run_at_startup(_enabled: bool, _exe_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn is_macos_run_at_startup_enabled() -> bool {
    launch_agent_plist_path().is_some_and(|p| p.is_file())
}

#[cfg(not(target_os = "macos"))]
pub fn is_macos_run_at_startup_enabled() -> bool {
    false
}
