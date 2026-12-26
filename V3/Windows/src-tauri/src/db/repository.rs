use crate::core::state_machine::{StateTransitionError, TaskState};
use crate::db::{Database, DbError};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RepoError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    InvalidTransition(#[from] StateTransitionError),
    #[error("Task '{0}' was not found")]
    TaskNotFound(String),
    #[error("Removal batch '{0}' was not found or already undone")]
    BatchNotFound(String),
    #[error("Invalid state value stored in database: '{0}'")]
    CorruptState(String),
    #[error("Queue items changed after preview ({0}); refresh preview before applying cleanup")]
    StaleBatchState(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    Video,
    Audio,
}

impl OutputKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "audio" => Self::Audio,
            _ => Self::Video,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Ytdlp,
    Hls,
    Direct,
}

impl EngineKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ytdlp => "ytdlp",
            Self::Hls => "hls",
            Self::Direct => "direct",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "hls" => Self::Hls,
            "direct" => Self::Direct,
            _ => Self::Ytdlp,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SimpleSettings {
    pub default_save_dir: String,
    pub default_output_kind: OutputKind,
    pub default_quality: String,
    pub ask_quality_each_time: bool,
    pub offer_clipboard_links: bool,
    pub notify_on_complete: bool,
    pub notify_on_failure: bool,
    pub notify_on_queue_complete: bool,
    pub close_behavior: String,
    pub minimize_to_tray: bool,
    pub start_minimized_to_tray: bool,
    pub launch_at_startup: bool,
    pub confirm_before_exit: bool,
    pub auto_start_downloads: bool,
    pub preserve_playlist_order: bool,
    pub theme: String,
    pub accent_color: String,
    pub list_density: String,
    pub reduce_motion: String,
    pub high_contrast: bool,
    pub font_scale: String,
    pub ui_mode: String,
}

