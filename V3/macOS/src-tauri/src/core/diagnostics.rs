use crate::core::security::redact_secrets;
use crate::db::repository::{AdvancedSettings, CoreStatusSnapshot};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_IN_MEMORY_LOGS: usize = 1500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp_ms: i64,
    pub level: String,
    pub category: String,
    pub task_id: Option<String>,
    pub message: String,
}

/// Bounded, secret-redacted diagnostic log store backed by daily log files inside `logs_dir`.
pub struct DiagnosticLogger {
    logs_dir: PathBuf,
    entries: Mutex<VecDeque<LogEntry>>,
}

impl DiagnosticLogger {
    pub fn new(logs_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&logs_dir);
        Self {
            logs_dir,
            entries: Mutex::new(VecDeque::with_capacity(256)),
        }
    }

    pub fn record(&self, level: &str, category: &str, task_id: Option<&str>, raw_message: &str) {
        let clean_msg = redact_secrets(raw_message);
        let now_ms = chrono::Utc::now().timestamp_millis();
        let entry = LogEntry {
            timestamp_ms: now_ms,
            level: level.to_string(),
            category: category.to_string(),
            task_id: task_id.map(str::to_string),
            message: clean_msg.clone(),
        };

        if let Ok(mut buf) = self.entries.lock() {
            if buf.len() >= MAX_IN_MEMORY_LOGS {
                buf.pop_front();
            }
            buf.push_back(entry.clone());
        }

        let date_str = chrono::Utc::now().format("%Y-%m-%d").to_string();
        let log_file = self.logs_dir.join(format!("grabber-{date_str}.log"));
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_file) {
            let ts = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let task_tag = task_id.unwrap_or("-");
            let _ = writeln!(f, "[{ts}] [{level}] [{category}] [{task_tag}] {clean_msg}");
        }
    }

    pub fn list_recent(&self, limit: usize) -> Vec<LogEntry> {
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().rev().take(limit.max(1)).cloned().collect()
    }

    pub fn prune_old_logs(&self, retention_days: u32) {
        let max_age_secs = (retention_days.clamp(1, 365) as u64) * 86_400;
        let now = std::time::SystemTime::now();
        let Ok(rd) = fs::read_dir(&self.logs_dir) else {
            return;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("log") {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if let Ok(modified) = meta.modified() {
                    if let Ok(age) = now.duration_since(modified) {
                        if age.as_secs() > max_age_secs {
                            let _ = fs::remove_file(path);
                        }
                    }
                }
            }
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DiagnosticBundle {
    pub exported_at_utc: String,
    pub app_version: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
    pub core: CoreStatusSnapshot,
    pub ytdlp_present: bool,
    pub ffmpeg_present: bool,
    pub ffprobe_present: bool,
    pub advanced_settings_redacted: AdvancedSettings,
    pub task_summary: Vec<DiagnosticTaskSummary>,
    pub recent_logs: Vec<LogEntry>,
}

#[derive(Debug, Serialize)]
pub struct DiagnosticTaskSummary {
    pub id: String,
    pub state: String,
    pub engine: String,
    pub output_kind: String,
    pub quality: String,
    pub format_ext: String,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub error_details: Option<String>,
}

pub fn write_redacted_diagnostics_bundle(
    dest_path: &Path,
    bundle: &DiagnosticBundle,
) -> Result<(), String> {
    let raw_json = serde_json::to_string_pretty(bundle)
        .map_err(|e| format!("Failed to serialize diagnostic bundle: {e}"))?;
    // Second-pass redaction guarantee across serialized output
    let redacted = redact_secrets(&raw_json);
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create folder: {e}"))?;
    }
    fs::write(dest_path, redacted.as_bytes())
        .map_err(|e| format!("Cannot write diagnostic bundle: {e}"))?;
    Ok(())
}
