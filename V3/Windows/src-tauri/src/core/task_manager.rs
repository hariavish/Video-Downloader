use crate::core::diagnostics::DiagnosticLogger;
use crate::core::process_win::ManagedProcess;
use crate::core::queue_tools::{
    find_existing_url_matches, preview_keep_first_only, preview_remove_duplicates, CleanupPreview,
    DuplicateMatchMode, ExistingUrlMatch,
};
use crate::core::scheduler::{
    is_within_schedule_window, select_fair_downloads_with_retries, select_pending_checks,
    SchedulerLimits,
};
use crate::core::security::{redact_secrets, sanitize_filename_stem, validate_download_url};
use crate::core::state_machine::TaskState;
use crate::core::watchdog::{OperationWatchdog, WatchdogConfig, WatchdogTick};
use crate::db::repository::{
    self, AdvancedSettings, EngineKind, LinkMetadata, NewTaskParams, OutputKind,
    RecentlyRemovedItem, RemovedBatchSummary, RepoError, StartupRecoverySummary, TaskRecord,
};
use crate::db::{Database, DbRecoveryStatus};
use chrono::{Datelike, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum ManagerError {
    #[error(transparent)]
    Repo(#[from] RepoError),
    #[error(transparent)]
    Security(#[from] crate::core::security::SecurityError),
    #[error("Filesystem error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Operation rejected: {0}")]
    Rejected(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum CoreEvent {
    TaskStateChanged {
        task: Box<TaskRecord>,
    },
    TaskProgress {
        task_id: String,
        progress: f64,
        downloaded_bytes: i64,
        total_bytes: Option<i64>,
        speed_bps: i64,
        eta_secs: Option<i64>,
    },
    TaskSlowWarning {
        task_id: String,
        elapsed_secs: u64,
        message: String,
    },
    QueueBatchChanged {
        reason: String,
    },
    PlaylistExpanded {
        source_task_id: String,
        group_id: String,
        playlist_title: String,
        entries: Vec<TaskRecord>,
    },
    DbRecoveryNotice {
        status: DbRecoveryStatus,
        startup_summary: StartupRecoverySummary,
    },
    QueueFinished {
        completed_count: usize,
        failed_count: usize,
        shutdown_when_done: bool,
    },
}

pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: CoreEvent);
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone)]
pub enum ExecutionOutcome {
    CheckedReady {
        title: Option<String>,
        uploader: Option<String>,
        thumbnail_url: Option<String>,
        duration_secs: Option<i64>,
        metadata_json: Option<String>,
    },
    DownloadVerified {
        final_path: String,
        total_bytes: i64,
    },
    Failed {
        code: String,
        message: String,
        details: String,
        retryable: bool,
    },
    Cancelled,
    Paused,
}

pub trait TaskExecutor: Send + Sync + 'static {
    fn check_link<'a>(
        &'a self,
        ctx: ExecutionContext,
        task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome>;

    fn run_download<'a>(
        &'a self,
        ctx: ExecutionContext,
        task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome>;
}

/// Default Phase 1 executor until Phase 2 integrates yt-dlp, FFmpeg HLS, and Direct HTTP engines.
/// Reports cleanly rather than fabricating fake downloads.
pub struct Phase1StubExecutor;

impl TaskExecutor for Phase1StubExecutor {
    fn check_link<'a>(
        &'a self,
        _ctx: ExecutionContext,
        _task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move {
            ExecutionOutcome::Failed {
                code: "engine_not_integrated".to_string(),
                message: "Download engines are scheduled for Phase 2.".to_string(),
                details:
                    "Phase 1 implements core lifecycle, SQLite recovery, and Win32 Job Objects."
                        .to_string(),
                retryable: false,
            }
        })
    }

    fn run_download<'a>(
        &'a self,
        _ctx: ExecutionContext,
        _task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move {
            ExecutionOutcome::Failed {
                code: "engine_not_integrated".to_string(),
                message: "Download engines are scheduled for Phase 2.".to_string(),
                details:
                    "Phase 1 implements core lifecycle, SQLite recovery, and Win32 Job Objects."
                        .to_string(),
                retryable: false,
            }
        })
    }
}

#[derive(Clone)]
pub struct ExecutionContext {
    pub task_id: String,
    pub cancel_token: CancellationToken,
    pub watchdog_activity: Arc<Mutex<Instant>>,
    pub manager: Arc<TaskManager>,
}

impl ExecutionContext {
    /// Registers an active child Job Object handle immediately so Cancel/Pause/Shutdown
    /// can terminate the entire process tree at any point.
    pub fn register_process(&self, proc: Arc<ManagedProcess>) {
        self.manager.register_active_process(&self.task_id, proc);
    }

    pub fn unregister_process(&self) {
        self.manager.unregister_active_process(&self.task_id);
    }

    pub fn mark_activity(&self) {
        if let Ok(mut guard) = self.watchdog_activity.lock() {
            *guard = Instant::now();
        }
    }

    pub fn report_progress(
        &self,
        progress: f64,
        downloaded_bytes: i64,
        total_bytes: Option<i64>,
        speed_bps: i64,
        eta_secs: Option<i64>,
    ) {
        self.mark_activity();
        self.manager.record_progress(
            &self.task_id,
            progress,
            downloaded_bytes,
            total_bytes,
            speed_bps,
            eta_secs,
        );
    }

    pub fn transition_processing(&self) -> Result<(), ManagerError> {
        self.mark_activity();
        self.manager.transition_state(
            &self.task_id,
            TaskState::Processing,
            None,
            None,
            None,
            false,
        )?;
        Ok(())
    }

    pub fn record_warning(&self, category: &str, msg: &str) {
        self.manager
            .logger()
            .record("WARN", category, Some(&self.task_id), msg);
    }
}

struct ActiveWorker {
    cancel_token: CancellationToken,
    process: Option<Arc<ManagedProcess>>,
    is_pause_requested: bool,
}

pub struct TaskManagerConfig {
    pub temp_root: PathBuf,
    pub default_save_dir: PathBuf,
    pub scheduler: SchedulerLimits,
    pub watchdog: WatchdogConfig,
    pub progress_emit_interval: Duration,
    pub tools_mutating: Arc<AtomicBool>,
}