impl Default for SimpleSettings {
    fn default() -> Self {
        Self {
            default_save_dir: String::new(),
            default_output_kind: OutputKind::Video,
            default_quality: "best".to_string(),
            ask_quality_each_time: true,
            offer_clipboard_links: false,
            notify_on_complete: true,
            notify_on_failure: true,
            notify_on_queue_complete: true,
            close_behavior: "tray".to_string(),
            minimize_to_tray: false,
            start_minimized_to_tray: false,
            launch_at_startup: false,
            confirm_before_exit: true,
            auto_start_downloads: true,
            preserve_playlist_order: true,
            theme: "system".to_string(),
            accent_color: "blue".to_string(),
            list_density: "comfortable".to_string(),
            reduce_motion: "system".to_string(),
            high_contrast: false,
            font_scale: "normal".to_string(),
            ui_mode: "simple".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedSettings {
    pub proxy_enabled: bool,
    pub proxy_scheme: String,
    pub proxy_host: String,
    pub proxy_port: u16,
    pub connect_timeout_secs: u64,
    pub read_timeout_secs: u64,
    pub speed_limit_kbps: u64,
    pub max_concurrent_downloads: usize,
    pub max_concurrent_checks: usize,
    pub max_retries: i64,
    pub retry_delay_secs: u64,
    pub auth_mode: String,
    pub browser_name: String,
    pub custom_format_expr: String,
    pub embed_metadata: bool,
    pub embed_thumbnail: bool,
    pub embed_chapters: bool,
    pub fragment_concurrency: u32,
    pub extra_ytdlp_flags: Vec<String>,
    pub preferred_merge_container: String,
    pub audio_bitrate_kbps: u32,
    pub output_template: String,
    pub duplicate_match_mode: crate::core::queue_tools::DuplicateMatchMode,
    pub schedule_window_enabled: bool,
    pub schedule_start_hhmm: String,
    pub schedule_end_hhmm: String,
    pub schedule_days: Vec<u8>,
    pub pause_outside_window: bool,
    pub shutdown_when_done: bool,
    pub log_retention_days: u32,
}

impl Default for AdvancedSettings {
    fn default() -> Self {
        Self {
            proxy_enabled: false,
            proxy_scheme: "http".to_string(),
            proxy_host: String::new(),
            proxy_port: 8080,
            connect_timeout_secs: 30,
            read_timeout_secs: 30,
            speed_limit_kbps: 0,
            max_concurrent_downloads: 2,
            max_concurrent_checks: 2,
            max_retries: 3,
            retry_delay_secs: 2,
            auth_mode: "none".to_string(),
            browser_name: "chrome".to_string(),
            custom_format_expr: String::new(),
            embed_metadata: false,
            embed_thumbnail: false,
            embed_chapters: false,
            fragment_concurrency: 4,
            extra_ytdlp_flags: Vec::new(),
            preferred_merge_container: "auto".to_string(),
            audio_bitrate_kbps: 192,
            output_template: "{title}".to_string(),
            duplicate_match_mode: crate::core::queue_tools::DuplicateMatchMode::FormatAndOutputKind,
            schedule_window_enabled: false,
            schedule_start_hhmm: "01:00".to_string(),
            schedule_end_hhmm: "06:00".to_string(),
            schedule_days: Vec::new(),
            pause_outside_window: false,
            shutdown_when_done: false,
            log_retention_days: 14,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreStatusSnapshot {
    pub app_version: String,
    pub db_path: String,
    pub task_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatDetailMeta {
    pub format_id: String,
    pub ext: String,
    pub resolution: String,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub vcodec: String,
    pub acodec: String,
    pub hdr: Option<String>,
    pub tbr_kbps: Option<f64>,
    pub filesize_bytes: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistEntryMeta {
    pub index: i64,
    pub id: String,
    pub url: String,
    pub title: String,
    pub duration_secs: Option<i64>,
    pub uploader: Option<String>,
    pub thumbnail_url: Option<String>,
    pub unavailable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityOptionMeta {
    pub id: String,
    pub label: String,
    pub height: Option<u32>,
    pub output_kind: OutputKind,
    pub estimate_bytes: Option<i64>,
    pub format_ext: String,
    #[serde(default)]
    pub estimates_by_ext: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LinkMetadata {
    pub is_playlist: bool,
    pub playlist_title: Option<String>,
    pub is_combined_video_playlist: bool,
    pub entries: Vec<PlaylistEntryMeta>,
    pub quality_options: Vec<QualityOptionMeta>,
    #[serde(default)]
    pub available_heights: Vec<u32>,
    #[serde(default)]
    pub unavailable_qualities: Vec<String>,
    #[serde(default)]
    pub detailed_formats: Vec<FormatDetailMeta>,
    pub subtitles_available: bool,
    pub platform: String,
    pub canonical_video_id: String,
    pub playlist_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistGroupRecord {
    pub id: String,
    pub source_url: String,
    pub title: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: String,
    pub url: String,
    pub canonical_url: String,
    pub media_key: String,
    pub output_kind: OutputKind,
    pub engine: EngineKind,
    pub state: TaskState,
    pub prior_state: Option<TaskState>,
    pub title: String,
    pub uploader: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_secs: Option<i64>,
    pub quality: String,
    pub format_ext: String,
    pub save_dir: String,
    pub temp_dir: String,
    pub final_path: Option<String>,
    pub file_missing: bool,
    pub playlist_group_id: Option<String>,
    pub playlist_index: Option<i64>,
    pub queue_order: i64,
    pub progress: f64,
    pub downloaded_bytes: i64,
    pub total_bytes: Option<i64>,
    pub speed_bps: i64,
    pub eta_secs: Option<i64>,
    pub attempt_count: i64,
    pub max_retries: i64,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub error_details: Option<String>,
    pub is_retryable: bool,
    pub removed_batch_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    pub metadata_json: Option<String>,
    pub save_subtitles: bool,
    pub priority: i64,
    pub scheduled_start_at: Option<i64>,
    pub hidden_from_queue: bool,
}

#[derive(Debug, Clone)]
pub struct NewTaskParams {
    pub id: String,
    pub url: String,
    pub canonical_url: String,
    pub media_key: String,
    pub output_kind: OutputKind,
    pub engine: EngineKind,
    pub initial_state: TaskState,
    pub title: String,
    pub uploader: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_secs: Option<i64>,
    pub quality: String,
    pub format_ext: String,
    pub save_dir: String,
    pub temp_dir: String,
    pub playlist_group_id: Option<String>,
    pub playlist_index: Option<i64>,
    pub max_retries: i64,
    pub metadata_json: Option<String>,
    pub save_subtitles: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemovedBatchRecord {
    pub id: String,
    pub kind: String,
    pub description: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub undone_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemovedBatchSummary {
    pub id: String,
    pub kind: String,
    pub description: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub item_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentlyRemovedItem {
    pub task: TaskRecord,
    pub batch_kind: String,
    pub batch_description: String,
    pub removed_at: i64,
    pub expires_at: i64,
    pub playlist_title: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StartupRecoverySummary {
    pub interrupted_downloads: usize,
    pub reset_checks: usize,
}

const TASK_SELECT_COLS: &str = "
    id, url, canonical_url, media_key, output_kind, engine, state, prior_state,
    title, uploader, thumbnail_url, duration_secs, quality, format_ext,
    save_dir, temp_dir, final_path, file_missing,
    playlist_group_id, playlist_index, queue_order,
    progress, downloaded_bytes, total_bytes, speed_bps, eta_secs,
    attempt_count, max_retries, error_code, error_message, error_details, is_retryable,
    removed_batch_id, created_at, updated_at, started_at, completed_at,
    metadata_json, save_subtitles, priority, scheduled_start_at, hidden_from_queue
";

fn map_task_row(row: &Row<'_>) -> rusqlite::Result<TaskRecord> {
    let state_str: String = row.get(6)?;
    let state = TaskState::from_db_str(&state_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            6,
            rusqlite::types::Type::Text,
            Box::new(RepoError::CorruptState(state_str)),
        )
    })?;
    let prior_str: Option<String> = row.get(7)?;
    let prior_state = prior_str.and_then(|s| TaskState::from_db_str(&s));

    Ok(TaskRecord {
        id: row.get(0)?,
        url: row.get(1)?,
        canonical_url: row.get(2)?,
        media_key: row.get(3)?,
        output_kind: OutputKind::from_db_str(&row.get::<_, String>(4)?),
        engine: EngineKind::from_db_str(&row.get::<_, String>(5)?),
        state,
        prior_state,
        title: row.get(8)?,
        uploader: row.get(9)?,
        thumbnail_url: row.get(10)?,
        duration_secs: row.get(11)?,
        quality: row.get(12)?,
        format_ext: row.get(13)?,
        save_dir: row.get(14)?,
        temp_dir: row.get(15)?,
        final_path: row.get(16)?,
        file_missing: row.get::<_, i64>(17)? != 0,
        playlist_group_id: row.get(18)?,
        playlist_index: row.get(19)?,
        queue_order: row.get(20)?,
        progress: row.get(21)?,
        downloaded_bytes: row.get(22)?,
        total_bytes: row.get(23)?,
        speed_bps: row.get(24)?,
        eta_secs: row.get(25)?,
        attempt_count: row.get(26)?,
        max_retries: row.get(27)?,
        error_code: row.get(28)?,
        error_message: row.get(29)?,
        error_details: row.get(30)?,
        is_retryable: row.get::<_, i64>(31)? != 0,
        removed_batch_id: row.get(32)?,
        created_at: row.get(33)?,
        updated_at: row.get(34)?,
        started_at: row.get(35)?,
        completed_at: row.get(36)?,
        metadata_json: row.get(37)?,
        save_subtitles: row.get::<_, i64>(38).unwrap_or(0) != 0,
        priority: row.get::<_, i64>(39).unwrap_or(0),
        scheduled_start_at: row.get(40)?,
        hidden_from_queue: row.get::<_, i64>(41).unwrap_or(0) != 0,
    })
}

pub fn create_playlist_group(
    db: &Database,
    group_id: &str,
    source_url: &str,
    title: &str,
) -> Result<(), RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO playlist_groups (id, source_url, title, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![group_id, source_url, title, now],
        )?;
        Ok(())
    })?;
    Ok(())
}

pub fn insert_tasks(db: &Database, items: &[NewTaskParams]) -> Result<Vec<TaskRecord>, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let inserted = db.with_tx(|tx| {
        let mut max_order: i64 = tx.query_row(
            "SELECT COALESCE(MAX(queue_order), 0) FROM tasks",
            [],
            |r| r.get(0),
        )?;

        let mut records = Vec::with_capacity(items.len());
        for item in items {
            max_order += 1;
            tx.execute(
                "INSERT INTO tasks (
                    id, url, canonical_url, media_key, output_kind, engine, state,
                    title, uploader, thumbnail_url, duration_secs, quality, format_ext,
                    save_dir, temp_dir, playlist_group_id, playlist_index, queue_order,
                    max_retries, created_at, updated_at, metadata_json, save_subtitles
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
                params![
                    item.id,
                    item.url,
                    item.canonical_url,
                    item.media_key,
                    item.output_kind.as_str(),
                    item.engine.as_str(),
                    item.initial_state.as_db_str(),
                    item.title,
                    item.uploader,
                    item.thumbnail_url,
                    item.duration_secs,
                    item.quality,
                    item.format_ext,
                    item.save_dir,
                    item.temp_dir,
                    item.playlist_group_id,
                    item.playlist_index,
                    max_order,
                    item.max_retries,
                    now,
                    now,
                    item.metadata_json,
                    if item.save_subtitles { 1 } else { 0 },
                ],
            )?;

            let rec = tx.query_row(
                &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
                params![item.id],
                map_task_row,
            )?;
            records.push(rec);
        }
        Ok(records)
    })?;
    Ok(inserted)
}

pub fn get_task(db: &Database, task_id: &str) -> Result<TaskRecord, RepoError> {
    let maybe = db.with_conn(|conn| {
        conn.query_row(
            &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
            params![task_id],
            map_task_row,
        )
        .optional()
        .map_err(DbError::from)
    })?;
    maybe.ok_or_else(|| RepoError::TaskNotFound(task_id.to_string()))
}

pub fn list_tasks(db: &Database, include_removed: bool) -> Result<Vec<TaskRecord>, RepoError> {
    let sql = if include_removed {
        format!("SELECT {TASK_SELECT_COLS} FROM tasks ORDER BY queue_order ASC, created_at ASC")
    } else {
        format!(
            "SELECT {TASK_SELECT_COLS} FROM tasks WHERE state != 'removed' ORDER BY queue_order ASC, created_at ASC"
        )
    };
    let rows = db.with_conn(|conn| {
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt
            .query_map([], map_task_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(mapped)
    })?;
    Ok(rows)
}

/// Validates and persists an authoritative state transition inside a SQLite transaction.
pub fn transition_task_state(
    db: &Database,
    task_id: &str,
    next_state: TaskState,
    error_code: Option<&str>,
    error_message: Option<&str>,
    error_details: Option<&str>,
    is_retryable: bool,
) -> Result<TaskRecord, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let updated = db.with_tx(|tx| {
        let current_str: Option<String> = tx
            .query_row(
                "SELECT state FROM tasks WHERE id = ?1",
                params![task_id],
                |r| r.get(0),
            )
            .optional()?;

        let Some(current_str) = current_str else {
            return Err(DbError::Sqlite(rusqlite::Error::QueryReturnedNoRows));
        };
        let current = TaskState::from_db_str(&current_str).ok_or_else(|| {
            DbError::Sqlite(rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(RepoError::CorruptState(current_str.clone())),
            ))
        })?;

        if let Err(err) = current.transition_to(next_state) {
            return Err(DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(
                Box::new(err),
            )));
        }

        let clear_runtime = matches!(
            next_state,
            TaskState::WaitingToCheck
                | TaskState::Paused
                | TaskState::Completed
                | TaskState::Failed
                | TaskState::Cancelled
                | TaskState::Queued
                | TaskState::Ready
        );
        let set_started = matches!(next_state, TaskState::Downloading);
        let set_completed = matches!(next_state, TaskState::Completed);
        let inc_attempt = matches!(next_state, TaskState::Retrying);

        tx.execute(
            "UPDATE tasks SET
                state = ?2,
                speed_bps = CASE WHEN ?3 THEN 0 ELSE speed_bps END,
                eta_secs = CASE WHEN ?3 THEN NULL ELSE eta_secs END,
                progress = CASE WHEN ?4 THEN 100.0 ELSE progress END,
                error_code = ?5,
                error_message = ?6,
                error_details = ?7,
                is_retryable = ?8,
                attempt_count = attempt_count + CASE WHEN ?9 THEN 1 ELSE 0 END,
                started_at = CASE WHEN ?10 AND started_at IS NULL THEN ?11 ELSE started_at END,
                completed_at = CASE WHEN ?4 THEN ?11 ELSE completed_at END,
                updated_at = ?11
             WHERE id = ?1",
            params![
                task_id,
                next_state.as_db_str(),
                clear_runtime,
                set_completed,
                error_code,
                error_message,
                error_details,
                if is_retryable { 1 } else { 0 },
                inc_attempt,
                set_started,
                now,
            ],
        )?;

        let rec = tx.query_row(
            &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
            params![task_id],
            map_task_row,
        )?;
        Ok(rec)
    });

    match updated {
        Ok(rec) => Ok(rec),
        Err(DbError::Sqlite(rusqlite::Error::QueryReturnedNoRows)) => {
            Err(RepoError::TaskNotFound(task_id.to_string()))
        }
        Err(DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(err))) => {
            if let Some(st_err) = err.downcast_ref::<StateTransitionError>() {
                Err(RepoError::InvalidTransition(StateTransitionError {
                    from: st_err.from,
                    to: st_err.to,
                }))
            } else {
                Err(RepoError::Db(DbError::Sqlite(
                    rusqlite::Error::ToSqlConversionFailure(err),
                )))
            }
        }
        Err(other) => Err(RepoError::Db(other)),
    }
}

pub fn update_task_progress(
    db: &Database,
    task_id: &str,
    progress: f64,
    downloaded_bytes: i64,
    total_bytes: Option<i64>,
    speed_bps: i64,
    eta_secs: Option<i64>,
) -> Result<(), RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE tasks SET
                progress = ?2,
                downloaded_bytes = ?3,
                total_bytes = COALESCE(?4, total_bytes),
                speed_bps = ?5,
                eta_secs = ?6,
                updated_at = ?7
             WHERE id = ?1",
            params![
                task_id,
                progress.clamp(0.0, 100.0),
                downloaded_bytes,
                total_bytes,
                speed_bps,
                eta_secs,
                now
            ],
        )?;
        Ok(())
    })?;
    Ok(())
}

pub fn set_task_final_output(
    db: &Database,
    task_id: &str,
    final_path: &str,
    total_bytes: i64,
) -> Result<(), RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE tasks SET final_path = ?2, total_bytes = ?3, downloaded_bytes = ?3, file_missing = 0, updated_at = ?4 WHERE id = ?1",
            params![task_id, final_path, total_bytes, now],
        )?;
        Ok(())
    })?;
    Ok(())
}

