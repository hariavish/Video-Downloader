use crate::core::credentials::{
    count_stored_cookies, delete_proxy_credentials, import_netscape_cookie_file,
    load_proxy_credentials, remove_stored_cookie_file, save_proxy_credentials, secrets_cookie_path,
    validate_browser_name, AuthStatusInfo, DEFAULT_PROXY_CRED_TARGET,
};
use crate::core::diagnostics::{
    write_redacted_diagnostics_bundle, DiagnosticBundle, DiagnosticTaskSummary, LogEntry,
};
use crate::core::queue_tools::{CleanupPreview, DuplicateMatchMode, ExistingUrlMatch};
use crate::core::security::{
    redact_secrets, validate_custom_format_expr, validate_download_url, validate_proxy_config,
    validate_ytdlp_extra_args,
};
use crate::core::state_machine::TaskState;
use crate::core::task_manager::{AddTaskInput, StartReadyItem, SubmitLinkSpec, TaskManager};
use crate::core::v2_import::{
    execute_v2_import, preview_v2_import, V2ImportPreview, V2ImportRequest, V2ImportResult,
};
use crate::db::backup::{stage_pending_restore, verify_db_file};
use crate::db::repository::{
    list_playlist_groups, load_advanced_settings, load_simple_settings, save_advanced_settings,
    save_simple_settings, AdvancedSettings, CoreStatusSnapshot, OutputKind, PlaylistGroupRecord,
    RecentlyRemovedItem, RemovedBatchSummary, SimpleSettings, StartupRecoverySummary, TaskRecord,
};
use crate::db::DbRecoveryStatus;
use crate::engines::converter::{run_ffmpeg_conversion, ConversionPreset, ConversionResult};
use crate::engines::tools_mgr::{build_http_client, ToolVersionsInfo, ToolsManager, ToolsStatus};
use crate::engines::ytdlp::canonicalize_url;
use crate::engines::{detect_engine_for_url, RealDownloadExecutor};
use crate::platform::mac_integration::set_macos_run_at_startup;
use crate::platform::{
    extract_valid_urls_from_text, get_disk_space, open_media_file, read_clipboard_http_url,
    read_clipboard_http_urls, show_in_folder, DiskSpaceInfo,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    pub manager: Arc<TaskManager>,
    pub executor: Arc<RealDownloadExecutor>,
    pub tools: ToolsManager,
    pub tools_installing: Arc<AtomicBool>,
    pub exiting: Arc<AtomicBool>,
    pub app_data_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolsEventPayload {
    pub installing: bool,
    pub status: ToolsStatus,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CoreStatusResponse {
    pub app_version: &'static str,
    pub db_path: String,
    pub recovery_status: DbRecoveryStatus,
    pub startup_summary: StartupRecoverySummary,
    pub task_count: usize,
}

#[derive(Debug, Deserialize)]
pub struct SubmitLinkRequest {
    pub url: String,
    pub title: Option<String>,
    pub output_kind: Option<OutputKind>,
    pub quality: Option<String>,
    pub save_dir: Option<String>,
    pub start_immediately: Option<bool>,
}

#[tauri::command]
pub async fn get_core_status(state: State<'_, AppState>) -> Result<CoreStatusResponse, String> {
    let tasks = state.manager.list_tasks(false).map_err(|e| e.to_string())?;
    tracing::info!(
        task_count = tasks.len(),
        "Frontend IPC connected: get_core_status served"
    );
    Ok(CoreStatusResponse {
        app_version: env!("CARGO_PKG_VERSION"),
        db_path: state.manager.db().db_path().display().to_string(),
        recovery_status: state.manager.db().recovery_status().clone(),
        startup_summary: state.manager.startup_summary().clone(),
        task_count: tasks.len(),
    })
}

#[tauri::command]
pub async fn list_tasks(
    state: State<'_, AppState>,
    include_removed: Option<bool>,
) -> Result<Vec<TaskRecord>, String> {
    state
        .manager
        .list_tasks(include_removed.unwrap_or(false))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_playlist_groups(
    state: State<'_, AppState>,
) -> Result<Vec<PlaylistGroupRecord>, String> {
    list_playlist_groups(state.manager.db()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn submit_link(
    state: State<'_, AppState>,
    req: SubmitLinkRequest,
) -> Result<TaskRecord, String> {
    let save_dir = req.save_dir.as_deref().map(PathBuf::from);
    let initial = if req.start_immediately.unwrap_or(false) {
        TaskState::Queued
    } else {
        TaskState::WaitingToCheck
    };
    let engine = detect_engine_for_url(&req.url);
    state
        .manager
        .add_task(AddTaskInput {
            raw_url: &req.url,
            title_hint: req.title.as_deref(),
            output_kind: req.output_kind.unwrap_or(OutputKind::Video),
            engine,
            quality: req.quality.as_deref().unwrap_or("best"),
            save_dir: save_dir.as_deref(),
            initial_state: initial,
            playlist_group_id: None,
            playlist_index: None,
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn pause_task(state: State<'_, AppState>, task_id: String) -> Result<TaskRecord, String> {
    state
        .manager
        .pause_task(&task_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn resume_task(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<TaskRecord, String> {
    state
        .manager
        .resume_task(&task_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cancel_task(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<TaskRecord, String> {
    state
        .manager
        .cancel_task(&task_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn retry_task(state: State<'_, AppState>, task_id: String) -> Result<TaskRecord, String> {
    state
        .manager
        .retry_task(&task_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_tasks_batch(
    state: State<'_, AppState>,
    kind: String,
    description: String,
    task_ids: Vec<String>,
    expected_states: Option<
        std::collections::HashMap<String, crate::core::state_machine::TaskState>,
    >,
) -> Result<(String, Vec<TaskRecord>), String> {
    state
        .manager
        .remove_tasks_batch_checked(&kind, &description, &task_ids, expected_states.as_ref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn undo_removed_batch(
    state: State<'_, AppState>,
    batch_id: String,
) -> Result<Vec<TaskRecord>, String> {
    state
        .manager
        .undo_removed_batch(&batch_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_db_integrity(state: State<'_, AppState>) -> Result<bool, String> {
    state
        .manager
        .db()
        .check_integrity()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn create_db_backup(state: State<'_, AppState>) -> Result<String, String> {
    state
        .manager
        .db()
        .create_backup()
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_tools_status(state: State<'_, AppState>) -> Result<ToolsEventPayload, String> {
    Ok(ToolsEventPayload {
        installing: state.tools_installing.load(Ordering::SeqCst),
        status: state.tools.status(),
        error: None,
    })
}

pub async fn run_tools_bootstrap(
    app: AppHandle,
    tools: ToolsManager,
    installing_flag: Arc<AtomicBool>,
) -> Result<ToolsStatus, String> {
    if installing_flag.swap(true, Ordering::SeqCst) {
        return Ok(tools.status());
    }

    let _ = app.emit(
        "grabber://tools-event",
        ToolsEventPayload {
            installing: true,
            status: tools.status(),
            error: None,
        },
    );

    let outcome: Result<(), String> = async {
        let client = build_http_client(30).map_err(|e| e.to_string())?;
        if tools.resolve_ytdlp().is_none() {
            tools
                .install_or_update_ytdlp(&client)
                .await
                .map_err(|e| e.to_string())?;
        }
        if tools.resolve_ffmpeg().is_none() || tools.resolve_ffprobe().is_none() {
            tools
                .install_pinned_ffmpeg(&client)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    .await;

    installing_flag.store(false, Ordering::SeqCst);
    let updated = tools.status();
    let err_msg = outcome.as_ref().err().cloned();
    let _ = app.emit(
        "grabber://tools-event",
        ToolsEventPayload {
            installing: false,
            status: updated.clone(),
            error: err_msg.clone(),
        },
    );

    outcome?;
    Ok(updated)
}

#[tauri::command]
pub async fn install_or_repair_tools(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ToolsStatus, String> {
    run_tools_bootstrap(
        app,
        state.tools.clone(),
        Arc::clone(&state.tools_installing),
    )
    .await
}

#[tauri::command]
pub async fn update_ytdlp(state: State<'_, AppState>) -> Result<ToolsStatus, String> {
    let client = build_http_client(30).map_err(|e| e.to_string())?;
    state
        .tools
        .install_or_update_ytdlp(&client)
        .await
        .map_err(|e| e.to_string())?;
    Ok(state.tools.status())
}

#[derive(Debug, Deserialize)]
pub struct SubmitLinksRequest {
    pub urls: Vec<String>,
    pub output_kind: Option<OutputKind>,
    pub quality: Option<String>,
    pub format_ext: Option<String>,
    pub save_dir: Option<String>,
    pub save_subtitles: Option<bool>,
    pub auto_start: Option<bool>,
}

fn collect_approved_roots(state: &AppState) -> Vec<PathBuf> {
    let mut roots = vec![state.manager.default_save_dir()];
    let default_str = state.manager.default_save_dir().display().to_string();
    if let Ok(settings) = load_simple_settings(state.manager.db(), &default_str) {
        if !settings.default_save_dir.trim().is_empty() {
            roots.push(PathBuf::from(settings.default_save_dir));
        }
    }
    if let Ok(tasks) = state.manager.list_tasks(true) {
        for t in tasks {
            if !t.save_dir.trim().is_empty() {
                let p = PathBuf::from(t.save_dir);
                if !roots.contains(&p) {
                    roots.push(p);
                }
            }
        }
    }
    roots
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<SimpleSettings, String> {
    let fallback = state.manager.default_save_dir().display().to_string();
    load_simple_settings(state.manager.db(), &fallback).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppState>,
    settings: SimpleSettings,
) -> Result<SimpleSettings, String> {
    let mut clean = settings;
    if clean.default_save_dir.trim().is_empty() {
        clean.default_save_dir = state.manager.default_save_dir().display().to_string();
    }
    save_simple_settings(state.manager.db(), &clean).map_err(|e| e.to_string())?;
    if let Ok(exe) = std::env::current_exe() {
        if let Err(e) = set_macos_run_at_startup(clean.launch_at_startup, &exe) {
            tracing::warn!(error = %e, "Failed updating macOS LaunchAgent login item");
            state.manager.logger().record(
                "WARN",
                "startup",
                None,
                &format!("Failed updating LaunchAgent login item: {e}"),
            );
        }
    }
    Ok(clean)
}

#[tauri::command]
pub async fn get_disk_space_info(
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<DiskSpaceInfo, String> {
    let target = path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| state.manager.default_save_dir());
    Ok(get_disk_space(&target))
}

#[tauri::command]
pub async fn read_clipboard_link() -> Result<Option<String>, String> {
    Ok(read_clipboard_http_url())
}

#[tauri::command]
pub async fn read_clipboard_links() -> Result<Vec<String>, String> {
    Ok(read_clipboard_http_urls())
}

#[tauri::command]
pub async fn extract_urls_from_drop(text: String) -> Result<Vec<String>, String> {
    Ok(extract_valid_urls_from_text(&text))
}

#[tauri::command]
pub async fn submit_links(
    state: State<'_, AppState>,
    req: SubmitLinksRequest,
) -> Result<Vec<TaskRecord>, String> {
    let fallback = state.manager.default_save_dir().display().to_string();
    let settings = load_simple_settings(state.manager.db(), &fallback).ok();
    let output_kind = req
        .output_kind
        .or_else(|| settings.as_ref().map(|s| s.default_output_kind))
        .unwrap_or(OutputKind::Video);
    let quality = req
        .quality
        .or_else(|| settings.as_ref().map(|s| s.default_quality.clone()))
        .unwrap_or_else(|| "best".to_string());
    let format_ext = req.format_ext.unwrap_or_else(|| match output_kind {
        OutputKind::Audio => "m4a".to_string(),
        OutputKind::Video => "mp4".to_string(),
    });
    let save_dir = req
        .save_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| settings.map(|s| PathBuf::from(s.default_save_dir)));

    let mut specs = Vec::with_capacity(req.urls.len());
    for raw in &req.urls {
        let valid = validate_download_url(raw).map_err(|e| e.to_string())?;
        let canon = canonicalize_url(valid.as_str());
        let media_key = if !canon.video_id.is_empty() && canon.platform != "web" {
            format!("{}:{}", canon.platform, canon.video_id)
        } else {
            canon.canonical_url.clone()
        };
        let engine = detect_engine_for_url(valid.as_str());
        specs.push(SubmitLinkSpec {
            raw_url: valid.to_string(),
            canonical_url: canon.canonical_url,
            media_key,
            engine,
            output_kind,
            quality: quality.clone(),
            format_ext: format_ext.clone(),
            save_dir: save_dir.clone(),
            save_subtitles: req.save_subtitles.unwrap_or(false),
        });
    }

    state
        .manager
        .submit_links(&specs, req.auto_start.unwrap_or(false))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn start_ready_tasks(
    state: State<'_, AppState>,
    items: Vec<StartReadyItem>,
) -> Result<Vec<TaskRecord>, String> {
    state
        .manager
        .start_ready_tasks(&items)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn pause_all_tasks(state: State<'_, AppState>) -> Result<Vec<TaskRecord>, String> {
    state.manager.pause_all().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn resume_all_tasks(state: State<'_, AppState>) -> Result<Vec<TaskRecord>, String> {
    state.manager.resume_all().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_interrupted_tasks(
    state: State<'_, AppState>,
) -> Result<(String, Vec<TaskRecord>), String> {
    state
        .manager
        .remove_interrupted_tasks()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_task_file(state: State<'_, AppState>, task_id: String) -> Result<(), String> {
    let task = state
        .manager
        .get_task(&task_id)
        .map_err(|e| e.to_string())?;
    let Some(final_path) = task.final_path.as_deref() else {
        return Err("No downloaded file path is recorded for this item.".to_string());
    };
    let path = Path::new(final_path);
    let roots = collect_approved_roots(&state);
    open_media_file(path, &roots, Some(path)).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn show_task_in_folder(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<(), String> {
    let task = state
        .manager
        .get_task(&task_id)
        .map_err(|e| e.to_string())?;
    let Some(final_path) = task.final_path.as_deref() else {
        return Err("No downloaded file path is recorded for this item.".to_string());
    };
    let path = Path::new(final_path);
    let roots = collect_approved_roots(&state);
    show_in_folder(path, &roots, Some(path)).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn download_again(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<TaskRecord, String> {
    state
        .manager
        .download_again(&task_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn clear_history(state: State<'_, AppState>) -> Result<usize, String> {
    state.manager.clear_history().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn refresh_history_files(state: State<'_, AppState>) -> Result<Vec<TaskRecord>, String> {
    state
        .manager
        .refresh_history_files()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn locate_missing_file(
    state: State<'_, AppState>,
    task_id: String,
    new_path: String,
) -> Result<TaskRecord, String> {
    state
        .manager
        .locate_missing_file(&task_id, Path::new(&new_path))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rollback_ytdlp(state: State<'_, AppState>) -> Result<ToolsStatus, String> {
    state.tools.rollback_ytdlp().map_err(|e| e.to_string())?;
    Ok(state.tools.status())
}

#[tauri::command]
pub async fn preview_keep_first_only(state: State<'_, AppState>) -> Result<CleanupPreview, String> {
    state
        .manager
        .preview_keep_first_only()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn preview_remove_duplicates(
    state: State<'_, AppState>,
    mode: Option<DuplicateMatchMode>,
) -> Result<CleanupPreview, String> {
    state
        .manager
        .preview_remove_duplicates(mode.unwrap_or_default())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_existing_url_duplicates(
    state: State<'_, AppState>,
    urls: Vec<String>,
    output_kind: Option<OutputKind>,
) -> Result<Vec<ExistingUrlMatch>, String> {
    let out_kind = output_kind.unwrap_or(OutputKind::Video);
    let mut candidates = Vec::with_capacity(urls.len());
    for raw in urls {
        if let Ok(valid) = validate_download_url(&raw) {
            let canon = canonicalize_url(valid.as_str());
            let media_key = if !canon.video_id.is_empty() && canon.platform != "web" {
                format!("{}:{}", canon.platform, canon.video_id)
            } else {
                canon.canonical_url.clone()
            };
            candidates.push((raw, media_key, out_kind.as_str().to_string()));
        }
    }
    state
        .manager
        .check_existing_url_duplicates(&candidates)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_latest_undoable_batch(
    state: State<'_, AppState>,
) -> Result<Option<RemovedBatchSummary>, String> {
    state
        .manager
        .get_latest_undoable_batch()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_recently_removed(
    state: State<'_, AppState>,
) -> Result<Vec<RecentlyRemovedItem>, String> {
    state
        .manager
        .list_recently_removed()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn restore_removed_tasks(
    state: State<'_, AppState>,
    task_ids: Vec<String>,
) -> Result<Vec<TaskRecord>, String> {
    state
        .manager
        .restore_removed_tasks(&task_ids)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn discard_removed_tasks_permanently(
    state: State<'_, AppState>,
    task_ids: Vec<String>,
) -> Result<usize, String> {
    state
        .manager
        .discard_removed_tasks_permanently(&task_ids)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn reorder_queue_tasks(
    state: State<'_, AppState>,
    ordered_ids: Vec<String>,
) -> Result<(), String> {
    state
        .manager
        .reorder_queue(&ordered_ids)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn move_tasks_to_edge(
    state: State<'_, AppState>,
    task_ids: Vec<String>,
    to_top: bool,
) -> Result<(), String> {
    state
        .manager
        .move_tasks_to_edge(&task_ids, to_top)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_tasks_priority(
    state: State<'_, AppState>,
    task_ids: Vec<String>,
    priority: i64,
) -> Result<usize, String> {
    state
        .manager
        .set_tasks_priority(&task_ids, priority)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_tasks_schedule(
    state: State<'_, AppState>,
    task_ids: Vec<String>,
    scheduled_start_at: Option<i64>,
) -> Result<usize, String> {
    state
        .manager
        .set_tasks_schedule(&task_ids, scheduled_start_at)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn hide_completed_from_queue(
    state: State<'_, AppState>,
    task_ids: Option<Vec<String>>,
) -> Result<usize, String> {
    state
        .manager
        .hide_completed_from_queue(task_ids.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn bulk_pause_tasks(
    state: State<'_, AppState>,
    task_ids: Vec<String>,
) -> Result<Vec<TaskRecord>, String> {
    state
        .manager
        .bulk_pause(&task_ids)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn bulk_resume_tasks(
    state: State<'_, AppState>,
    task_ids: Vec<String>,
) -> Result<Vec<TaskRecord>, String> {
    state
        .manager
        .bulk_resume(&task_ids)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn bulk_cancel_tasks(
    state: State<'_, AppState>,
    task_ids: Vec<String>,
) -> Result<Vec<TaskRecord>, String> {
    state
        .manager
        .bulk_cancel(&task_ids)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn bulk_retry_tasks(
    state: State<'_, AppState>,
    task_ids: Vec<String>,
) -> Result<Vec<TaskRecord>, String> {
    state
        .manager
        .bulk_retry(&task_ids)
        .map_err(|e| e.to_string())
}

#[derive(Debug, Serialize)]
pub struct NetworkTestResult {
    pub status_code: u16,
    pub latency_ms: u64,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsExportBundle {
    pub simple: SimpleSettings,
    pub advanced: AdvancedSettings,
}

fn current_auth_status(state: &AppState, adv: &AdvancedSettings) -> AuthStatusInfo {
    let secrets_dir = state.app_data_dir.join("secrets");
    let cookie_path = secrets_cookie_path(&secrets_dir);
    let cookie_entry_count = if cookie_path.is_file() {
        count_stored_cookies(&secrets_dir)
    } else {
        0
    };
    let creds = load_proxy_credentials(DEFAULT_PROXY_CRED_TARGET);
    AuthStatusInfo {
        auth_mode: adv.auth_mode.clone(),
        browser_name: adv.browser_name.clone(),
        cookie_file_present: cookie_path.is_file() && cookie_entry_count > 0,
        cookie_entry_count,
        has_proxy_credentials: creds.is_some(),
        proxy_username: creds.map(|(u, _)| u),
    }
}

#[tauri::command]
pub async fn get_advanced_settings(state: State<'_, AppState>) -> Result<AdvancedSettings, String> {
    load_advanced_settings(state.manager.db()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_advanced_settings_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AdvancedSettings,
) -> Result<AdvancedSettings, String> {
    let mut clean = settings;
    clean.custom_format_expr =
        validate_custom_format_expr(&clean.custom_format_expr).map_err(|e| e.to_string())?;
    clean.extra_ytdlp_flags =
        validate_ytdlp_extra_args(&clean.extra_ytdlp_flags).map_err(|e| e.to_string())?;
    if clean.proxy_enabled {
        let _ = validate_proxy_config(&clean.proxy_scheme, &clean.proxy_host, clean.proxy_port)
            .map_err(|e| e.to_string())?;
    }
    if clean.auth_mode == "browser" {
        clean.browser_name = validate_browser_name(&clean.browser_name)?;
    }
    clean.max_concurrent_downloads = clean.max_concurrent_downloads.clamp(1, 6);
    clean.max_concurrent_checks = clean.max_concurrent_checks.clamp(1, 4);
    clean.max_retries = clean.max_retries.clamp(0, 10);
    clean.retry_delay_secs = clean.retry_delay_secs.clamp(1, 60);
    clean.connect_timeout_secs = clean.connect_timeout_secs.clamp(5, 120);
    clean.read_timeout_secs = clean.read_timeout_secs.clamp(5, 300);
    clean.fragment_concurrency = clean.fragment_concurrency.clamp(1, 8);
    clean.audio_bitrate_kbps = clean.audio_bitrate_kbps.clamp(64, 320);

    save_advanced_settings(state.manager.db(), &clean).map_err(|e| e.to_string())?;
    state.executor.update_runtime(clean.clone())?;
    state.manager.apply_advanced_settings(&clean);
    if !clean.shutdown_when_done {
        let _ = app.emit("grabber://auto-exit-cancelled", ());
    }
    Ok(clean)
}

#[tauri::command]
pub async fn reset_advanced_settings(
    state: State<'_, AppState>,
) -> Result<AdvancedSettings, String> {
    let def = AdvancedSettings::default();
    save_advanced_settings(state.manager.db(), &def).map_err(|e| e.to_string())?;
    state.executor.update_runtime(def.clone())?;
    state.manager.apply_advanced_settings(&def);
    Ok(def)
}

#[tauri::command]
pub async fn get_auth_status(state: State<'_, AppState>) -> Result<AuthStatusInfo, String> {
    let adv = load_advanced_settings(state.manager.db()).map_err(|e| e.to_string())?;
    Ok(current_auth_status(&state, &adv))
}

#[tauri::command]
pub async fn import_cookie_file(
    state: State<'_, AppState>,
    source_path: String,
) -> Result<AuthStatusInfo, String> {
    let secrets_dir = state.app_data_dir.join("secrets");
    import_netscape_cookie_file(&secrets_dir, Path::new(&source_path))?;
    let mut adv = load_advanced_settings(state.manager.db()).map_err(|e| e.to_string())?;
    adv.auth_mode = "cookie_file".to_string();
    save_advanced_settings(state.manager.db(), &adv).map_err(|e| e.to_string())?;
    state.executor.update_runtime(adv.clone())?;
    state.manager.logger().record(
        "INFO",
        "auth",
        None,
        "Imported validated Netscape cookie file.",
    );
    Ok(current_auth_status(&state, &adv))
}

#[tauri::command]
pub async fn clear_auth_config(state: State<'_, AppState>) -> Result<AuthStatusInfo, String> {
    let secrets_dir = state.app_data_dir.join("secrets");
    remove_stored_cookie_file(&secrets_dir)?;
    let mut adv = load_advanced_settings(state.manager.db()).map_err(|e| e.to_string())?;
    adv.auth_mode = "none".to_string();
    save_advanced_settings(state.manager.db(), &adv).map_err(|e| e.to_string())?;
    state.executor.update_runtime(adv.clone())?;
    state.manager.logger().record(
        "INFO",
        "auth",
        None,
        "Cleared authentication and cookie files.",
    );
    Ok(current_auth_status(&state, &adv))
}

#[tauri::command]
pub async fn save_proxy_credentials_cmd(
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> Result<AuthStatusInfo, String> {
    if username.trim().is_empty() {
        return Err("Proxy username cannot be empty.".to_string());
    }
    save_proxy_credentials(DEFAULT_PROXY_CRED_TARGET, username.trim(), &password)?;
    let adv = load_advanced_settings(state.manager.db()).map_err(|e| e.to_string())?;
    state.executor.update_runtime(adv.clone())?;
    state.manager.logger().record(
        "INFO",
        "network",
        None,
        if cfg!(target_os = "macos") {
            "Updated proxy credentials in macOS Keychain."
        } else {
            "Updated proxy credentials in system credential store."
        },
    );
    Ok(current_auth_status(&state, &adv))
}

#[tauri::command]
pub async fn clear_proxy_credentials_cmd(
    state: State<'_, AppState>,
) -> Result<AuthStatusInfo, String> {
    delete_proxy_credentials(DEFAULT_PROXY_CRED_TARGET)?;
    let adv = load_advanced_settings(state.manager.db()).map_err(|e| e.to_string())?;
    state.executor.update_runtime(adv.clone())?;
    Ok(current_auth_status(&state, &adv))
}

#[tauri::command]
pub async fn test_network_connection(
    state: State<'_, AppState>,
    target_url: Option<String>,
) -> Result<NetworkTestResult, String> {
    let raw = target_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://www.youtube.com/robots.txt");
    let valid = validate_download_url(raw).map_err(|e| e.to_string())?;
    let (status_code, latency_ms, summary) = state
        .executor
        .test_network_connection(valid.as_str())
        .await?;
    Ok(NetworkTestResult {
        status_code,
        latency_ms,
        summary,
    })
}

#[tauri::command]
pub async fn get_tool_versions(state: State<'_, AppState>) -> Result<ToolVersionsInfo, String> {
    Ok(state.tools.query_versions())
}

#[tauri::command]
pub async fn get_diagnostic_logs(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<LogEntry>, String> {
    Ok(state.manager.logger().list_recent(limit.unwrap_or(200)))
}

#[tauri::command]
pub async fn export_diagnostics_bundle(
    state: State<'_, AppState>,
    dest_path: String,
) -> Result<String, String> {
    let tasks = state.manager.list_tasks(true).map_err(|e| e.to_string())?;
    let adv = load_advanced_settings(state.manager.db()).map_err(|e| e.to_string())?;
    let st = state.tools.status();
    let logs = state.manager.logger().list_recent(500);
    let summary: Vec<DiagnosticTaskSummary> = tasks
        .iter()
        .map(|t| DiagnosticTaskSummary {
            id: t.id.clone(),
            state: t.state.as_db_str().to_string(),
            engine: t.engine.as_str().to_string(),
            output_kind: t.output_kind.as_str().to_string(),
            quality: t.quality.clone(),
            format_ext: t.format_ext.clone(),
            error_code: t.error_code.clone(),
            error_message: t.error_message.as_deref().map(redact_secrets),
            error_details: t.error_details.as_deref().map(redact_secrets),
        })
        .collect();

    let bundle = DiagnosticBundle {
        exported_at_utc: chrono::Utc::now().to_rfc3339(),
        app_version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        core: CoreStatusSnapshot {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            db_path: state.manager.db().db_path().display().to_string(),
            task_count: tasks.len(),
        },
        ytdlp_present: st.ytdlp_present,
        ffmpeg_present: st.ffmpeg_present,
        ffprobe_present: st.ffprobe_present,
        advanced_settings_redacted: adv,
        task_summary: summary,
        recent_logs: logs,
    };

    let dest = PathBuf::from(&dest_path);
    write_redacted_diagnostics_bundle(&dest, &bundle)?;
    Ok(dest.display().to_string())
}

#[tauri::command]
pub async fn export_settings_bundle(
    state: State<'_, AppState>,
    dest_path: String,
) -> Result<String, String> {
    let fallback = state.manager.default_save_dir().display().to_string();
    let simple = load_simple_settings(state.manager.db(), &fallback).map_err(|e| e.to_string())?;
    let advanced = load_advanced_settings(state.manager.db()).map_err(|e| e.to_string())?;
    let bundle = SettingsExportBundle { simple, advanced };
    let json = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
    std::fs::write(&dest_path, json).map_err(|e| format!("Failed to write settings file: {e}"))?;
    Ok(dest_path)
}

#[tauri::command]
pub async fn import_settings_bundle(
    state: State<'_, AppState>,
    source_path: String,
) -> Result<SettingsExportBundle, String> {
    let content = std::fs::read_to_string(&source_path)
        .map_err(|e| format!("Cannot read settings file: {e}"))?;
    let mut parsed: SettingsExportBundle =
        serde_json::from_str(&content).map_err(|e| format!("Invalid settings file: {e}"))?;
    if parsed.simple.default_save_dir.trim().is_empty() {
        parsed.simple.default_save_dir = state.manager.default_save_dir().display().to_string();
    }
    parsed.advanced.custom_format_expr =
        validate_custom_format_expr(&parsed.advanced.custom_format_expr)
            .map_err(|e| e.to_string())?;
    parsed.advanced.extra_ytdlp_flags =
        validate_ytdlp_extra_args(&parsed.advanced.extra_ytdlp_flags).map_err(|e| e.to_string())?;
    if parsed.advanced.proxy_enabled {
        let _ = validate_proxy_config(
            &parsed.advanced.proxy_scheme,
            &parsed.advanced.proxy_host,
            parsed.advanced.proxy_port,
        )
        .map_err(|e| e.to_string())?;
    }
    if parsed.advanced.auth_mode == "browser" {
        parsed.advanced.browser_name = validate_browser_name(&parsed.advanced.browser_name)?;
    }
    parsed.advanced.max_concurrent_downloads = parsed.advanced.max_concurrent_downloads.clamp(1, 6);
    parsed.advanced.max_concurrent_checks = parsed.advanced.max_concurrent_checks.clamp(1, 4);
    parsed.advanced.max_retries = parsed.advanced.max_retries.clamp(0, 10);
    parsed.advanced.retry_delay_secs = parsed.advanced.retry_delay_secs.clamp(1, 60);
    parsed.advanced.connect_timeout_secs = parsed.advanced.connect_timeout_secs.clamp(5, 120);
    parsed.advanced.read_timeout_secs = parsed.advanced.read_timeout_secs.clamp(5, 300);
    parsed.advanced.fragment_concurrency = parsed.advanced.fragment_concurrency.clamp(1, 8);
    parsed.advanced.audio_bitrate_kbps = parsed.advanced.audio_bitrate_kbps.clamp(64, 320);
    save_simple_settings(state.manager.db(), &parsed.simple).map_err(|e| e.to_string())?;
    save_advanced_settings(state.manager.db(), &parsed.advanced).map_err(|e| e.to_string())?;
    if let Ok(exe) = std::env::current_exe() {
        if let Err(e) = set_macos_run_at_startup(parsed.simple.launch_at_startup, &exe) {
            tracing::warn!(error = %e, "Failed syncing macOS LaunchAgent after settings import");
        }
    }
    state.executor.update_runtime(parsed.advanced.clone())?;
    state.manager.apply_advanced_settings(&parsed.advanced);
    Ok(parsed)
}

#[tauri::command]
pub async fn restore_db_from_backup(
    state: State<'_, AppState>,
    backup_path: String,
) -> Result<String, String> {
    let src = Path::new(&backup_path);
    if !verify_db_file(src).map_err(|e| e.to_string())? {
        return Err("Selected backup file failed SQLite integrity verification.".to_string());
    }
    state
        .manager
        .db()
        .create_backup()
        .map_err(|e| format!("Could not create safety snapshot before staging restore: {e}"))?;
    stage_pending_restore(src, &state.app_data_dir)
        .map_err(|e| format!("Failed staging verified backup: {e}"))?;
    Ok("Backup verified! Restart Grabber to finish applying this database snapshot.".to_string())
}

#[tauri::command]
pub async fn run_media_conversion(
    state: State<'_, AppState>,
    source_path: String,
    dest_dir: Option<String>,
    preset: ConversionPreset,
) -> Result<ConversionResult, String> {
    let Some(ffmpeg_bin) = state.tools.resolve_ffmpeg() else {
        return Err(
            "FFmpeg is required for media conversion. Repair tools in Settings.".to_string(),
        );
    };
    let ffprobe_bin = state.tools.resolve_ffprobe();
    let adv = load_advanced_settings(state.manager.db()).map_err(|e| e.to_string())?;
    let src = PathBuf::from(&source_path);
    let out_dir = dest_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| src.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| state.manager.default_save_dir());

    let res = run_ffmpeg_conversion(
        &ffmpeg_bin,
        ffprobe_bin.as_deref(),
        &src,
        &out_dir,
        preset,
        adv.audio_bitrate_kbps,
    )
    .await?;

    state.manager.logger().record(
        "INFO",
        "converter",
        None,
        &format!("Converted '{}' -> '{}'", src.display(), res.output_path),
    );
    Ok(res)
}

#[tauri::command]
pub async fn hide_to_tray(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    Ok(())
}

#[tauri::command]
pub async fn show_main_window(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    Ok(())
}

#[tauri::command]
pub async fn quit_app_cleanly(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.exiting.store(true, Ordering::SeqCst);
    state.manager.shutdown();
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn pause_and_quit(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.exiting.store(true, Ordering::SeqCst);
    let _ = state.manager.pause_all();
    state.manager.shutdown();
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn cancel_auto_shutdown(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.manager.cancel_auto_shutdown();
    let _ = app.emit("grabber://auto-exit-cancelled", ());
    Ok(())
}

#[tauri::command]
pub async fn confirm_auto_exit_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if !state.manager.can_auto_shutdown_now() {
        return Err(
            "Cannot exit automatically while queued, scheduled, or active tasks remain."
                .to_string(),
        );
    }
    state.exiting.store(true, Ordering::SeqCst);
    state.manager.shutdown();
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn preview_v2_import_cmd(
    state: State<'_, AppState>,
    v2_dir: Option<String>,
) -> Result<V2ImportPreview, String> {
    let custom = v2_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    Ok(preview_v2_import(state.manager.db(), custom.as_deref()))
}

#[tauri::command]
pub async fn execute_v2_import_cmd(
    state: State<'_, AppState>,
    req: V2ImportRequest,
) -> Result<V2ImportResult, String> {
    let temp_root = state.app_data_dir.join("temp");
    let res = execute_v2_import(
        state.manager.db(),
        &temp_root,
        &state.manager.default_save_dir(),
        &req,
    )?;
    if res.settings_imported {
        if let Ok(adv) = load_advanced_settings(state.manager.db()) {
            let _ = state.executor.update_runtime(adv.clone());
            state.manager.apply_advanced_settings(&adv);
        }
    }
    state.manager.logger().record(
        "INFO",
        "migration",
        None,
        &format!(
            "V2 import complete (settings={}, history={}, queue={})",
            res.settings_imported, res.history_imported, res.queue_imported
        ),
    );
    Ok(res)
}
