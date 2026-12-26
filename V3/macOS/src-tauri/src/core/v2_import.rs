use crate::core::security::{sanitize_filename_stem, validate_download_url};
use crate::core::state_machine::TaskState;
use crate::db::repository::{
    list_tasks, load_advanced_settings, load_simple_settings, save_advanced_settings,
    save_simple_settings, EngineKind, OutputKind, TaskRecord,
};
use crate::db::Database;
use crate::engines::ytdlp::canonicalize_url;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct V2SettingsJson {
    dir: Option<String>,
    vformat: Option<String>,
    aformat: Option<String>,
    quality: Option<String>,
    parallel: Option<usize>,
    timeout: Option<u64>,
    retries: Option<i64>,
    subs: Option<bool>,
    thumbs: Option<bool>,
    meta: Option<bool>,
    proxy: Option<bool>,
    ptype: Option<String>,
    phost: Option<String>,
    pport: Option<String>,
    tmpl: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct V2JobJson {
    id: String,
    url: String,
    #[serde(rename = "canonicalUrl")]
    canonical_url: Option<String>,
    #[serde(rename = "videoId")]
    video_id: Option<String>,
    platform: Option<String>,
    title: Option<String>,
    uploader: Option<String>,
    thumbnail: Option<String>,
    duration: Option<f64>,
    engine: Option<String>,
    vformat: Option<String>,
    aformat: Option<String>,
    quality: Option<String>,
    dir: Option<String>,
    status: Option<String>,
    file: Option<String>,
    #[serde(rename = "createdAt")]
    created_at: Option<i64>,
    #[serde(rename = "completedAt")]
    completed_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct V2ImportPreview {
    pub v2_dir: String,
    pub v2_dir_found: bool,
    pub settings_found: bool,
    pub detected_save_dir: Option<String>,
    pub history_importable_count: usize,
    pub queue_importable_count: usize,
    pub skipped_duplicates_count: usize,
    pub skipped_invalid_count: usize,
    pub sample_titles: Vec<String>,
    pub security_note: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct V2ImportRequest {
    pub v2_dir: Option<String>,
    pub import_settings: bool,
    pub import_history: bool,
    pub import_queue: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct V2ImportResult {
    pub settings_imported: bool,
    pub history_imported: usize,
    pub queue_imported: usize,
    pub skipped_duplicates: usize,
    pub skipped_invalid: usize,
    pub backup_path: String,
}

pub fn default_v2_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        return std::env::var_os("HOME").map(|h| {
            PathBuf::from(h)
                .join("Library")
                .join("Application Support")
                .join("GrabberDownloader")
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("GrabberDownloader"))
    }
}

fn read_json_slice_readonly<T: for<'de> Deserialize<'de>>(path: &Path) -> Vec<T> {
    if !path.is_file() {
        return Vec::new();
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<T>>(&raw).unwrap_or_default()
}

fn read_v2_settings_readonly(path: &Path) -> Option<V2SettingsJson> {
    if !path.is_file() {
        return None;
    }
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<V2SettingsJson>(&raw).ok()
}

fn existing_keys(tasks: &[TaskRecord]) -> HashSet<(String, String)> {
    tasks
        .iter()
        .map(|t| {
            (
                t.media_key.to_ascii_lowercase(),
                t.output_kind.as_str().to_string(),
            )
        })
        .collect()
}

fn job_to_media_identity(job: &V2JobJson) -> Result<(String, String, String, OutputKind), ()> {
    let valid_url = validate_download_url(&job.url).map_err(|_| ())?;
    let canon = canonicalize_url(valid_url.as_str());
    let platform = job
        .platform
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&canon.platform);
    let vid = job
        .video_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&canon.video_id);
    let media_key = if !vid.is_empty() && platform != "web" {
        format!("{platform}:{vid}").to_ascii_lowercase()
    } else {
        job.canonical_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(canon.canonical_url.as_str())
            .to_ascii_lowercase()
    };
    let is_audio = job
        .vformat
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("audio") || v.eq_ignore_ascii_case("none"));
    let output_kind = if is_audio {
        OutputKind::Audio
    } else {
        OutputKind::Video
    };
    Ok((
        valid_url.to_string(),
        canon.canonical_url,
        media_key,
        output_kind,
    ))
}

/// Strictly READ-ONLY preview of Grabber V2 (`%APPDATA%/GrabberDownloader`) data.
/// Never touches any V2 file and ignores V2 binaries (`yt-dlp.exe`, `ffmpeg.exe`, `spotdl.exe`, `Grabber.exe`).
pub fn preview_v2_import(db: &Database, custom_v2_dir: Option<&Path>) -> V2ImportPreview {
    let v2_dir = custom_v2_dir
        .map(Path::to_path_buf)
        .or_else(default_v2_data_dir)
        .unwrap_or_else(|| PathBuf::from("."));

    if !v2_dir.is_dir() {
        return V2ImportPreview {
            v2_dir: v2_dir.display().to_string(),
            v2_dir_found: false,
            settings_found: false,
            detected_save_dir: None,
            history_importable_count: 0,
            queue_importable_count: 0,
            skipped_duplicates_count: 0,
            skipped_invalid_count: 0,
            sample_titles: Vec::new(),
            security_note: "V2 folder not found; no V2 data will be modified.".to_string(),
        };
    }

    let settings = read_v2_settings_readonly(&v2_dir.join("settings.json"));
    let history_jobs = read_json_slice_readonly::<V2JobJson>(&v2_dir.join("history.json"));
    let active_jobs = read_json_slice_readonly::<V2JobJson>(&v2_dir.join("jobs.json"));

    let existing = list_tasks(db, true).unwrap_or_default();
    let mut seen = existing_keys(&existing);

    let mut history_count = 0usize;
    let mut queue_count = 0usize;
    let mut dup_count = 0usize;
    let mut invalid_count = 0usize;
    let mut samples = Vec::new();

    for job in history_jobs.iter().chain(active_jobs.iter()) {
        let Ok((_, _, media_key, output_kind)) = job_to_media_identity(job) else {
            invalid_count += 1;
            continue;
        };
        let key = (media_key, output_kind.as_str().to_string());
        if !seen.insert(key) {
            dup_count += 1;
            continue;
        }
        let is_done = job.status.as_deref() == Some("done");
        if is_done {
            history_count += 1;
        } else {
            queue_count += 1;
        }
        if samples.len() < 5 {
            if let Some(t) = job
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                samples.push(t.to_string());
            }
        }
    }

    V2ImportPreview {
        v2_dir: v2_dir.display().to_string(),
        v2_dir_found: true,
        settings_found: settings.is_some(),
        detected_save_dir: settings.as_ref().and_then(|s| s.dir.clone()),
        history_importable_count: history_count,
        queue_importable_count: queue_count,
        skipped_duplicates_count: dup_count,
        skipped_invalid_count: invalid_count,
        sample_titles: samples,
        security_note: "Read-only import: V2 files are never modified, V2 binaries and raw proxy passwords are never copied, and a V3 backup is created before importing.".to_string(),
    }
}