/// On startup, recovers any active tasks interrupted by a crash/force-kill.
/// - `Downloading`, `Processing`, `Retrying` -> `Paused` (partial files preserved)
/// - `Checking` -> `WaitingToCheck` (can re-check cleanly)
pub fn recover_interrupted_on_startup(db: &Database) -> Result<StartupRecoverySummary, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let summary = db.with_tx(|tx| {
        let interrupted_downloads = tx.execute(
            "UPDATE tasks SET
                state = 'paused',
                speed_bps = 0,
                eta_secs = NULL,
                error_code = 'interrupted',
                error_message = 'Download was interrupted when Grabber closed.',
                updated_at = ?1
             WHERE state IN ('downloading', 'processing', 'retrying')",
            params![now],
        )?;

        let reset_checks = tx.execute(
            "UPDATE tasks SET
                state = 'waiting_to_check',
                updated_at = ?1
             WHERE state = 'checking'",
            params![now],
        )?;

        Ok(StartupRecoverySummary {
            interrupted_downloads,
            reset_checks,
        })
    })?;
    Ok(summary)
}

/// Moves tasks into a reversible `Removed` batch (30-day retention) inside a single transaction.
/// Completed tasks are NEVER touched or removed by queue tools.
pub fn remove_tasks_in_batch(
    db: &Database,
    batch_id: &str,
    kind: &str,
    description: &str,
    task_ids: &[String],
    retention_days: i64,
) -> Result<Vec<TaskRecord>, RepoError> {
    remove_tasks_in_batch_checked(
        db,
        batch_id,
        kind,
        description,
        task_ids,
        retention_days,
        None,
    )
}