impl TaskManagerConfig {
    pub fn new(temp_root: PathBuf, default_save_dir: PathBuf) -> Self {
        Self {
            temp_root,
            default_save_dir,
            scheduler: SchedulerLimits::default(),
            watchdog: WatchdogConfig::default(),
            progress_emit_interval: Duration::from_millis(500),
            tools_mutating: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn with_tools_mutation_flag(mut self, flag: Arc<AtomicBool>) -> Self {
        self.tools_mutating = flag;
        self
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScheduleWindowPolicy {
    pub enabled: bool,
    pub start_hhmm: String,
    pub end_hhmm: String,
    pub days: Vec<u8>,
    pub pause_outside_window: bool,
    pub shutdown_when_done: bool,
}

pub struct TaskManager {
    db: Database,
    sink: Arc<dyn EventSink>,
    executor: Arc<dyn TaskExecutor>,
    config: Mutex<TaskManagerConfig>,
    active_workers: Mutex<HashMap<String, ActiveWorker>>,
    active_job_count: Arc<AtomicUsize>,
    tools_mutating: Arc<AtomicBool>,
    retry_ready_at: Mutex<HashMap<String, i64>>,
    last_progress_emit: Mutex<HashMap<String, Instant>>,
    auto_start_ids: Mutex<HashSet<String>>,
    schedule_policy: Mutex<ScheduleWindowPolicy>,
    retry_policy: Mutex<(i64, u64)>,
    logger: Arc<DiagnosticLogger>,
    pump_notify: Notify,
    shutdown_flag: CancellationToken,
    startup_summary: StartupRecoverySummary,
    has_executed_downloads: AtomicBool,
    auto_shutdown_armed: AtomicBool,
    auto_shutdown_epoch: AtomicU64,
}

#[derive(Debug, Clone)]
pub struct SubmitLinkSpec {
    pub raw_url: String,
    pub canonical_url: String,
    pub media_key: String,
    pub engine: EngineKind,
    pub output_kind: OutputKind,
    pub quality: String,
    pub format_ext: String,
    pub save_dir: Option<PathBuf>,
    pub save_subtitles: bool,
}

fn default_allow_fallback() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartReadyItem {
    pub task_id: String,
    pub output_kind: OutputKind,
    pub quality: String,
    pub format_ext: String,
    pub save_dir: Option<String>,
    pub save_subtitles: bool,
    pub single_video_only: Option<bool>,
    #[serde(default = "default_allow_fallback")]
    pub allow_fallback: bool,
}

#[derive(Debug, Clone)]
pub struct AddTaskInput<'a> {
    pub raw_url: &'a str,
    pub title_hint: Option<&'a str>,
    pub output_kind: OutputKind,
    pub engine: EngineKind,
    pub quality: &'a str,
    pub save_dir: Option<&'a Path>,
    pub initial_state: TaskState,
    pub playlist_group_id: Option<String>,
    pub playlist_index: Option<i64>,
}

fn spawn_async<F>(fut: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(fut);
    } else {
        tauri::async_runtime::spawn(fut);
    }
}

impl TaskManager {
    pub fn new(
        db: Database,
        sink: Arc<dyn EventSink>,
        executor: Arc<dyn TaskExecutor>,
        config: TaskManagerConfig,
    ) -> Result<Arc<Self>, ManagerError> {
        std::fs::create_dir_all(&config.temp_root)?;
        let logs_dir = config
            .temp_root
            .parent()
            .unwrap_or(&config.temp_root)
            .join("logs");
        let logger = Arc::new(DiagnosticLogger::new(logs_dir));
        let startup_summary = repository::recover_interrupted_on_startup(&db)?;
        let saved_adv = repository::get_setting(&db, "advanced_settings")
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str::<AdvancedSettings>(&json).ok());
        let adv = saved_adv.clone().unwrap_or_default();
        logger.prune_old_logs(adv.log_retention_days);

        let effective_scheduler = if let Some(ref s) = saved_adv {
            SchedulerLimits {
                max_concurrent_checks: s.max_concurrent_checks.clamp(1, 4),
                max_concurrent_downloads: s.max_concurrent_downloads.clamp(1, 6),
            }
        } else {
            config.scheduler
        };

        let tools_mutating = Arc::clone(&config.tools_mutating);
        let manager = Arc::new(Self {
            db,
            sink,
            executor,
            config: Mutex::new(TaskManagerConfig {
                scheduler: effective_scheduler,
                ..config
            }),
            active_workers: Mutex::new(HashMap::new()),
            active_job_count: Arc::new(AtomicUsize::new(0)),
            tools_mutating,
            retry_ready_at: Mutex::new(HashMap::new()),
            last_progress_emit: Mutex::new(HashMap::new()),
            auto_start_ids: Mutex::new(HashSet::new()),
            schedule_policy: Mutex::new(ScheduleWindowPolicy {
                enabled: adv.schedule_window_enabled,
                start_hhmm: adv.schedule_start_hhmm.clone(),
                end_hhmm: adv.schedule_end_hhmm.clone(),
                days: adv.schedule_days.clone(),
                pause_outside_window: adv.pause_outside_window,
                shutdown_when_done: adv.shutdown_when_done,
            }),
            retry_policy: Mutex::new((
                adv.max_retries.clamp(0, 10),
                adv.retry_delay_secs.clamp(1, 60),
            )),
            logger,
            pump_notify: Notify::new(),
            shutdown_flag: CancellationToken::new(),
            startup_summary,
            has_executed_downloads: AtomicBool::new(false),
            auto_shutdown_armed: AtomicBool::new(false),
            auto_shutdown_epoch: AtomicU64::new(0),
        });

        manager
            .logger
            .record("INFO", "lifecycle", None, "Grabber TaskManager started.");

        manager.sink.emit(CoreEvent::DbRecoveryNotice {
            status: manager.db.recovery_status().clone(),
            startup_summary: manager.startup_summary.clone(),
        });

        Ok(manager)
    }

    pub fn logger(&self) -> &Arc<DiagnosticLogger> {
        &self.logger
    }

    pub fn apply_advanced_settings(&self, adv: &AdvancedSettings) {
        if let Ok(mut cfg) = self.config.lock() {
            cfg.scheduler = SchedulerLimits {
                max_concurrent_checks: adv.max_concurrent_checks.clamp(1, 4),
                max_concurrent_downloads: adv.max_concurrent_downloads.clamp(1, 6),
            };
        }
        if let Ok(mut sp) = self.schedule_policy.lock() {
            *sp = ScheduleWindowPolicy {
                enabled: adv.schedule_window_enabled,
                start_hhmm: adv.schedule_start_hhmm.clone(),
                end_hhmm: adv.schedule_end_hhmm.clone(),
                days: adv.schedule_days.clone(),
                pause_outside_window: adv.pause_outside_window,
                shutdown_when_done: adv.shutdown_when_done,
            };
        }
        if !adv.shutdown_when_done {
            self.cancel_auto_shutdown();
        }
        if let Ok(mut rp) = self.retry_policy.lock() {
            *rp = (
                adv.max_retries.clamp(0, 10),
                adv.retry_delay_secs.clamp(1, 60),
            );
        }
        self.logger.prune_old_logs(adv.log_retention_days);
        self.logger.record(
            "INFO",
            "settings",
            None,
            "Applied updated Advanced settings.",
        );
        self.trigger_pump();
    }

    /// Starts the background scheduler loop on the active Tokio runtime or Tauri's async runtime.
    pub fn start_scheduler(self: &Arc<Self>) {
        let mgr = Arc::clone(self);
        spawn_async(async move {
            mgr.scheduler_loop().await;
        });
    }

    pub fn db(&self) -> &Database {
        &self.db
    }

    pub fn default_save_dir(&self) -> PathBuf {
        self.config.lock().unwrap().default_save_dir.clone()
    }

    pub fn startup_summary(&self) -> &StartupRecoverySummary {
        &self.startup_summary
    }

    pub fn active_job_counter(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.active_job_count)
    }

    pub fn trigger_pump(&self) {
        self.pump_notify.notify_one();
    }

    pub fn update_limits(&self, scheduler: SchedulerLimits, watchdog: WatchdogConfig) {
        if let Ok(mut cfg) = self.config.lock() {
            cfg.scheduler = scheduler;
            cfg.watchdog = watchdog;
        }
        self.trigger_pump();
    }

    /// Adds a single link directly into `WaitingToCheck` or `Queued` (with unique task ID & temp dir).
    pub fn add_task(&self, input: AddTaskInput<'_>) -> Result<TaskRecord, ManagerError> {
        let url = validate_download_url(input.raw_url)?;
        if !matches!(
            input.initial_state,
            TaskState::WaitingToCheck | TaskState::Ready | TaskState::Queued
        ) {
            return Err(ManagerError::Rejected(format!(
                "Invalid initial state: {}",
                input.initial_state
            )));
        }

        let cfg = self.config.lock().unwrap();
        let dir = input
            .save_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| cfg.default_save_dir.clone());
        let id = Uuid::new_v4().to_string();
        let temp_dir = cfg.temp_root.join(&id);
        drop(cfg);

        std::fs::create_dir_all(&temp_dir)?;

        let title = input
            .title_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(sanitize_filename_stem)
            .unwrap_or_else(|| url.to_string());

        let format_ext = match input.output_kind {
            OutputKind::Audio => "m4a",
            OutputKind::Video => "mp4",
        };

        let params = NewTaskParams {
            id,
            url: url.to_string(),
            canonical_url: url.to_string(),
            media_key: url.to_string(),
            output_kind: input.output_kind,
            engine: input.engine,
            initial_state: input.initial_state,
            title,
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: input.quality.to_string(),
            format_ext: format_ext.to_string(),
            save_dir: dir.display().to_string(),
            temp_dir: temp_dir.display().to_string(),
            playlist_group_id: input.playlist_group_id,
            playlist_index: input.playlist_index,
            max_retries: 3,
            metadata_json: None,
            save_subtitles: false,
        };