/// Imports user-selected V2 categories safely into V3 SQLite after creating a WAL-safe backup.
pub fn execute_v2_import(
    db: &Database,
    temp_root: &Path,
    default_save_dir: &Path,
    req: &V2ImportRequest,
) -> Result<V2ImportResult, String> {
    let v2_dir = req
        .v2_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(default_v2_data_dir)
        .ok_or_else(|| "Could not determine Grabber V2 data directory.".to_string())?;

    if !v2_dir.is_dir() {
        return Err(format!(
            "Grabber V2 folder does not exist at '{}'.",
            v2_dir.display()
        ));
    }

    // Mandatory pre-import WAL-safe V3 database backup!
    let backup_path = db
        .create_backup()
        .map_err(|e| format!("Pre-import backup failed: {e}"))?;

    let mut settings_imported = false;
    if req.import_settings {
        if let Some(v2s) = read_v2_settings_readonly(&v2_dir.join("settings.json")) {
            let mut simple = load_simple_settings(db, &default_save_dir.display().to_string())
                .map_err(|e| e.to_string())?;
            if let Some(dir) = v2s.dir.filter(|s| !s.trim().is_empty()) {
                let p = Path::new(&dir);
                if p.is_absolute() {
                    simple.default_save_dir = dir;
                }
            }
            if let Some(q) = v2s.quality.filter(|s| !s.trim().is_empty()) {
                simple.default_quality = q;
            }
            save_simple_settings(db, &simple).map_err(|e| e.to_string())?;

            let mut adv = load_advanced_settings(db).map_err(|e| e.to_string())?;
            if let Some(par) = v2s.parallel {
                adv.max_concurrent_downloads = par.clamp(1, 6);
            }
            if let Some(t) = v2s.timeout {
                adv.connect_timeout_secs = t.clamp(5, 120);
            }
            if let Some(r) = v2s.retries {
                adv.max_retries = r.clamp(0, 10);
            }
            if let Some(m) = v2s.meta {
                adv.embed_metadata = m;
            }
            if let Some(th) = v2s.thumbs {
                adv.embed_thumbnail = th;
            }
            // Note: import non-secret proxy host/port only if valid, NEVER copy plain passwords!
            if v2s.proxy.unwrap_or(false) {
                if let (Some(scheme), Some(host), Some(port_s)) = (
                    v2s.ptype.as_deref(),
                    v2s.phost.as_deref(),
                    v2s.pport.as_deref(),
                ) {
                    if let Ok(port) = port_s.trim().parse::<u16>() {
                        if crate::core::security::validate_proxy_config(scheme, host, port).is_ok()
                        {
                            adv.proxy_enabled = true;
                            adv.proxy_scheme = scheme.trim().to_ascii_lowercase();
                            adv.proxy_host = host.trim().to_string();
                            adv.proxy_port = port;
                        }
                    }
                }
            }
            save_advanced_settings(db, &adv).map_err(|e| e.to_string())?;
            settings_imported = true;
        }
    }

    let mut history_imported = 0usize;
    let mut queue_imported = 0usize;
    let mut skipped_duplicates = 0usize;
    let mut skipped_invalid = 0usize;

    if req.import_history || req.import_queue {
        let history_jobs = read_json_slice_readonly::<V2JobJson>(&v2_dir.join("history.json"));
        let active_jobs = read_json_slice_readonly::<V2JobJson>(&v2_dir.join("jobs.json"));
        let existing = list_tasks(db, true).map_err(|e| e.to_string())?;
        let mut seen = existing_keys(&existing);
        let now = chrono::Utc::now().timestamp_millis();

        let mut to_insert = Vec::new();
        for job in history_jobs.into_iter().chain(active_jobs) {
            let is_done = job.status.as_deref() == Some("done");
            if (is_done && !req.import_history) || (!is_done && !req.import_queue) {
                continue;
            }
            let Ok((url, canonical_url, media_key, output_kind)) = job_to_media_identity(&job)
            else {
                skipped_invalid += 1;
                continue;
            };
            if !seen.insert((media_key.clone(), output_kind.as_str().to_string())) {
                skipped_duplicates += 1;
                continue;
            }

            let engine = match job.engine.as_deref() {
                Some("hls") => EngineKind::Hls,
                Some("direct") => EngineKind::Direct,
                _ => EngineKind::Ytdlp,
            };
            let format_ext = match output_kind {
                OutputKind::Audio => job.aformat.clone().unwrap_or_else(|| "m4a".to_string()),
                OutputKind::Video => job.vformat.clone().unwrap_or_else(|| "mp4".to_string()),
            };
            let title = sanitize_filename_stem(
                job.title
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&url),
            );
            let save_dir_str = job
                .dir
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| default_save_dir.display().to_string());
            let new_id = Uuid::new_v4().to_string();
            let tdir = temp_root.join(&new_id);
            let state = if is_done {
                TaskState::Completed
            } else {
                TaskState::Paused
            };
            let final_path = if is_done {
                job.file
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
            } else {
                None
            };
            let file_missing = if is_done {
                final_path
                    .as_deref()
                    .map(|p| !Path::new(p).is_file())
                    .unwrap_or(true)
            } else {
                false
            };

            to_insert.push((
                new_id,
                url,
                canonical_url,
                media_key,
                output_kind,
                engine,
                state,
                title,
                job.uploader,
                job.thumbnail,
                job.duration.map(|d| d.round() as i64),
                job.quality.unwrap_or_else(|| "best".to_string()),
                format_ext,
                save_dir_str,
                tdir.display().to_string(),
                final_path,
                file_missing,
                job.created_at.unwrap_or(now),
                job.completed_at,
                is_done,
            ));
        }

        if !to_insert.is_empty() {
            db.with_tx(|tx| {
                let mut max_order: i64 = tx.query_row(
                    "SELECT COALESCE(MAX(queue_order), 0) FROM tasks",
                    [],
                    |r| r.get(0),
                )?;
                for row in &to_insert {
                    max_order += 1;
                    tx.execute(
                        "INSERT INTO tasks (
                            id, url, canonical_url, media_key, output_kind, engine, state,
                            title, uploader, thumbnail_url, duration_secs, quality, format_ext,
                            save_dir, temp_dir, final_path, file_missing, queue_order,
                            progress, max_retries, created_at, updated_at, completed_at
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, 3, ?20, ?21, ?22)",
                        rusqlite::params![
                            row.0,
                            row.1,
                            row.2,
                            row.3,
                            row.4.as_str(),
                            row.5.as_str(),
                            row.6.as_db_str(),
                            row.7,
                            row.8,
                            row.9,
                            row.10,
                            row.11,
                            row.12,
                            row.13,
                            row.14,
                            row.15,
                            if row.16 { 1 } else { 0 },
                            max_order,
                            if row.19 { 100.0 } else { 0.0 },
                            row.17,
                            now,
                            row.18,
                        ],
                    )?;
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;

            for row in &to_insert {
                if row.19 {
                    history_imported += 1;
                } else {
                    queue_imported += 1;
                }
            }
        }
    }

    Ok(V2ImportResult {
        settings_imported,
        history_imported,
        queue_imported,
        skipped_duplicates,
        skipped_invalid,
        backup_path: backup_path.display().to_string(),
    })
}