/// Transactional batch removal with optional optimistic preview state validation.
/// If `expected_states` is supplied and any selected item's current SQLite state changed since
/// preview generation (e.g. completed or started downloading), the entire transaction aborts cleanly.
pub fn remove_tasks_in_batch_checked(
    db: &Database,
    batch_id: &str,
    kind: &str,
    description: &str,
    task_ids: &[String],
    retention_days: i64,
    expected_states: Option<&HashMap<String, TaskState>>,
) -> Result<Vec<TaskRecord>, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let expires_at = now + retention_days * 86_400_000;

    let res = db.with_tx(|tx| {
        tx.execute(
            "INSERT INTO removed_batches (id, kind, description, created_at, expires_at, undone_at)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
            params![batch_id, kind, description, now, expires_at],
        )?;

        let mut changed = Vec::new();
        for task_id in task_ids {
            let maybe_row: Option<TaskRecord> = tx
                .query_row(
                    &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
                    params![task_id],
                    map_task_row,
                )
                .optional()?;
            let Some(task) = maybe_row else {
                if expected_states.is_some_and(|m| m.contains_key(task_id)) {
                    return Err(DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(
                        Box::new(RepoError::StaleBatchState(format!(
                            "task '{}' is no longer present",
                            task_id
                        ))),
                    )));
                }
                continue;
            };
            if let Some(expected_map) = expected_states {
                if let Some(&expected) = expected_map.get(task_id) {
                    if task.state != expected || task.state == TaskState::Completed {
                        return Err(DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(
                            Box::new(RepoError::StaleBatchState(format!(
                                "'{}' changed from {:?} to {:?}",
                                task.title, expected, task.state
                            ))),
                        )));
                    }
                }
            }
            // Completed tasks and their downloaded files are never deleted or hidden by queue cleanup.
            if task.state == TaskState::Completed || task.state == TaskState::Removed {
                continue;
            }
            let restored_state = match task.state {
                TaskState::Downloading | TaskState::Processing | TaskState::Retrying => {
                    TaskState::Paused
                }
                other => other,
            };

            tx.execute(
                "UPDATE tasks SET
                    prior_state = ?2,
                    state = 'removed',
                    removed_batch_id = ?3,
                    speed_bps = 0,
                    eta_secs = NULL,
                    updated_at = ?4
                 WHERE id = ?1",
                params![task_id, restored_state.as_db_str(), batch_id, now],
            )?;

            let updated = tx.query_row(
                &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
                params![task_id],
                map_task_row,
            )?;
            changed.push(updated);
        }
        Ok(changed)
    });

    match res {
        Ok(changed) => Ok(changed),
        Err(DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(err))) => {
            if let Some(RepoError::StaleBatchState(msg)) = err.downcast_ref::<RepoError>() {
                Err(RepoError::StaleBatchState(msg.clone()))
            } else {
                Err(RepoError::Db(DbError::Sqlite(
                    rusqlite::Error::ToSqlConversionFailure(err),
                )))
            }
        }
        Err(other) => Err(RepoError::Db(other)),
    }
}

/// Restores all tasks belonging to a `removed_batch_id`, preserving `queue_order` and restoring
/// previously downloading tasks safely as `Paused`.
pub fn undo_removed_batch(db: &Database, batch_id: &str) -> Result<Vec<TaskRecord>, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let restored = db.with_tx(|tx| {
        let valid_batch: Option<String> = tx
            .query_row(
                "SELECT id FROM removed_batches WHERE id = ?1 AND undone_at IS NULL",
                params![batch_id],
                |r| r.get(0),
            )
            .optional()?;
        if valid_batch.is_none() {
            return Err(DbError::Sqlite(rusqlite::Error::QueryReturnedNoRows));
        }

        let mut stmt = tx.prepare(&format!(
            "SELECT {TASK_SELECT_COLS} FROM tasks WHERE removed_batch_id = ?1 AND state = 'removed' ORDER BY queue_order ASC"
        ))?;
        let tasks = stmt
            .query_map(params![batch_id], map_task_row)?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut out = Vec::with_capacity(tasks.len());
        for t in tasks {
            let target_state = match t.prior_state {
                Some(TaskState::Downloading | TaskState::Processing | TaskState::Retrying) => {
                    TaskState::Paused
                }
                Some(other) if TaskState::Removed.can_transition_to(other) => other,
                _ => TaskState::Queued,
            };

            tx.execute(
                "UPDATE tasks SET
                    state = ?2,
                    prior_state = NULL,
                    removed_batch_id = NULL,
                    updated_at = ?3
                 WHERE id = ?1",
                params![t.id, target_state.as_db_str(), now],
            )?;

            let updated = tx.query_row(
                &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
                params![t.id],
                map_task_row,
            )?;
            out.push(updated);
        }

        tx.execute(
            "UPDATE removed_batches SET undone_at = ?2 WHERE id = ?1",
            params![batch_id, now],
        )?;

        Ok(out)
    });

    match restored {
        Ok(list) => Ok(list),
        Err(DbError::Sqlite(rusqlite::Error::QueryReturnedNoRows)) => {
            Err(RepoError::BatchNotFound(batch_id.to_string()))
        }
        Err(other) => Err(RepoError::Db(other)),
    }
}