        let inserted = repository::insert_tasks(&self.db, &[params])?;
        let task = inserted.into_iter().next().expect("inserted one task");
        self.sink.emit(CoreEvent::TaskStateChanged {
            task: Box::new(task.clone()),
        });
        self.trigger_pump();
        Ok(task)
    }

    /// Submits one or more validated links into `WaitingToCheck`.
    /// When `auto_start` is true and a single video completes checking, it advances
    /// automatically into `Queued`.
    pub fn submit_links(
        &self,
        specs: &[SubmitLinkSpec],
        auto_start: bool,
    ) -> Result<Vec<TaskRecord>, ManagerError> {
        if specs.is_empty() {
            return Err(ManagerError::Rejected(
                "Please enter at least one link.".to_string(),
            ));
        }
        self.cancel_auto_shutdown();
        let cfg = self.config.lock().unwrap();
        let default_dir = cfg.default_save_dir.clone();
        let temp_root = cfg.temp_root.clone();
        drop(cfg);

        let mut validated = Vec::with_capacity(specs.len());
        for spec in specs {
            let url = validate_download_url(&spec.raw_url)?;
            let id = Uuid::new_v4().to_string();
            let temp_dir = temp_root.join(&id);
            let dir = spec.save_dir.as_ref().unwrap_or(&default_dir);
            validated.push((spec, url, id, temp_dir, dir.clone()));
        }

        let mut params = Vec::with_capacity(validated.len());
        for (spec, url, id, temp_dir, dir) in validated {
            std::fs::create_dir_all(&temp_dir)?;
            let format_ext = if spec.format_ext.trim().is_empty() {
                match spec.output_kind {
                    OutputKind::Audio => "m4a".to_string(),
                    OutputKind::Video => "mp4".to_string(),
                }
            } else {
                spec.format_ext.trim().to_string()
            };
            params.push(NewTaskParams {
                id,
                url: url.to_string(),
                canonical_url: spec.canonical_url.clone(),
                media_key: spec.media_key.clone(),
                output_kind: spec.output_kind,
                engine: spec.engine,
                initial_state: TaskState::WaitingToCheck,
                title: url.to_string(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: spec.quality.clone(),
                format_ext,
                save_dir: dir.display().to_string(),
                temp_dir: temp_dir.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: spec.save_subtitles,
            });
        }

        let inserted = repository::insert_tasks(&self.db, &params)?;
        if auto_start {
            if let Ok(mut set) = self.auto_start_ids.lock() {
                for t in &inserted {
                    set.insert(t.id.clone());
                }
            }
        }
        self.sink.emit(CoreEvent::QueueBatchChanged {
            reason: "submitted_links".to_string(),
        });
        self.trigger_pump();
        Ok(inserted)
    }

    /// Transitions checked `Ready` tasks (single video or playlist) into `Queued`.
    /// Playlists are expanded atomically into individual queued entries sharing a `playlist_group_id`.
    pub fn start_ready_tasks(
        &self,
        items: &[StartReadyItem],
    ) -> Result<Vec<TaskRecord>, ManagerError> {
        self.cancel_auto_shutdown();
        let cfg = self.config.lock().unwrap();
        let default_dir = cfg.default_save_dir.clone();
        let temp_root = cfg.temp_root.clone();
        drop(cfg);

        let mut queued_out = Vec::new();
        for item in items {
            let task = repository::get_task(&self.db, &item.task_id)?;
            if task.state != TaskState::Ready {
                return Err(ManagerError::Rejected(format!(
                    "Task '{}' is not ready to start (state: {})",
                    task.title, task.state
                )));
            }

            let save_dir_str = item
                .save_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if task.save_dir.is_empty() {
                        default_dir.display().to_string()
                    } else {
                        task.save_dir.clone()
                    }
                });
            let format_ext = if item.format_ext.trim().is_empty() {
                match item.output_kind {
                    OutputKind::Audio => "m4a".to_string(),
                    OutputKind::Video => "mp4".to_string(),
                }
            } else {
                item.format_ext.trim().to_string()
            };

            let meta: Option<LinkMetadata> = task
                .metadata_json
                .as_deref()
                .and_then(|j| serde_json::from_str(j).ok());

            let single_only = item.single_video_only.unwrap_or(false);
            if let Some(m) = meta
                .as_ref()
                .filter(|m| m.is_playlist && !single_only && !m.entries.is_empty())
            {
                let available: Vec<_> = m
                    .entries
                    .iter()
                    .filter(|e| !e.unavailable && validate_download_url(&e.url).is_ok())
                    .collect();
                if available.is_empty() {
                    return Err(ManagerError::Rejected(
                        "No available videos were found in this playlist.".to_string(),
                    ));
                }

                let group_id = Uuid::new_v4().to_string();
                let mut entry_params = Vec::with_capacity(available.len());
                for entry in available {
                    let id = Uuid::new_v4().to_string();
                    let temp_dir = temp_root.join(&id);
                    std::fs::create_dir_all(&temp_dir)?;
                    let clean_title = sanitize_filename_stem(&entry.title);
                    let media_key = if !m.platform.is_empty() && !entry.id.is_empty() {
                        format!("{}:{}", m.platform, entry.id)
                    } else {
                        entry.url.clone()
                    };
                    entry_params.push(NewTaskParams {
                        id,
                        url: entry.url.clone(),
                        canonical_url: entry.url.clone(),
                        media_key,
                        output_kind: item.output_kind,
                        engine: task.engine,
                        initial_state: TaskState::Queued,
                        title: clean_title,
                        uploader: entry.uploader.clone(),
                        thumbnail_url: entry.thumbnail_url.clone(),
                        duration_secs: entry.duration_secs,
                        quality: item.quality.clone(),
                        format_ext: format_ext.clone(),
                        save_dir: save_dir_str.clone(),
                        temp_dir: temp_dir.display().to_string(),
                        playlist_group_id: Some(group_id.clone()),
                        playlist_index: Some(entry.index),
                        max_retries: 3,
                        metadata_json: None,
                        save_subtitles: item.save_subtitles,
                    });
                }

                let pl_title = m.playlist_title.as_deref().unwrap_or(&task.title);
                let inserted = repository::replace_ready_playlist_with_entries(
                    &self.db,
                    &task.id,
                    &group_id,
                    &task.url,
                    pl_title,
                    &entry_params,
                )?;
                if !task.temp_dir.is_empty() {
                    let _ = std::fs::remove_dir_all(&task.temp_dir);
                }
                queued_out.extend(inserted);
            } else {
                let override_url = if single_only {
                    meta.as_ref().and_then(|m| {
                        if m.platform == "youtube" && !m.canonical_video_id.is_empty() {
                            let w =
                                format!("https://www.youtube.com/watch?v={}", m.canonical_video_id);
                            let mk = format!("youtube:{}", m.canonical_video_id);
                            Some((w.clone(), w, mk))
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };

                let effective_quality = if item.output_kind == OutputKind::Video {
                    let avail = meta
                        .as_ref()
                        .map(|m| m.available_heights.as_slice())
                        .unwrap_or(&[]);
                    match repository::resolve_preferred_video_quality(
                        &item.quality,
                        avail,
                        item.allow_fallback,
                    ) {
                        Ok((resolved_q, _did_fallback)) => resolved_q,
                        Err(reason) => {
                            let _ = self.transition_state(
                                &task.id,
                                TaskState::Failed,
                                Some("quality_unavailable"),
                                Some(&reason),
                                None,
                                false,
                            );
                            continue;
                        }
                    }
                } else {
                    item.quality.clone()
                };

                let updated = repository::configure_ready_task_and_queue(
                    &self.db,
                    repository::ConfigureReadyParams {
                        task_id: &task.id,
                        override_url: override_url
                            .as_ref()
                            .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str())),
                        output_kind: item.output_kind,
                        quality: &effective_quality,
                        format_ext: &format_ext,
                        save_dir: &save_dir_str,
                        save_subtitles: item.save_subtitles,
                    },
                )?;
                queued_out.push(updated);
            }
        }

        self.sink.emit(CoreEvent::QueueBatchChanged {
            reason: "started_ready_tasks".to_string(),
        });
        self.trigger_pump();
        Ok(queued_out)
    }

    pub fn pause_all(&self) -> Result<Vec<TaskRecord>, ManagerError> {
        let tasks = repository::list_tasks(&self.db, false)?;
        let mut paused = Vec::new();
        for t in tasks {
            if matches!(
                t.state,
                TaskState::Queued | TaskState::Downloading | TaskState::Retrying
            ) {
                if t.engine == EngineKind::Hls && t.state == TaskState::Downloading {
                    continue;
                }
                if let Ok(updated) = self.pause_task(&t.id) {
                    paused.push(updated);
                }
            }
        }
        Ok(paused)
    }

    pub fn resume_all(&self) -> Result<Vec<TaskRecord>, ManagerError> {
        let tasks = repository::list_tasks(&self.db, false)?;
        let mut resumed = Vec::new();
        for t in tasks {
            if t.state == TaskState::Paused {
                if let Ok(updated) = self.resume_task(&t.id) {
                    resumed.push(updated);
                }
            }
        }
        Ok(resumed)
    }

    pub fn remove_interrupted_tasks(&self) -> Result<(String, Vec<TaskRecord>), ManagerError> {
        let tasks = repository::list_tasks(&self.db, false)?;
        let ids: Vec<String> = tasks
            .into_iter()
            .filter(|t| {
                t.state == TaskState::Paused && t.error_code.as_deref() == Some("interrupted")
            })
            .map(|t| t.id)
            .collect();
        if ids.is_empty() {
            return Ok((String::new(), Vec::new()));
        }
        self.remove_tasks_batch("interrupted", "Removed interrupted downloads", &ids)
    }

    /// Creates a brand new Queued task from a historical item without modifying the original record.
    pub fn download_again(&self, task_id: &str) -> Result<TaskRecord, ManagerError> {
        let source = repository::get_task(&self.db, task_id)?;
        let save_dir = if source.save_dir.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(&source.save_dir))
        };
        let mut spec_task = self.add_task(AddTaskInput {
            raw_url: &source.url,
            title_hint: Some(&source.title),
            output_kind: source.output_kind,
            engine: source.engine,
            quality: &source.quality,
            save_dir: save_dir.as_deref(),
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })?;
        // Preserve format_ext & save_subtitles cleanly if audio mp3 or subtitles were requested.
        if source.format_ext != spec_task.format_ext
            || source.save_subtitles != spec_task.save_subtitles
        {
            let _ = self.db.with_conn(|c| {
                c.execute(
                    "UPDATE tasks SET format_ext = ?2, save_subtitles = ?3 WHERE id = ?1",
                    rusqlite::params![
                        spec_task.id,
                        source.format_ext,
                        if source.save_subtitles { 1 } else { 0 }
                    ],
                )?;
                Ok(())
            });
            if let Ok(refreshed) = repository::get_task(&self.db, &spec_task.id) {
                spec_task = refreshed;
            }
        }
        Ok(spec_task)
    }

    pub fn clear_history(&self) -> Result<usize, ManagerError> {
        let count = repository::clear_history_entries(&self.db)?;
        self.sink.emit(CoreEvent::QueueBatchChanged {
            reason: "history_cleared".to_string(),
        });
        Ok(count)
    }

    pub fn refresh_history_files(&self) -> Result<Vec<TaskRecord>, ManagerError> {
        Ok(repository::refresh_history_file_missing(&self.db)?)
    }

    pub fn locate_missing_file(
        &self,
        task_id: &str,
        picked_path: &Path,
    ) -> Result<TaskRecord, ManagerError> {
        if !picked_path.is_file() {
            return Err(ManagerError::Rejected(
                "The chosen file does not exist.".to_string(),
            ));
        }
        crate::core::security::ensure_safe_to_open(picked_path)?;
        let updated = repository::update_task_final_path(
            &self.db,
            task_id,
            &picked_path.display().to_string(),
            false,
        )?;
        if matches!(
            updated.state,
            TaskState::WaitingToCheck
                | TaskState::Checking
                | TaskState::Queued
                | TaskState::Downloading
                | TaskState::Processing
                | TaskState::Retrying
        ) {
            self.cancel_auto_shutdown();
        }
        if updated.state != TaskState::Retrying {
            if let Ok(mut rm) = self.retry_ready_at.lock() {
                rm.remove(task_id);
            }
        }
        self.sink.emit(CoreEvent::TaskStateChanged {
            task: Box::new(updated.clone()),
        });
        Ok(updated)
    }

    pub fn list_tasks(&self, include_removed: bool) -> Result<Vec<TaskRecord>, ManagerError> {
        Ok(repository::list_tasks(&self.db, include_removed)?)
    }

    pub fn get_task(&self, task_id: &str) -> Result<TaskRecord, ManagerError> {
        Ok(repository::get_task(&self.db, task_id)?)
    }

    pub fn transition_state(
        &self,
        task_id: &str,
        next: TaskState,
        error_code: Option<&str>,
        error_message: Option<&str>,
        error_details: Option<&str>,
        is_retryable: bool,
    ) -> Result<TaskRecord, ManagerError> {
        let safe_msg = error_message.map(redact_secrets);
        let safe_details = error_details.map(redact_secrets);
        let updated = repository::transition_task_state(
            &self.db,
            task_id,
            next,
            error_code,
            safe_msg.as_deref(),
            safe_details.as_deref(),
            is_retryable,
        )?;
        if matches!(
            updated.state,
            TaskState::WaitingToCheck
                | TaskState::Checking
                | TaskState::Queued
                | TaskState::Downloading
                | TaskState::Processing
                | TaskState::Retrying
        ) {
            self.cancel_auto_shutdown();
        }
        if updated.state != TaskState::Retrying {
            if let Ok(mut rm) = self.retry_ready_at.lock() {
                rm.remove(task_id);
            }
        }
        self.sink.emit(CoreEvent::TaskStateChanged {
            task: Box::new(updated.clone()),
        });
        Ok(updated)
    }

    /// Pauses a `Queued`, `Downloading`, or `Retrying` task (rejects `Processing`, active HLS, or invalid states).
    pub fn pause_task(&self, task_id: &str) -> Result<TaskRecord, ManagerError> {
        let current = repository::get_task(&self.db, task_id)?;
        if current.engine == EngineKind::Hls && current.state == TaskState::Downloading {
            return Err(ManagerError::Rejected(
                "HLS stream downloads cannot be paused while running; let it finish or cancel it."
                    .to_string(),
            ));
        }
        let _ = current
            .state
            .transition_to(TaskState::Paused)
            .map_err(RepoError::from)?;

        self.terminate_worker(task_id, true);
        let updated =
            match self.transition_state(task_id, TaskState::Paused, None, None, None, false) {
                Ok(t) => t,
                Err(ManagerError::Repo(RepoError::InvalidTransition(_))) => {
                    let latest = repository::get_task(&self.db, task_id)?;
                    if latest.state == TaskState::Paused {
                        latest
                    } else {
                        return Err(ManagerError::Repo(RepoError::InvalidTransition(
                            crate::core::state_machine::StateTransitionError {
                                from: latest.state,
                                to: TaskState::Paused,
                            },
                        )));
                    }
                }
                Err(e) => return Err(e),
            };
        self.trigger_pump();
        Ok(updated)
    }

    /// Resumes a `Paused` task back to `Queued`.
    pub fn resume_task(&self, task_id: &str) -> Result<TaskRecord, ManagerError> {
        let updated = self.transition_state(task_id, TaskState::Queued, None, None, None, false)?;
        self.trigger_pump();
        Ok(updated)
    }

    /// Retries a `Failed` or `Cancelled` task:
    /// - If it never started downloading (`started_at.is_none()` and not `Ready`), re-analyzes the link (`WaitingToCheck`).
    /// - If it previously started downloading, retries in the download queue (`Queued`).
    pub fn retry_task(&self, task_id: &str) -> Result<TaskRecord, ManagerError> {
        let current = repository::get_task(&self.db, task_id)?;
        if current.error_code.as_deref() == Some("unavailable")
            && !current.is_retryable
            && current.url.contains("#unavailable-")
        {
            return Err(ManagerError::Rejected(
                "This video is unavailable in the source playlist.".to_string(),
            ));
        }
        let has_metadata = current
            .metadata_json
            .as_deref()
            .is_some_and(|m| !m.trim().is_empty());
        let next = if current.started_at.is_none() && !has_metadata {
            TaskState::WaitingToCheck
        } else {
            TaskState::Queued
        };
        let updated = self.transition_state(task_id, next, None, None, None, false)?;
        self.trigger_pump();
        Ok(updated)
    }

    /// Cancels a task: terminates any running process tree immediately, transitions to `Cancelled`,
    /// and cleans up ONLY this task's isolated temporary directory (`<temp_root>/<task_id>/`).
    /// If two concurrent cancel requests race and the first already cancelled the task, the second
    /// finishes idempotently without disturbing completed tasks.
    pub fn cancel_task(&self, task_id: &str) -> Result<TaskRecord, ManagerError> {
        let current = repository::get_task(&self.db, task_id)?;
        if current.state == TaskState::Cancelled {
            self.terminate_worker(task_id, false);
            if !current.temp_dir.is_empty() {
                let _ = std::fs::remove_dir_all(&current.temp_dir);
            }
            return Ok(current);
        }
        let _ = current
            .state
            .transition_to(TaskState::Cancelled)
            .map_err(RepoError::from)?;

        self.terminate_worker(task_id, false);
        let updated =
            match self.transition_state(task_id, TaskState::Cancelled, None, None, None, false) {
                Ok(t) => t,
                Err(ManagerError::Repo(RepoError::InvalidTransition(_))) => {
                    let latest = repository::get_task(&self.db, task_id)?;
                    if latest.state == TaskState::Cancelled {
                        if !latest.temp_dir.is_empty() {
                            let _ = std::fs::remove_dir_all(&latest.temp_dir);
                        }
                        return Ok(latest);
                    }
                    return Err(ManagerError::Repo(RepoError::InvalidTransition(
                        crate::core::state_machine::StateTransitionError {
                            from: latest.state,
                            to: TaskState::Cancelled,
                        },
                    )));
                }
                Err(e) => return Err(e),
            };

        // Cancel deletes that task's temporary partial files safely inside its isolated temp_dir.
        if !updated.temp_dir.is_empty() {
            let _ = std::fs::remove_dir_all(&updated.temp_dir);
        }
        self.emit_queue_finished_if_idle();
        self.trigger_pump();
        Ok(updated)
    }

    /// Moves eligible tasks to a reversible `Removed` batch (preserving partial files for 30 days).
    /// Completed tasks are never removed.
    pub fn remove_tasks_batch(
        &self,
        kind: &str,
        description: &str,
        task_ids: &[String],
    ) -> Result<(String, Vec<TaskRecord>), ManagerError> {
        self.remove_tasks_batch_checked(kind, description, task_ids, None)
    }

    /// Moves eligible tasks to a reversible `Removed` batch with optional optimistic state
    /// validation inside the SQLite transaction so stale previews cannot remove changed items.
    pub fn remove_tasks_batch_checked(
        &self,
        kind: &str,
        description: &str,
        task_ids: &[String],
        expected_states: Option<&std::collections::HashMap<String, TaskState>>,
    ) -> Result<(String, Vec<TaskRecord>), ManagerError> {
        if expected_states.is_none() {
            for id in task_ids {
                if let Ok(t) = repository::get_task(&self.db, id) {
                    if t.state.is_active_execution() {
                        self.terminate_worker(id, true);
                    }
                }
            }
        }
        let batch_id = Uuid::new_v4().to_string();
        let removed = repository::remove_tasks_in_batch_checked(
            &self.db,
            &batch_id,
            kind,
            description,
            task_ids,
            30,
            expected_states,
        )?;
        if expected_states.is_some() {
            for t in &removed {
                self.terminate_worker(&t.id, true);
            }
        }
        self.sink.emit(CoreEvent::QueueBatchChanged {
            reason: format!("removed_batch:{batch_id}"),
        });
        if !removed.is_empty() {
            self.emit_queue_finished_if_idle();
        }
        self.trigger_pump();
        Ok((batch_id, removed))
    }

    /// Undoes a removal batch, restoring tasks and queue ordering (downloading -> Paused).
    pub fn undo_removed_batch(&self, batch_id: &str) -> Result<Vec<TaskRecord>, ManagerError> {
        let restored = repository::undo_removed_batch(&self.db, batch_id)?;
        self.sink.emit(CoreEvent::QueueBatchChanged {
            reason: format!("undo_batch:{batch_id}"),
        });
        self.trigger_pump();
        Ok(restored)
    }

    /// Purges expired (> 30 days) removal batches and cleans up only their incomplete temp dirs
    /// verified to reside inside `temp_root`. Completed media files are NEVER touched.
    pub fn purge_expired_removals(&self) -> Result<usize, ManagerError> {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let temp_root = self.config.lock().unwrap().temp_root.clone();
        let expired_dirs = repository::purge_expired_removed_batches(&self.db, now_ms)?;
        let count = expired_dirs.len();
        for dir in expired_dirs {
            let dir_path = Path::new(&dir);
            if dir_path.starts_with(&temp_root) {
                let _ = std::fs::remove_dir_all(dir_path);
            }
        }
        if count > 0 {
            tracing::info!(
                purged_count = count,
                "Purged expired 30-day removed task temp directories"
            );
            self.sink.emit(CoreEvent::QueueBatchChanged {
                reason: "expired_removals_purged".to_string(),
            });
        }
        Ok(count)
    }

    pub fn preview_keep_first_only(&self) -> Result<CleanupPreview, ManagerError> {
        let tasks = repository::list_tasks(&self.db, false)?;
        let groups: HashMap<String, repository::PlaylistGroupRecord> =
            repository::list_playlist_groups(&self.db)?
                .into_iter()
                .map(|g| (g.id.clone(), g))
                .collect();
        Ok(preview_keep_first_only(&tasks, &groups))
    }

    pub fn preview_remove_duplicates(
        &self,
        mode: DuplicateMatchMode,
    ) -> Result<CleanupPreview, ManagerError> {
        let tasks = repository::list_tasks(&self.db, false)?;
        let groups: HashMap<String, repository::PlaylistGroupRecord> =
            repository::list_playlist_groups(&self.db)?
                .into_iter()
                .map(|g| (g.id.clone(), g))
                .collect();
        Ok(preview_remove_duplicates(&tasks, &groups, mode))
    }

    pub fn check_existing_url_duplicates(
        &self,
        candidates: &[(String, String, String)],
    ) -> Result<Vec<ExistingUrlMatch>, ManagerError> {
        let tasks = repository::list_tasks(&self.db, false)?;
        Ok(find_existing_url_matches(&tasks, candidates))
    }

    pub fn get_latest_undoable_batch(&self) -> Result<Option<RemovedBatchSummary>, ManagerError> {
        Ok(repository::get_latest_undoable_batch(&self.db)?)
    }

    pub fn list_recently_removed(&self) -> Result<Vec<RecentlyRemovedItem>, ManagerError> {
        Ok(repository::list_recently_removed(&self.db)?)
    }

    pub fn restore_removed_tasks(
        &self,
        task_ids: &[String],
    ) -> Result<Vec<TaskRecord>, ManagerError> {
        let restored = repository::restore_removed_tasks(&self.db, task_ids)?;
        if !restored.is_empty() {
            self.sink.emit(CoreEvent::QueueBatchChanged {
                reason: "restored_removed_tasks".to_string(),
            });
            self.trigger_pump();
        }
        Ok(restored)
    }

    pub fn discard_removed_tasks_permanently(
        &self,
        task_ids: &[String],
    ) -> Result<usize, ManagerError> {
        let temp_root = self.config.lock().unwrap().temp_root.clone();
        let (deleted, dirs) = repository::discard_removed_tasks_permanently(&self.db, task_ids)?;
        for dir in dirs {
            let p = Path::new(&dir);
            if p.starts_with(&temp_root) {
                let _ = std::fs::remove_dir_all(p);
            }
        }
        if deleted > 0 {
            self.sink.emit(CoreEvent::QueueBatchChanged {
                reason: "discarded_removed_tasks".to_string(),
            });
        }
        Ok(deleted)
    }

    pub fn reorder_queue(&self, ordered_ids: &[String]) -> Result<(), ManagerError> {
        repository::reorder_queue_tasks(&self.db, ordered_ids)?;
        self.sink.emit(CoreEvent::QueueBatchChanged {
            reason: "reordered_queue".to_string(),
        });
        self.trigger_pump();
        Ok(())
    }

    pub fn move_tasks_to_edge(
        &self,
        task_ids: &[String],
        to_top: bool,
    ) -> Result<(), ManagerError> {
        repository::move_tasks_to_edge(&self.db, task_ids, to_top)?;
        self.sink.emit(CoreEvent::QueueBatchChanged {
            reason: if to_top { "moved_top" } else { "moved_bottom" }.to_string(),
        });
        self.trigger_pump();
        Ok(())
    }

    pub fn set_tasks_priority(
        &self,
        task_ids: &[String],
        priority: i64,
    ) -> Result<usize, ManagerError> {
        let n = repository::set_tasks_priority(&self.db, task_ids, priority)?;
        self.sink.emit(CoreEvent::QueueBatchChanged {
            reason: "priority_changed".to_string(),
        });
        self.trigger_pump();
        Ok(n)
    }

    pub fn set_tasks_schedule(
        &self,
        task_ids: &[String],
        scheduled_start_at: Option<i64>,
    ) -> Result<usize, ManagerError> {
        let n = repository::set_tasks_schedule(&self.db, task_ids, scheduled_start_at)?;
        self.sink.emit(CoreEvent::QueueBatchChanged {
            reason: "schedule_changed".to_string(),
        });
        self.trigger_pump();
        Ok(n)
    }

    pub fn hide_completed_from_queue(
        &self,
        task_ids: Option<&[String]>,
    ) -> Result<usize, ManagerError> {
        let n = repository::hide_completed_from_queue(&self.db, task_ids)?;
        if n > 0 {
            self.sink.emit(CoreEvent::QueueBatchChanged {
                reason: "cleared_completed_from_queue".to_string(),
            });
        }
        Ok(n)
    }

    pub fn bulk_pause(&self, task_ids: &[String]) -> Result<Vec<TaskRecord>, ManagerError> {
        let mut out = Vec::new();
        for id in task_ids {
            if let Ok(t) = self.pause_task(id) {
                out.push(t);
            }
        }
        Ok(out)
    }

    pub fn bulk_resume(&self, task_ids: &[String]) -> Result<Vec<TaskRecord>, ManagerError> {
        let mut out = Vec::new();
        for id in task_ids {
            if let Ok(t) = self.resume_task(id) {
                out.push(t);
            }
        }
        Ok(out)
    }

    pub fn bulk_cancel(&self, task_ids: &[String]) -> Result<Vec<TaskRecord>, ManagerError> {
        let mut out = Vec::new();
        for id in task_ids {
            if let Ok(t) = self.cancel_task(id) {
                out.push(t);
            }
        }
        Ok(out)
    }

    pub fn bulk_retry(&self, task_ids: &[String]) -> Result<Vec<TaskRecord>, ManagerError> {
        let mut out = Vec::new();
        for id in task_ids {
            if let Ok(t) = self.retry_task(id) {
                out.push(t);
            }
        }
        Ok(out)
    }

    /// Gracefully shuts down all active workers and Job Objects, checkpoints WAL, and writes
    /// a WAL-safe backup before process exit.
    pub fn shutdown(&self) {
        self.shutdown_flag.cancel();
        let ids: Vec<String> = self
            .active_workers
            .lock()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();

        for id in ids {
            self.terminate_worker(&id, true);
            // Persist interrupted active downloads safely as Paused for next startup.
            if let Ok(task) = repository::get_task(&self.db, &id) {
                if matches!(
                    task.state,
                    TaskState::Downloading | TaskState::Processing | TaskState::Retrying
                ) {
                    let _ = repository::transition_task_state(
                        &self.db,
                        &id,
                        TaskState::Paused,
                        Some("interrupted"),
                        Some("Grabber closed before download finished."),
                        None,
                        false,
                    );
                } else if task.state == TaskState::Checking {
                    let _ = self.db.with_conn(|c| {
                        c.execute(
                            "UPDATE tasks SET state = 'waiting_to_check' WHERE id = ?1 AND state = 'checking'",
                            rusqlite::params![id],
                        )?;
                        Ok(())
                    });
                }
            }
        }
        let _ = self.db.checkpoint_wal();
        let _ = self.db.create_backup();
    }

    fn register_active_process(&self, task_id: &str, proc: Arc<ManagedProcess>) {
        if let Ok(mut map) = self.active_workers.lock() {
            if let Some(worker) = map.get_mut(task_id) {
                if worker.cancel_token.is_cancelled() {
                    proc.terminate_tree();
                } else {
                    worker.process = Some(proc);
                }
            } else {
                // Worker already cancelled/removed before process registration finished: terminate immediately.
                proc.terminate_tree();
            }
        }
    }

    fn unregister_active_process(&self, task_id: &str) {
        if let Ok(mut map) = self.active_workers.lock() {
            if let Some(worker) = map.get_mut(task_id) {
                worker.process = None;
            }
        }
    }

    fn terminate_worker(&self, task_id: &str, pause_requested: bool) {
        if let Ok(mut map) = self.active_workers.lock() {
            if let Some(worker) = map.get_mut(task_id) {
                worker.is_pause_requested = pause_requested;
                worker.cancel_token.cancel();
                if let Some(proc) = worker.process.take() {
                    proc.terminate_tree();
                }
            }
        }
    }

    fn record_progress(
        &self,
        task_id: &str,
        progress: f64,
        downloaded_bytes: i64,
        total_bytes: Option<i64>,
        speed_bps: i64,
        eta_secs: Option<i64>,
    ) {
        let interval = self
            .config
            .lock()
            .map(|c| c.progress_emit_interval)
            .unwrap_or_else(|_| Duration::from_millis(500));

        let should_emit = {
            let mut last_map = self.last_progress_emit.lock().unwrap();
            let now = Instant::now();
            match last_map.get(task_id) {
                Some(prev) if now.duration_since(*prev) < interval => false,
                _ => {
                    last_map.insert(task_id.to_string(), now);
                    true
                }
            }
        };

        if should_emit {
            let _ = repository::update_task_progress(
                &self.db,
                task_id,
                progress,
                downloaded_bytes,
                total_bytes,
                speed_bps,
                eta_secs,
            );
            self.sink.emit(CoreEvent::TaskProgress {
                task_id: task_id.to_string(),
                progress,
                downloaded_bytes,
                total_bytes,
                speed_bps,
                eta_secs,
            });
        }
    }

    async fn scheduler_loop(self: Arc<Self>) {
        let mut interval = tokio::time::interval(Duration::from_millis(500));
        let mut ticks = 0u64;
        loop {
            tokio::select! {
                _ = self.shutdown_flag.cancelled() => break,
                _ = self.pump_notify.notified() => {}
                _ = interval.tick() => {
                    ticks = ticks.wrapping_add(1);
                    // Hourly safe expiration sweep for >30-day removed incomplete tasks.
                    if ticks % 7200 == 0 {
                        let _ = self.purge_expired_removals();
                    }
                }
            }
            if self.shutdown_flag.is_cancelled() {
                break;
            }
            self.pump_once();
        }
    }

    /// Runs one scheduling pass (also callable synchronously in deterministic tests).
    pub fn pump_once(self: &Arc<Self>) {
        if self.tools_mutating.load(Ordering::SeqCst) {
            return;
        }
        let Ok(tasks) = repository::list_tasks(&self.db, false) else {
            return;
        };
        let limits = self.config.lock().map(|c| c.scheduler).unwrap_or_default();

        for check_id in select_pending_checks(&tasks, limits.max_concurrent_checks) {
            self.spawn_check_worker(check_id);
        }

        let sched = self
            .schedule_policy
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        let now_local = chrono::Local::now();
        let weekday_sun0 = now_local.weekday().num_days_from_sunday() as u8;
        let minutes = now_local.hour() * 60 + now_local.minute();
        let in_window = is_within_schedule_window(
            sched.enabled,
            &sched.start_hhmm,
            &sched.end_hhmm,
            &sched.days,
            weekday_sun0,
            minutes,
        );

        if in_window {
            let now_utc_ms = chrono::Utc::now().timestamp_millis();
            let retry_map = self
                .retry_ready_at
                .lock()
                .map(|m| m.clone())
                .unwrap_or_default();
            for dl_id in select_fair_downloads_with_retries(
                &tasks,
                limits.max_concurrent_downloads,
                now_utc_ms,
                Some(&retry_map),
            ) {
                self.spawn_download_worker(dl_id);
            }
        } else if sched.pause_outside_window {
            for t in &tasks {
                if t.state == TaskState::Downloading && t.engine != EngineKind::Hls {
                    let _ = self.pause_task(&t.id);
                }
            }
        }
    }

    fn reserve_worker_slot(&self, task_id: &str) -> Option<CancellationToken> {
        if self.shutdown_flag.is_cancelled() || self.tools_mutating.load(Ordering::SeqCst) {
            return None;
        }
        let token = self.shutdown_flag.child_token();
        let mut map = self.active_workers.lock().unwrap();
        if map.contains_key(task_id) {
            return None;
        }
        map.insert(
            task_id.to_string(),
            ActiveWorker {
                cancel_token: token.clone(),
                process: None,
                is_pause_requested: false,
            },
        );
        self.active_job_count.store(map.len(), Ordering::SeqCst);
        // Dekker check: if a tool update began concurrently while inserting, back out cleanly.
        if self.tools_mutating.load(Ordering::SeqCst) {
            map.remove(task_id);
            self.active_job_count.store(map.len(), Ordering::SeqCst);
            return None;
        }
        Some(token)
    }

    fn spawn_check_worker(self: &Arc<Self>, task_id: String) {
        let Some(token) = self.reserve_worker_slot(&task_id) else {
            return;
        };
        if self
            .transition_state(&task_id, TaskState::Checking, None, None, None, false)
            .is_err()
        {
            self.cleanup_worker_entry(&task_id);
            return;
        }

        let mgr = Arc::clone(self);
        spawn_async(async move {
            mgr.run_check_task(task_id, token).await;
        });
    }

    fn spawn_download_worker(self: &Arc<Self>, task_id: String) {
        let Some(token) = self.reserve_worker_slot(&task_id) else {
            return;
        };
        if self
            .transition_state(&task_id, TaskState::Downloading, None, None, None, false)
            .is_err()
        {
            self.cleanup_worker_entry(&task_id);
            return;
        }
        self.has_executed_downloads.store(true, Ordering::SeqCst);
        self.cancel_auto_shutdown();

        let mgr = Arc::clone(self);
        spawn_async(async move {
            mgr.run_download_task(task_id, token).await;
        });
    }

    async fn run_check_task(self: Arc<Self>, task_id: String, token: CancellationToken) {
        let mut guard = WorkerCleanupGuard::new(Arc::clone(&self), task_id.clone());
        let Ok(task) = repository::get_task(&self.db, &task_id) else {
            guard.disarm();
            self.cleanup_worker_entry(&task_id);
            return;
        };
        if task.state != TaskState::Checking || token.is_cancelled() {
            guard.disarm();
            self.cleanup_worker_entry(&task_id);
            return;
        }

        let watchdog_cfg = self.config.lock().map(|c| c.watchdog).unwrap_or_default();
        let activity = Arc::new(Mutex::new(Instant::now()));

        let ctx = ExecutionContext {
            task_id: task_id.clone(),
            cancel_token: token.clone(),
            watchdog_activity: Arc::clone(&activity),
            manager: Arc::clone(&self),
        };

        let executor = Arc::clone(&self.executor);
        let fut = executor.check_link(ctx, task);
        tokio::pin!(fut);

        let mut watchdog =
            OperationWatchdog::new(watchdog_cfg.slow_threshold, watchdog_cfg.check_timeout);
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        let mut timed_out = false;

        let outcome = loop {
            tokio::select! {
                res = &mut fut => break res,
                _ = token.cancelled() => {
                    self.terminate_worker(&task_id, false);
                    break ExecutionOutcome::Cancelled;
                }
                _ = tick.tick() => {
                    match watchdog.evaluate(false) {
                        WatchdogTick::Ok => {}
                        WatchdogTick::SlowWarning { elapsed_secs } => {
                            self.sink.emit(CoreEvent::TaskSlowWarning {
                                task_id: task_id.clone(),
                                elapsed_secs,
                                message: "Taking longer than usual".to_string(),
                            });
                        }
                        WatchdogTick::TimedOut { elapsed_secs } => {
                            timed_out = true;
                            self.terminate_worker(&task_id, false);
                            break ExecutionOutcome::Failed {
                                code: "check_timeout".to_string(),
                                message: format!("Link check timed out after {elapsed_secs} seconds."),
                                details: "The site did not respond in time.".to_string(),
                                retryable: true,
                            };
                        }
                    }
                }
            }
        };

        guard.disarm();
        self.cleanup_worker_entry(&task_id);

        if let Ok(current) = repository::get_task(&self.db, &task_id) {
            if current.state == TaskState::Checking {
                match outcome {
                    ExecutionOutcome::CheckedReady {
                        title,
                        uploader,
                        thumbnail_url,
                        duration_secs,
                        metadata_json,
                    } => {
                        let meta_parsed = metadata_json
                            .as_deref()
                            .and_then(|j| serde_json::from_str::<LinkMetadata>(j).ok());

                        if let Some(m) = meta_parsed
                            .as_ref()
                            .filter(|m| m.is_playlist && !m.entries.is_empty())
                        {
                            if let Ok(mut set) = self.auto_start_ids.lock() {
                                set.remove(&task_id);
                            }
                            let group_id = Uuid::new_v4().to_string();
                            let temp_root = self.config.lock().unwrap().temp_root.clone();
                            let pl_title = m
                                .playlist_title
                                .as_deref()
                                .or(title.as_deref())
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or(&current.title)
                                .to_string();

                            let mut entry_params = Vec::with_capacity(m.entries.len());
                            for entry in &m.entries {
                                let id = Uuid::new_v4().to_string();
                                let temp_dir = temp_root.join(&id);
                                let _ = std::fs::create_dir_all(&temp_dir);
                                let valid_url =
                                    !entry.unavailable && validate_download_url(&entry.url).is_ok();
                                let entry_url = if valid_url {
                                    entry.url.clone()
                                } else {
                                    format!("{}#unavailable-{}", current.url, entry.index)
                                };
                                let media_key = if !m.platform.is_empty() && !entry.id.is_empty() {
                                    format!("{}:{}", m.platform, entry.id)
                                } else {
                                    entry_url.clone()
                                };
                                let clean_title = sanitize_filename_stem(&entry.title);
                                entry_params.push(NewTaskParams {
                                    id,
                                    url: entry_url.clone(),
                                    canonical_url: entry_url,
                                    media_key,
                                    output_kind: current.output_kind,
                                    engine: current.engine,
                                    initial_state: if valid_url {
                                        TaskState::WaitingToCheck
                                    } else {
                                        TaskState::Failed
                                    },
                                    title: clean_title,
                                    uploader: entry.uploader.clone(),
                                    thumbnail_url: entry.thumbnail_url.clone(),
                                    duration_secs: entry.duration_secs,
                                    quality: current.quality.clone(),
                                    format_ext: current.format_ext.clone(),
                                    save_dir: current.save_dir.clone(),
                                    temp_dir: temp_dir.display().to_string(),
                                    playlist_group_id: Some(group_id.clone()),
                                    playlist_index: Some(entry.index),
                                    max_retries: 3,
                                    metadata_json: None,
                                    save_subtitles: current.save_subtitles,
                                });
                            }

                            if let Ok(expanded) = repository::expand_checking_playlist_to_entries(
                                &self.db,
                                &task_id,
                                &group_id,
                                &current.url,
                                &pl_title,
                                &entry_params,
                            ) {
                                if !current.temp_dir.is_empty() {
                                    let _ = std::fs::remove_dir_all(&current.temp_dir);
                                }
                                self.sink.emit(CoreEvent::PlaylistExpanded {
                                    source_task_id: task_id.clone(),
                                    group_id,
                                    playlist_title: pl_title,
                                    entries: expanded,
                                });
                            } else {
                                let _ = repository::update_task_metadata(
                                    &self.db,
                                    &task_id,
                                    title.as_deref(),
                                    uploader.as_deref(),
                                    thumbnail_url.as_deref(),
                                    duration_secs,
                                    metadata_json.as_deref(),
                                );
                                let _ = self.transition_state(
                                    &task_id,
                                    TaskState::Ready,
                                    None,
                                    None,
                                    None,
                                    false,
                                );
                            }
                        } else {
                            let _ = repository::update_task_metadata(
                                &self.db,
                                &task_id,
                                title.as_deref(),
                                uploader.as_deref(),
                                thumbnail_url.as_deref(),
                                duration_secs,
                                metadata_json.as_deref(),
                            );
                            let ready_task = self.transition_state(
                                &task_id,
                                TaskState::Ready,
                                None,
                                None,
                                None,
                                false,
                            );
                            let should_auto = self
                                .auto_start_ids
                                .lock()
                                .map(|mut set| set.remove(&task_id))
                                .unwrap_or(false);
                            if should_auto {
                                if let Ok(rt) = ready_task {
                                    let _ = self.start_ready_tasks(&[StartReadyItem {
                                        task_id: rt.id.clone(),
                                        output_kind: rt.output_kind,
                                        quality: rt.quality.clone(),
                                        format_ext: rt.format_ext.clone(),
                                        save_dir: Some(rt.save_dir.clone()),
                                        save_subtitles: rt.save_subtitles,
                                        single_video_only: Some(true),
                                        allow_fallback: true,
                                    }]);
                                }
                            }
                        }
                    }
                    ExecutionOutcome::Failed {
                        code,
                        message,
                        details,
                        retryable,
                    } => {
                        if let Ok(mut set) = self.auto_start_ids.lock() {
                            set.remove(&task_id);
                        }
                        let _ = self.transition_state(
                            &task_id,
                            TaskState::Failed,
                            Some(&code),
                            Some(&message),
                            Some(&details),
                            retryable || timed_out,
                        );
                    }
                    ExecutionOutcome::Cancelled | ExecutionOutcome::Paused => {
                        if let Ok(mut set) = self.auto_start_ids.lock() {
                            set.remove(&task_id);
                        }
                        let _ = self.transition_state(
                            &task_id,
                            TaskState::Cancelled,
                            None,
                            None,
                            None,
                            false,
                        );
                    }
                    ExecutionOutcome::DownloadVerified { .. } => {}
                }
            }
        }
        self.trigger_pump();
    }

    async fn run_download_task(self: Arc<Self>, task_id: String, token: CancellationToken) {
        let mut guard = WorkerCleanupGuard::new(Arc::clone(&self), task_id.clone());
        let Ok(task) = repository::get_task(&self.db, &task_id) else {
            guard.disarm();
            self.cleanup_worker_entry(&task_id);
            return;
        };
        if task.state != TaskState::Downloading || token.is_cancelled() {
            guard.disarm();
            self.cleanup_worker_entry(&task_id);
            return;
        }

        let watchdog_cfg = self.config.lock().map(|c| c.watchdog).unwrap_or_default();
        let activity = Arc::new(Mutex::new(Instant::now()));

        let ctx = ExecutionContext {
            task_id: task_id.clone(),
            cancel_token: token.clone(),
            watchdog_activity: Arc::clone(&activity),
            manager: Arc::clone(&self),
        };

        let executor = Arc::clone(&self.executor);
        let fut = executor.run_download(ctx, task.clone());
        tokio::pin!(fut);

        let mut watchdog =
            OperationWatchdog::new(watchdog_cfg.slow_threshold, watchdog_cfg.stall_timeout);
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        let mut last_seen_activity = *activity.lock().unwrap();

        let outcome = loop {
            tokio::select! {
                res = &mut fut => break res,
                _ = token.cancelled() => {
                    let pause = self
                        .active_workers
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&task_id).map(|w| w.is_pause_requested))
                        .unwrap_or(false);
                    self.terminate_worker(&task_id, pause);
                    break if pause {
                        ExecutionOutcome::Paused
                    } else {
                        ExecutionOutcome::Cancelled
                    };
                }
                _ = tick.tick() => {
                    let cur_activity = *activity.lock().unwrap();
                    if cur_activity > last_seen_activity {
                        last_seen_activity = cur_activity;
                        watchdog.mark_activity();
                    }
                    match watchdog.evaluate(true) {
                        WatchdogTick::Ok => {}
                        WatchdogTick::SlowWarning { elapsed_secs } => {
                            self.sink.emit(CoreEvent::TaskSlowWarning {
                                task_id: task_id.clone(),
                                elapsed_secs,
                                message: "Still trying".to_string(),
                            });
                        }
                        WatchdogTick::TimedOut { .. } => {
                            self.terminate_worker(&task_id, false);
                            break ExecutionOutcome::Failed {
                                code: "stall_timeout".to_string(),
                                message: "Connection stopped responding.".to_string(),
                                details: "No download progress was received before the stall limit.".to_string(),
                                retryable: true,
                            };
                        }
                    }
                }
            }
        };

        guard.disarm();
        self.cleanup_worker_entry(&task_id);

        if let Ok(current) = repository::get_task(&self.db, &task_id) {
            if matches!(
                current.state,
                TaskState::Downloading | TaskState::Processing
            ) {
                match outcome {
                    ExecutionOutcome::DownloadVerified {
                        final_path,
                        total_bytes,
                    } => {
                        let _ = repository::set_task_final_output(
                            &self.db,
                            &task_id,
                            &final_path,
                            total_bytes,
                        );
                        if current.state == TaskState::Downloading {
                            let _ = self.transition_state(
                                &task_id,
                                TaskState::Processing,
                                None,
                                None,
                                None,
                                false,
                            );
                        }
                        let _ = self.transition_state(
                            &task_id,
                            TaskState::Completed,
                            None,
                            None,
                            None,
                            false,
                        );
                        self.logger.record(
                            "INFO",
                            "download",
                            Some(&task_id),
                            &format!("Completed '{}'", current.title),
                        );
                        self.emit_queue_finished_if_idle();
                    }
                    ExecutionOutcome::Failed {
                        code,
                        message,
                        details,
                        retryable,
                    } => {
                        let (max_retries_cfg, retry_delay_secs) =
                            *self.retry_policy.lock().unwrap();
                        let allowed_retries = current.max_retries.min(max_retries_cfg);
                        if retryable
                            && current.state == TaskState::Downloading
                            && current.attempt_count < allowed_retries
                        {
                            let ready_at = chrono::Utc::now().timestamp_millis()
                                + (retry_delay_secs.max(1) as i64) * 1000;
                            if let Ok(mut rm) = self.retry_ready_at.lock() {
                                rm.insert(task_id.clone(), ready_at);
                            }
                            if self
                                .transition_state(
                                    &task_id,
                                    TaskState::Retrying,
                                    Some(&code),
                                    Some(&message),
                                    Some(&details),
                                    true,
                                )
                                .is_ok()
                            {
                                self.logger.record(
                                    "WARN",
                                    "download",
                                    Some(&task_id),
                                    &format!("Retryable error ({code}), scheduled retry in {retry_delay_secs}s: {message}"),
                                );
                                let mgr = Arc::clone(&self);
                                spawn_async(async move {
                                    tokio::select! {
                                        _ = mgr.shutdown_flag.cancelled() => return,
                                        _ = tokio::time::sleep(Duration::from_secs(retry_delay_secs.max(1))) => {}
                                    }
                                    if !mgr.shutdown_flag.is_cancelled() {
                                        mgr.trigger_pump();
                                    }
                                });
                                return;
                            }
                        }

                        self.logger.record(
                            "ERROR",
                            "download",
                            Some(&task_id),
                            &format!("Failed ({code}): {message} | {details}"),
                        );
                        let _ = self.transition_state(
                            &task_id,
                            TaskState::Failed,
                            Some(&code),
                            Some(&message),
                            Some(&details),
                            retryable,
                        );
                        self.emit_queue_finished_if_idle();
                    }
                    ExecutionOutcome::Paused => {
                        if current.state == TaskState::Downloading {
                            let _ = self.transition_state(
                                &task_id,
                                TaskState::Paused,
                                None,
                                None,
                                None,
                                false,
                            );
                        }
                    }
                    ExecutionOutcome::Cancelled => {
                        let _ = self.transition_state(
                            &task_id,
                            TaskState::Cancelled,
                            None,
                            None,
                            None,
                            false,
                        );
                        if !current.temp_dir.is_empty() {
                            let _ = std::fs::remove_dir_all(&current.temp_dir);
                        }
                        self.emit_queue_finished_if_idle();
                    }
                    ExecutionOutcome::CheckedReady { .. } => {}
                }
            }
        }

        self.trigger_pump();
    }

    fn cleanup_worker_entry(&self, task_id: &str) {
        if let Ok(mut map) = self.active_workers.lock() {
            if let Some(w) = map.remove(task_id) {
                if let Some(proc) = w.process {
                    proc.terminate_tree();
                }
            }
            self.active_job_count.store(map.len(), Ordering::SeqCst);
        }
        if let Ok(mut prog_map) = self.last_progress_emit.lock() {
            prog_map.remove(task_id);
        }
    }

    /// Defines one consistent rule for unfinished queue work across queue-finished
    /// notifications and auto-shutdown checks: active, queued, scheduled, retrying,
    /// checking, and paused tasks are all pending work (paused work is never forgotten).
    pub fn has_unfinished_queue_work(tasks: &[TaskRecord]) -> bool {
        tasks.iter().any(|t| {
            matches!(
                t.state,
                TaskState::WaitingToCheck
                    | TaskState::Checking
                    | TaskState::Queued
                    | TaskState::Downloading
                    | TaskState::Processing
                    | TaskState::Retrying
                    | TaskState::Paused
            )
        })
    }

    /// Returns `true` when automatic exit-when-done is enabled, at least one download ran in
    /// this session, no active worker is running, and no queued/scheduled/paused/retrying/checking work remains.
    pub fn can_auto_shutdown_now(&self) -> bool {
        let enabled = self
            .schedule_policy
            .lock()
            .map(|s| s.shutdown_when_done)
            .unwrap_or(false);
        if !enabled || !self.has_executed_downloads.load(Ordering::SeqCst) {
            return false;
        }
        if let Ok(workers) = self.active_workers.lock() {
            if !workers.is_empty() {
                return false;
            }
        }
        let Ok(tasks) = repository::list_tasks(&self.db, false) else {
            return false;
        };
        !Self::has_unfinished_queue_work(&tasks)
    }

    /// Arms a single debounced auto-exit countdown epoch when the queue finishes cleanly.
    /// Returns `None` if already armed, disabled, or pending/scheduled/paused tasks remain.
    pub fn arm_auto_shutdown_epoch(&self) -> Option<u64> {
        if !self.can_auto_shutdown_now() {
            return None;
        }
        if self
            .auto_shutdown_armed
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return None;
        }
        if !self.can_auto_shutdown_now() {
            self.auto_shutdown_armed.store(false, Ordering::SeqCst);
            return None;
        }
        let epoch = self.auto_shutdown_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        Some(epoch)
    }

    /// Cancels any pending auto-exit countdown and invalidates its epoch token immediately.
    pub fn cancel_auto_shutdown(&self) {
        self.auto_shutdown_armed.store(false, Ordering::SeqCst);
        self.auto_shutdown_epoch.fetch_add(1, Ordering::SeqCst);
    }

    /// Verifies that a countdown epoch has not been cancelled and no new/scheduled/paused work arrived.
    pub fn is_auto_shutdown_epoch_valid(&self, epoch: u64) -> bool {
        self.auto_shutdown_armed.load(Ordering::SeqCst)
            && self.auto_shutdown_epoch.load(Ordering::SeqCst) == epoch
            && !self.shutdown_flag.is_cancelled()
            && self.can_auto_shutdown_now()
    }

    fn emit_queue_finished_if_idle(&self) {
        if !self.has_executed_downloads.load(Ordering::SeqCst) {
            return;
        }
        let Ok(tasks) = repository::list_tasks(&self.db, false) else {
            return;
        };
        if !Self::has_unfinished_queue_work(&tasks) {
            let completed_count = tasks
                .iter()
                .filter(|t| t.state == TaskState::Completed)
                .count();
            let failed_count = tasks
                .iter()
                .filter(|t| t.state == TaskState::Failed)
                .count();
            let shutdown_when_done = self.can_auto_shutdown_now();
            self.sink.emit(CoreEvent::QueueFinished {
                completed_count,
                failed_count,
                shutdown_when_done,
            });
        }
    }
}

/// Ensures panics or aborted worker futures always clean up child Job Objects,
/// release worker concurrency slots, and never strand a task in an active state.
struct WorkerCleanupGuard {
    mgr: Arc<TaskManager>,
    task_id: String,
    armed: bool,
}

impl WorkerCleanupGuard {
    fn new(mgr: Arc<TaskManager>, task_id: String) -> Self {
        Self {
            mgr,
            task_id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for WorkerCleanupGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.mgr.cleanup_worker_entry(&self.task_id);
        if self.mgr.shutdown_flag.is_cancelled() {
            return;
        }
        if let Ok(task) = repository::get_task(&self.mgr.db, &self.task_id) {
            if matches!(
                task.state,
                TaskState::Checking | TaskState::Downloading | TaskState::Processing
            ) {
                let _ = self.mgr.transition_state(
                    &self.task_id,
                    TaskState::Failed,
                    Some("worker_aborted"),
                    Some("Task worker exited unexpectedly."),
                    Some("Caught unexpected worker unwind/cancellation and cleaned up resources."),
                    true,
                );
                self.mgr.trigger_pump();
            }
        }
    }
}