/// Purges expired (> 30 days) `removed_batches` and returns ONLY the temporary directory paths
/// of those expired incomplete tasks so partial files can be cleaned safely.
/// Completed tasks and final downloaded media files are NEVER touched.
pub fn purge_expired_removed_batches(db: &Database, now_ms: i64) -> Result<Vec<String>, RepoError> {
    let expired_temp_dirs = db.with_tx(|tx| {
        let mut stmt = tx.prepare(
            "SELECT t.id, t.temp_dir FROM tasks t
             INNER JOIN removed_batches b ON t.removed_batch_id = b.id
             WHERE t.state = 'removed' AND b.undone_at IS NULL AND b.expires_at <= ?1",
        )?;
        let rows = stmt
            .query_map(params![now_ms], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut dirs = Vec::with_capacity(rows.len());
        for (id, temp_dir) in rows {
            tx.execute(
                "DELETE FROM tasks WHERE id = ?1 AND state = 'removed'",
                params![id],
            )?;
            if !temp_dir.is_empty() {
                dirs.push(temp_dir);
            }
        }

        tx.execute(
            "DELETE FROM removed_batches WHERE expires_at <= ?1 OR undone_at IS NOT NULL AND undone_at <= ?1 - 86400000",
            params![now_ms],
        )?;

        Ok(dirs)
    })?;
    Ok(expired_temp_dirs)
}

pub fn get_setting(db: &Database, key: &str) -> Result<Option<String>, RepoError> {
    let val = db.with_conn(|conn| {
        conn.query_row(
            "SELECT value_json FROM settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .map_err(DbError::from)
    })?;
    Ok(val)
}

pub fn set_setting(db: &Database, key: &str, value_json: &str) -> Result<(), RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![key, value_json, now],
        )?;
        Ok(())
    })?;
    Ok(())
}

pub fn load_simple_settings(
    db: &Database,
    fallback_save_dir: &str,
) -> Result<SimpleSettings, RepoError> {
    let mut cfg = match get_setting(db, "simple_settings")? {
        Some(json) => serde_json::from_str::<SimpleSettings>(&json).unwrap_or_default(),
        None => SimpleSettings::default(),
    };
    if cfg.default_save_dir.trim().is_empty() {
        cfg.default_save_dir = fallback_save_dir.to_string();
    }
    Ok(cfg)
}

pub fn save_simple_settings(db: &Database, settings: &SimpleSettings) -> Result<(), RepoError> {
    let json = serde_json::to_string(settings)
        .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))?;
    set_setting(db, "simple_settings", &json)
}

pub fn load_advanced_settings(db: &Database) -> Result<AdvancedSettings, RepoError> {
    let cfg = match get_setting(db, "advanced_settings")? {
        Some(json) => serde_json::from_str::<AdvancedSettings>(&json).unwrap_or_default(),
        None => AdvancedSettings::default(),
    };
    Ok(cfg)
}

pub fn save_advanced_settings(db: &Database, settings: &AdvancedSettings) -> Result<(), RepoError> {
    let json = serde_json::to_string(settings)
        .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))?;
    set_setting(db, "advanced_settings", &json)
}

#[allow(clippy::too_many_arguments)]
pub fn update_task_metadata(
    db: &Database,
    task_id: &str,
    title: Option<&str>,
    uploader: Option<&str>,
    thumbnail_url: Option<&str>,
    duration_secs: Option<i64>,
    metadata_json: Option<&str>,
) -> Result<(), RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE tasks SET
                title = COALESCE(?2, title),
                uploader = COALESCE(?3, uploader),
                thumbnail_url = COALESCE(?4, thumbnail_url),
                duration_secs = COALESCE(?5, duration_secs),
                metadata_json = COALESCE(?6, metadata_json),
                updated_at = ?7
             WHERE id = ?1",
            params![
                task_id,
                title,
                uploader,
                thumbnail_url,
                duration_secs,
                metadata_json,
                now
            ],
        )?;
        Ok(())
    })?;
    Ok(())
}

pub struct ConfigureReadyParams<'a> {
    pub task_id: &'a str,
    pub override_url: Option<(&'a str, &'a str, &'a str)>,
    pub output_kind: OutputKind,
    pub quality: &'a str,
    pub format_ext: &'a str,
    pub save_dir: &'a str,
    pub save_subtitles: bool,
}

pub fn configure_ready_task_and_queue(
    db: &Database,
    req: ConfigureReadyParams<'_>,
) -> Result<TaskRecord, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let updated = db.with_tx(|tx| {
        if let Some((url, canonical_url, media_key)) = req.override_url {
            tx.execute(
                "UPDATE tasks SET url = ?2, canonical_url = ?3, media_key = ?4 WHERE id = ?1 AND state = 'ready'",
                params![req.task_id, url, canonical_url, media_key],
            )?;
        }
        let changed = tx.execute(
            "UPDATE tasks SET
                output_kind = ?2,
                quality = ?3,
                format_ext = ?4,
                save_dir = ?5,
                save_subtitles = ?6,
                state = 'queued',
                updated_at = ?7
             WHERE id = ?1 AND state = 'ready'",
            params![
                req.task_id,
                req.output_kind.as_str(),
                req.quality,
                req.format_ext,
                req.save_dir,
                if req.save_subtitles { 1 } else { 0 },
                now
            ],
        )?;
        if changed == 0 {
            return Err(DbError::Sqlite(rusqlite::Error::QueryReturnedNoRows));
        }
        let rec = tx.query_row(
            &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
            params![req.task_id],
            map_task_row,
        )?;
        Ok(rec)
    })?;
    Ok(updated)
}

pub fn list_playlist_groups(db: &Database) -> Result<Vec<PlaylistGroupRecord>, RepoError> {
    let rows = db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, source_url, title, created_at FROM playlist_groups ORDER BY created_at DESC",
        )?;
        let mapped = stmt
            .query_map([], |r| {
                Ok(PlaylistGroupRecord {
                    id: r.get(0)?,
                    source_url: r.get(1)?,
                    title: r.get(2)?,
                    created_at: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(mapped)
    })?;
    Ok(rows)
}

pub fn get_playlist_group_title(
    db: &Database,
    group_id: &str,
) -> Result<Option<String>, RepoError> {
    let title = db.with_conn(|conn| {
        Ok(conn
            .query_row(
                "SELECT title FROM playlist_groups WHERE id = ?1",
                params![group_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?)
    })?;
    Ok(title.filter(|t| !t.trim().is_empty()))
}

/// Expands an in-progress `checking` playlist container task atomically into independent
/// preparation entry tasks (`WaitingToCheck` for available videos, `Failed` for unavailable videos),
/// preserving original `queue_order` right at the playlist's submission position.
pub fn expand_checking_playlist_to_entries(
    db: &Database,
    checking_task_id: &str,
    group_id: &str,
    source_url: &str,
    playlist_title: &str,
    entries: &[NewTaskParams],
) -> Result<Vec<TaskRecord>, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let inserted = db.with_tx(|tx| {
        let orig_order: i64 = tx.query_row(
            "SELECT queue_order FROM tasks WHERE id = ?1 AND state = 'checking'",
            params![checking_task_id],
            |r| r.get(0),
        )?;

        tx.execute(
            "INSERT INTO playlist_groups (id, source_url, title, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![group_id, source_url, playlist_title, now],
        )?;

        tx.execute(
            "DELETE FROM tasks WHERE id = ?1 AND state = 'checking'",
            params![checking_task_id],
        )?;

        if entries.len() > 1 {
            let delta = (entries.len() as i64) - 1;
            tx.execute(
                "UPDATE tasks SET queue_order = queue_order + ?1 WHERE queue_order > ?2",
                params![delta, orig_order],
            )?;
        }

        let mut records = Vec::with_capacity(entries.len());
        for (idx, item) in entries.iter().enumerate() {
            let order = orig_order + (idx as i64);
            let is_failed = item.initial_state == TaskState::Failed;
            let err_code: Option<&str> = if is_failed { Some("unavailable") } else { None };
            let err_msg: Option<&str> = if is_failed {
                Some("This video is private or unavailable in the playlist.")
            } else {
                None
            };
            tx.execute(
                "INSERT INTO tasks (
                    id, url, canonical_url, media_key, output_kind, engine, state,
                    title, uploader, thumbnail_url, duration_secs, quality, format_ext,
                    save_dir, temp_dir, playlist_group_id, playlist_index, queue_order,
                    max_retries, error_code, error_message, is_retryable,
                    created_at, updated_at, metadata_json, save_subtitles
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, 0, ?22, ?23, ?24, ?25)",
                params![
                    item.id,
                    item.url,
                    item.canonical_url,
                    item.media_key,
                    item.output_kind.as_str(),
                    item.engine.as_str(),
                    item.initial_state.as_db_str(),
                    item.title,
                    item.uploader,
                    item.thumbnail_url,
                    item.duration_secs,
                    item.quality,
                    item.format_ext,
                    item.save_dir,
                    item.temp_dir,
                    item.playlist_group_id,
                    item.playlist_index,
                    order,
                    item.max_retries,
                    err_code,
                    err_msg,
                    now,
                    now,
                    item.metadata_json,
                    if item.save_subtitles { 1 } else { 0 },
                ],
            )?;
            let rec = tx.query_row(
                &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
                params![item.id],
                map_task_row,
            )?;
            records.push(rec);
        }
        Ok(records)
    })?;
    Ok(inserted)
}

pub fn replace_ready_playlist_with_entries(
    db: &Database,
    ready_task_id: &str,
    group_id: &str,
    source_url: &str,
    playlist_title: &str,
    entries: &[NewTaskParams],
) -> Result<Vec<TaskRecord>, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let inserted = db.with_tx(|tx| {
        tx.execute(
            "INSERT INTO playlist_groups (id, source_url, title, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![group_id, source_url, playlist_title, now],
        )?;

        tx.execute(
            "DELETE FROM tasks WHERE id = ?1 AND state = 'ready'",
            params![ready_task_id],
        )?;

        let mut max_order: i64 = tx.query_row(
            "SELECT COALESCE(MAX(queue_order), 0) FROM tasks",
            [],
            |r| r.get(0),
        )?;

        let mut records = Vec::with_capacity(entries.len());
        for item in entries {
            max_order += 1;
            tx.execute(
                "INSERT INTO tasks (
                    id, url, canonical_url, media_key, output_kind, engine, state,
                    title, uploader, thumbnail_url, duration_secs, quality, format_ext,
                    save_dir, temp_dir, playlist_group_id, playlist_index, queue_order,
                    max_retries, created_at, updated_at, metadata_json, save_subtitles
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
                params![
                    item.id,
                    item.url,
                    item.canonical_url,
                    item.media_key,
                    item.output_kind.as_str(),
                    item.engine.as_str(),
                    item.initial_state.as_db_str(),
                    item.title,
                    item.uploader,
                    item.thumbnail_url,
                    item.duration_secs,
                    item.quality,
                    item.format_ext,
                    item.save_dir,
                    item.temp_dir,
                    item.playlist_group_id,
                    item.playlist_index,
                    max_order,
                    item.max_retries,
                    now,
                    now,
                    item.metadata_json,
                    if item.save_subtitles { 1 } else { 0 },
                ],
            )?;
            let rec = tx.query_row(
                &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
                params![item.id],
                map_task_row,
            )?;
            records.push(rec);
        }
        Ok(records)
    })?;
    Ok(inserted)
}

pub fn update_task_final_path(
    db: &Database,
    task_id: &str,
    new_path: &str,
    file_missing: bool,
) -> Result<TaskRecord, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let updated = db.with_tx(|tx| {
        let changed = tx.execute(
            "UPDATE tasks SET final_path = ?2, file_missing = ?3, updated_at = ?4 WHERE id = ?1",
            params![task_id, new_path, if file_missing { 1 } else { 0 }, now],
        )?;
        if changed == 0 {
            return Err(DbError::Sqlite(rusqlite::Error::QueryReturnedNoRows));
        }
        let rec = tx.query_row(
            &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
            params![task_id],
            map_task_row,
        )?;
        Ok(rec)
    })?;
    Ok(updated)
}

pub fn refresh_history_file_missing(db: &Database) -> Result<Vec<TaskRecord>, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    db.with_tx(|tx| {
        let mut stmt = tx.prepare(
            "SELECT id, final_path, file_missing FROM tasks WHERE state = 'completed'",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)? != 0,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        for (id, final_path, was_missing) in rows {
            let is_missing = match final_path.as_deref() {
                Some(p) if !p.trim().is_empty() => !std::path::Path::new(p).is_file(),
                _ => true,
            };
            if is_missing != was_missing {
                tx.execute(
                    "UPDATE tasks SET file_missing = ?2, updated_at = ?3 WHERE id = ?1",
                    params![id, if is_missing { 1 } else { 0 }, now],
                )?;
            }
        }

        let mut list_stmt = tx.prepare(&format!(
            "SELECT {TASK_SELECT_COLS} FROM tasks WHERE state != 'removed' ORDER BY queue_order ASC, created_at ASC"
        ))?;
        let all = list_stmt
            .query_map([], map_task_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(all)
    })
    .map_err(RepoError::from)
}

/// Parses resolution preference strings (`best`, `4k`, `2160p`, `2k`, `1440p`, `1080p`, ...).
pub fn parse_quality_height_opt(quality: &str) -> Option<u32> {
    let s = quality.trim().to_ascii_lowercase();
    if s.is_empty() || s == "best" || s == "best available" || s == "max" || s == "source" {
        return None;
    }
    if s == "8k" || s == "4320p" || s == "4320" {
        return Some(4320);
    }
    if s == "4k" || s == "2160p" || s == "2160" || s == "uhd" {
        return Some(2160);
    }
    if s == "2k" || s == "1440p" || s == "1440" || s == "qhd" {
        return Some(1440);
    }
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok().filter(|&n| n >= 144)
}

/// Resolves a user's preferred maximum video quality against a video's `available_heights`:
/// - Uses `preferred` as maximum cap (never chooses above `preferred`).
/// - Picks exact match when present; otherwise chooses highest available resolution `<= preferred`
///   when `allow_fallback` is true.
///
/// Returns `(resolved_quality_string, did_fallback)`.
pub fn resolve_preferred_video_quality(
    preferred: &str,
    available_heights: &[u32],
    allow_fallback: bool,
) -> Result<(String, bool), String> {
    if available_heights.is_empty() {
        return Ok((preferred.trim().to_string(), false));
    }
    let mut sorted = available_heights.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    sorted.reverse();

    let Some(pref_h) = parse_quality_height_opt(preferred) else {
        let max_h = sorted[0];
        return Ok((format!("{max_h}p"), false));
    };

    if sorted.contains(&pref_h) {
        return Ok((format!("{pref_h}p"), false));
    }

    if !allow_fallback {
        let highest = sorted[0];
        return Err(format!(
            "{pref_h}p is not available for this video (highest available: {highest}p)."
        ));
    }

    if let Some(&fallback_h) = sorted.iter().find(|&&h| h <= pref_h) {
        return Ok((format!("{fallback_h}p"), true));
    }

    let lowest = *sorted.last().unwrap_or(&sorted[0]);
    Err(format!(
        "No resolution at or below {pref_h}p is available (lowest available: {lowest}p)."
    ))
}

/// Clears history entries ONLY from the SQLite history view.
/// Downloaded media files on disk are NEVER deleted.
pub fn clear_history_entries(db: &Database) -> Result<usize, RepoError> {
    let deleted = db.with_tx(|tx| {
        let n = tx.execute(
            "DELETE FROM tasks WHERE state IN ('completed', 'failed', 'cancelled')",
            [],
        )?;
        Ok(n)
    })?;
    Ok(deleted)
}

/// Returns the most recent non-expired, non-undone removal batch that still has removed items.
pub fn get_latest_undoable_batch(db: &Database) -> Result<Option<RemovedBatchSummary>, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let res = db.with_conn(|conn| {
        conn.query_row(
            "SELECT b.id, b.kind, b.description, b.created_at, b.expires_at, COUNT(t.id) AS cnt
             FROM removed_batches b
             INNER JOIN tasks t ON t.removed_batch_id = b.id AND t.state = 'removed'
             WHERE b.undone_at IS NULL AND b.expires_at > ?1
             GROUP BY b.id
             HAVING cnt > 0
             ORDER BY b.created_at DESC
             LIMIT 1",
            params![now],
            |r| {
                Ok(RemovedBatchSummary {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    description: r.get(2)?,
                    created_at: r.get(3)?,
                    expires_at: r.get(4)?,
                    item_count: r.get::<_, i64>(5)?.max(0) as usize,
                })
            },
        )
        .optional()
        .map_err(DbError::from)
    })?;
    Ok(res)
}

/// Lists all recoverable `removed` tasks within their 30-day retention window, newest batch first.
pub fn list_recently_removed(db: &Database) -> Result<Vec<RecentlyRemovedItem>, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let cols_t = "
        t.id, t.url, t.canonical_url, t.media_key, t.output_kind, t.engine, t.state, t.prior_state,
        t.title, t.uploader, t.thumbnail_url, t.duration_secs, t.quality, t.format_ext,
        t.save_dir, t.temp_dir, t.final_path, t.file_missing,
        t.playlist_group_id, t.playlist_index, t.queue_order,
        t.progress, t.downloaded_bytes, t.total_bytes, t.speed_bps, t.eta_secs,
        t.attempt_count, t.max_retries, t.error_code, t.error_message, t.error_details, t.is_retryable,
        t.removed_batch_id, t.created_at, t.updated_at, t.started_at, t.completed_at,
        t.metadata_json, t.save_subtitles, t.priority, t.scheduled_start_at, t.hidden_from_queue
    ";
    let items = db.with_conn(|conn| {
        let mut stmt = conn.prepare(&format!(
            "SELECT {cols_t}, b.kind, b.description, b.created_at, b.expires_at, pg.title
             FROM tasks t
             INNER JOIN removed_batches b ON t.removed_batch_id = b.id
             LEFT JOIN playlist_groups pg ON t.playlist_group_id = pg.id
             WHERE t.state = 'removed' AND b.undone_at IS NULL AND b.expires_at > ?1
             ORDER BY b.created_at DESC, t.queue_order ASC"
        ))?;
        let mapped = stmt
            .query_map(params![now], |r| {
                let task = map_task_row(r)?;
                Ok(RecentlyRemovedItem {
                    task,
                    batch_kind: r.get(42)?,
                    batch_description: r.get(43)?,
                    removed_at: r.get(44)?,
                    expires_at: r.get(45)?,
                    playlist_title: r.get(46)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(mapped)
    })?;
    Ok(items)
}

/// Restores one, selected, or all recoverable removed tasks back to their prior queue state/order.
/// Previously active downloads are restored safely as `Paused`. Idempotent on non-removed tasks.
pub fn restore_removed_tasks(
    db: &Database,
    task_ids: &[String],
) -> Result<Vec<TaskRecord>, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let restored = db.with_tx(|tx| {
        let mut out = Vec::new();
        let mut touched_batches = std::collections::HashSet::new();

        for id in task_ids {
            let maybe_task: Option<TaskRecord> = tx
                .query_row(
                    &format!(
                        "SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1 AND state = 'removed'"
                    ),
                    params![id],
                    map_task_row,
                )
                .optional()?;
            let Some(t) = maybe_task else {
                continue;
            };

            if let Some(ref bid) = t.removed_batch_id {
                touched_batches.insert(bid.clone());
            }

            let target_state = match t.prior_state {
                Some(TaskState::Downloading | TaskState::Processing | TaskState::Retrying) => {
                    TaskState::Paused
                }
                Some(other) if TaskState::Removed.can_transition_to(other) => other,
                _ => TaskState::Queued,
            };

            tx.execute(
                "UPDATE tasks SET
                    state = ?2,
                    prior_state = NULL,
                    removed_batch_id = NULL,
                    hidden_from_queue = 0,
                    updated_at = ?3
                 WHERE id = ?1",
                params![t.id, target_state.as_db_str(), now],
            )?;

            let updated = tx.query_row(
                &format!("SELECT {TASK_SELECT_COLS} FROM tasks WHERE id = ?1"),
                params![t.id],
                map_task_row,
            )?;
            out.push(updated);
        }

        // If a batch now has zero remaining removed tasks, mark its undone_at timestamp cleanly.
        for bid in touched_batches {
            let rem: i64 = tx.query_row(
                "SELECT COUNT(*) FROM tasks WHERE removed_batch_id = ?1 AND state = 'removed'",
                params![bid],
                |r| r.get(0),
            )?;
            if rem == 0 {
                tx.execute(
                    "UPDATE removed_batches SET undone_at = ?2 WHERE id = ?1 AND undone_at IS NULL",
                    params![bid, now],
                )?;
            }
        }

        Ok(out)
    })?;
    Ok(restored)
}

/// Permanently discards ONLY eligible incomplete tasks currently in `state = 'removed'`,
/// returning their `temp_dir` paths for safe cleanup inside `<temp_root>`.
/// Completed tasks and final downloaded files are NEVER touched.
pub fn discard_removed_tasks_permanently(
    db: &Database,
    task_ids: &[String],
) -> Result<(usize, Vec<String>), RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let result = db.with_tx(|tx| {
        let mut dirs = Vec::new();
        let mut deleted = 0usize;
        let mut touched_batches = std::collections::HashSet::new();

        for id in task_ids {
            let row: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT temp_dir, removed_batch_id FROM tasks WHERE id = ?1 AND state = 'removed'",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((temp_dir, batch_id)) = row else {
                continue;
            };
            if let Some(bid) = batch_id {
                touched_batches.insert(bid);
            }
            let n = tx.execute(
                "DELETE FROM tasks WHERE id = ?1 AND state = 'removed'",
                params![id],
            )?;
            if n > 0 {
                deleted += n;
                if !temp_dir.trim().is_empty() {
                    dirs.push(temp_dir);
                }
            }
        }

        for bid in touched_batches {
            let rem: i64 = tx.query_row(
                "SELECT COUNT(*) FROM tasks WHERE removed_batch_id = ?1 AND state = 'removed'",
                params![bid],
                |r| r.get(0),
            )?;
            if rem == 0 {
                tx.execute(
                    "UPDATE removed_batches SET undone_at = ?2 WHERE id = ?1 AND undone_at IS NULL",
                    params![bid, now],
                )?;
            }
        }

        Ok((deleted, dirs))
    })?;
    Ok(result)
}

/// Transactionally assigns `queue_order` according to `ordered_ids` without touching `playlist_index`.
pub fn reorder_queue_tasks(db: &Database, ordered_ids: &[String]) -> Result<(), RepoError> {
    if ordered_ids.is_empty() {
        return Ok(());
    }
    let now = chrono::Utc::now().timestamp_millis();
    db.with_tx(|tx| {
        let mut slots = Vec::with_capacity(ordered_ids.len());
        for id in ordered_ids {
            if let Some(ord) = tx
                .query_row(
                    "SELECT queue_order FROM tasks WHERE id = ?1",
                    params![id],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
            {
                slots.push(ord);
            }
        }
        slots.sort_unstable();
        for (idx, id) in ordered_ids.iter().enumerate() {
            if let Some(&target_ord) = slots.get(idx) {
                tx.execute(
                    "UPDATE tasks SET queue_order = ?2, updated_at = ?3 WHERE id = ?1",
                    params![id, target_ord, now],
                )?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

/// Moves the selected task IDs to the very top or very bottom of the queue without changing `playlist_index`.
pub fn move_tasks_to_edge(
    db: &Database,
    task_ids: &[String],
    to_top: bool,
) -> Result<(), RepoError> {
    if task_ids.is_empty() {
        return Ok(());
    }
    let selected_set: std::collections::HashSet<&str> =
        task_ids.iter().map(|s| s.as_str()).collect();
    let now = chrono::Utc::now().timestamp_millis();
    db.with_tx(|tx| {
        let mut stmt = tx.prepare(
            "SELECT id FROM tasks WHERE state != 'removed' ORDER BY queue_order ASC, created_at ASC",
        )?;
        let all_ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let selected: Vec<String> = all_ids
            .iter()
            .filter(|id| selected_set.contains(id.as_str()))
            .cloned()
            .collect();
        let others: Vec<String> = all_ids
            .into_iter()
            .filter(|id| !selected_set.contains(id.as_str()))
            .collect();

        let reordered: Vec<String> = if to_top {
            selected.into_iter().chain(others).collect()
        } else {
            others.into_iter().chain(selected).collect()
        };

        for (idx, id) in reordered.iter().enumerate() {
            tx.execute(
                "UPDATE tasks SET queue_order = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, (idx as i64) + 1, now],
            )?;
        }
        Ok(())
    })?;
    Ok(())
}

pub fn set_tasks_priority(
    db: &Database,
    task_ids: &[String],
    priority: i64,
) -> Result<usize, RepoError> {
    let clamped = priority.clamp(-1, 1);
    let now = chrono::Utc::now().timestamp_millis();
    let count = db.with_tx(|tx| {
        let mut changed = 0usize;
        for id in task_ids {
            changed += tx.execute(
                "UPDATE tasks SET priority = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, clamped, now],
            )?;
        }
        Ok(changed)
    })?;
    Ok(count)
}

pub fn set_tasks_schedule(
    db: &Database,
    task_ids: &[String],
    scheduled_start_at: Option<i64>,
) -> Result<usize, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let count = db.with_tx(|tx| {
        let mut changed = 0usize;
        for id in task_ids {
            changed += tx.execute(
                "UPDATE tasks SET scheduled_start_at = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, scheduled_start_at, now],
            )?;
        }
        Ok(changed)
    })?;
    Ok(count)
}

/// Hides completed queue entries from the Downloads queue view while preserving History and downloaded files.
pub fn hide_completed_from_queue(
    db: &Database,
    task_ids: Option<&[String]>,
) -> Result<usize, RepoError> {
    let now = chrono::Utc::now().timestamp_millis();
    let count = db.with_tx(|tx| match task_ids {
        Some(ids) => {
            let mut changed = 0usize;
            for id in ids {
                changed += tx.execute(
                    "UPDATE tasks SET hidden_from_queue = 1, updated_at = ?2 WHERE id = ?1 AND state = 'completed'",
                    params![id, now],
                )?;
            }
            Ok(changed)
        }
        None => {
            let n = tx.execute(
                "UPDATE tasks SET hidden_from_queue = 1, updated_at = ?1 WHERE state = 'completed'",
                params![now],
            )?;
            Ok(n)
        }
    })?;
    Ok(count)
}
