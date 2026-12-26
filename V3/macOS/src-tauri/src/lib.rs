pub mod commands;
pub mod core;
pub mod db;
pub mod engines;
pub mod platform;

use crate::commands::{
    bulk_cancel_tasks, bulk_pause_tasks, bulk_resume_tasks, bulk_retry_tasks, cancel_auto_shutdown,
    cancel_task, check_db_integrity, check_existing_url_duplicates, clear_auth_config,
    clear_history, clear_proxy_credentials_cmd, confirm_auto_exit_now, create_db_backup,
    discard_removed_tasks_permanently, download_again, execute_v2_import_cmd,
    export_diagnostics_bundle, export_settings_bundle, extract_urls_from_drop,
    get_advanced_settings, get_auth_status, get_core_status, get_diagnostic_logs,
    get_disk_space_info, get_latest_undoable_batch, get_playlist_groups, get_settings,
    get_tool_versions, get_tools_status, hide_completed_from_queue, hide_to_tray,
    import_cookie_file, import_settings_bundle, install_or_repair_tools, list_recently_removed,
    list_tasks, locate_missing_file, move_tasks_to_edge, open_task_file, pause_all_tasks,
    pause_and_quit, pause_task, preview_keep_first_only, preview_remove_duplicates,
    preview_v2_import_cmd, quit_app_cleanly, read_clipboard_link, read_clipboard_links,
    refresh_history_files, remove_interrupted_tasks, remove_tasks_batch, reorder_queue_tasks,
    reset_advanced_settings, restore_db_from_backup, restore_removed_tasks, resume_all_tasks,
    resume_task, retry_task, rollback_ytdlp, run_media_conversion, run_tools_bootstrap,
    save_advanced_settings_cmd, save_proxy_credentials_cmd, save_settings, set_tasks_priority,
    set_tasks_schedule, show_main_window, show_task_in_folder, start_ready_tasks, submit_link,
    submit_links, test_network_connection, undo_removed_batch, update_ytdlp, AppState,
};
use crate::core::credentials::DEFAULT_PROXY_CRED_TARGET;
use crate::core::state_machine::TaskState;
use crate::core::task_manager::{CoreEvent, EventSink, TaskManager, TaskManagerConfig};
use crate::db::repository::{load_advanced_settings, load_simple_settings};
use crate::db::Database;
use crate::engines::tools_mgr::ToolsManager;
use crate::engines::{EngineRuntimeConfig, RealDownloadExecutor};
#[cfg(target_os = "macos")]
use crate::platform::mac_integration::show_macos_notification;
use crate::platform::mac_integration::{DesktopNoticeKind, NotificationRateLimiter};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
#[cfg(target_os = "macos")]
use tauri::menu::{PredefinedMenuItem, SubmenuBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};

struct TauriEventSink {
    app: AppHandle,
    notifier: NotificationRateLimiter,
    tray_status_item: Arc<OnceLock<tauri::menu::MenuItem<tauri::Wry>>>,
}

impl TauriEventSink {
    fn dispatch_notification(&self, kind: DesktopNoticeKind, title: &str, body: &str) {
        let Some(state) = self.app.try_state::<AppState>() else {
            return;
        };
        let fallback = state.manager.default_save_dir().display().to_string();
        let Ok(settings) = load_simple_settings(state.manager.db(), &fallback) else {
            return;
        };
        if !self.notifier.should_send(
            kind,
            settings.notify_on_complete,
            settings.notify_on_failure,
            settings.notify_on_queue_complete,
        ) {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            show_macos_notification(title, body);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (title, body);
    }

    fn refresh_tray_status(&self) {
        let Some(state) = self.app.try_state::<AppState>() else {
            return;
        };
        let active = state
            .manager
            .list_tasks(false)
            .map(|list| {
                list.iter()
                    .filter(|t| {
                        matches!(
                            t.state,
                            TaskState::Queued
                                | TaskState::Downloading
                                | TaskState::Processing
                                | TaskState::Retrying
                        )
                    })
                    .count()
            })
            .unwrap_or(0);
        let text = if active > 0 {
            format!("Active downloads: {active}")
        } else {
            "Grabber — Idle".to_string()
        };
        if let Some(item) = self.tray_status_item.get() {
            let _ = item.set_text(&text);
        }
        if let Some(tray) = self.app.tray_by_id("main-tray") {
            let _ = tray.set_tooltip(Some(&text));
        }
    }
}

impl EventSink for TauriEventSink {
    fn emit(&self, event: CoreEvent) {
        match &event {
            CoreEvent::TaskStateChanged { task } => {
                if task.state == TaskState::Completed {
                    self.dispatch_notification(
                        DesktopNoticeKind::DownloadCompleted,
                        "Download completed",
                        &task.title,
                    );
                } else if task.state == TaskState::Failed && !task.is_retryable {
                    self.dispatch_notification(
                        DesktopNoticeKind::DownloadFailed,
                        "Download needs attention",
                        task.error_message.as_deref().unwrap_or(&task.title),
                    );
                }
                self.refresh_tray_status();
            }
            CoreEvent::QueueBatchChanged { .. } | CoreEvent::PlaylistExpanded { .. } => {
                self.refresh_tray_status();
            }
            CoreEvent::QueueFinished {
                completed_count,
                failed_count,
                shutdown_when_done,
            } => {
                if *shutdown_when_done {
                    if let Some(st) = self.app.try_state::<AppState>() {
                        if let Some(epoch) = st.manager.arm_auto_shutdown_epoch() {
                            self.dispatch_notification(
                                DesktopNoticeKind::QueueCompleted,
                                "Queue finished — exiting in 10s",
                                &format!(
                                    "{completed_count} completed · {failed_count} problems. Open Grabber and click Stay Open to cancel."
                                ),
                            );
                            let app_h = self.app.clone();
                            let cc = *completed_count;
                            let fc = *failed_count;
                            let _ = app_h.emit(
                                "grabber://auto-exit-countdown",
                                serde_json::json!({
                                    "epoch": epoch,
                                    "seconds": 10u64,
                                    "completed_count": cc,
                                    "failed_count": fc,
                                }),
                            );
                            tauri::async_runtime::spawn(async move {
                                for rem in (1..=10u64).rev() {
                                    tokio::time::sleep(Duration::from_secs(1)).await;
                                    let Some(st) = app_h.try_state::<AppState>() else {
                                        return;
                                    };
                                    if !st.manager.is_auto_shutdown_epoch_valid(epoch) {
                                        let _ = app_h.emit("grabber://auto-exit-cancelled", ());
                                        return;
                                    }
                                    if rem > 1 {
                                        let _ = app_h.emit(
                                            "grabber://auto-exit-countdown",
                                            serde_json::json!({
                                                "epoch": epoch,
                                                "seconds": rem - 1,
                                                "completed_count": cc,
                                                "failed_count": fc,
                                            }),
                                        );
                                    }
                                }
                                if let Some(st) = app_h.try_state::<AppState>() {
                                    if st.manager.is_auto_shutdown_epoch_valid(epoch) {
                                        st.exiting.store(true, Ordering::SeqCst);
                                        st.manager.shutdown();
                                        app_h.exit(0);
                                    } else {
                                        let _ = app_h.emit("grabber://auto-exit-cancelled", ());
                                    }
                                }
                            });
                            self.refresh_tray_status();
                            let _ = self.app.emit("grabber://core-event", event);
                            return;
                        }
                    }
                }
                self.dispatch_notification(
                    DesktopNoticeKind::QueueCompleted,
                    "Queue finished",
                    &format!("{completed_count} completed · {failed_count} problems"),
                );
                self.refresh_tray_status();
            }
            _ => {}
        }
        let _ = self.app.emit("grabber://core-event", event);
    }
}

fn resolve_default_download_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .download_dir()
        .or_else(|_| app.path().video_dir())
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("Grabber")
}

fn restore_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let launched_minimized_arg = std::env::args().any(|a| a == "--minimized");

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            restore_main_window(app);
        }))
        .setup(move |app| {
            let app_data_dir = app.path().app_data_dir()?;

            let temp_root = app_data_dir.join("temp");
            let tools_dir = app_data_dir.join("tools");
            let secrets_dir = app_data_dir.join("secrets");
            let save_dir = resolve_default_download_dir(app.handle());

            let db = Database::open_or_recover(&app_data_dir)
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            let simple_settings =
                load_simple_settings(&db, &save_dir.display().to_string()).unwrap_or_default();
            let adv_settings = load_advanced_settings(&db).unwrap_or_default();

            let tray_status_cell = Arc::new(OnceLock::new());
            let sink = Arc::new(TauriEventSink {
                app: app.handle().clone(),
                notifier: NotificationRateLimiter::new(Duration::from_secs(3)),
                tray_status_item: Arc::clone(&tray_status_cell),
            });
            let shared_tool_mutating = Arc::new(AtomicBool::new(false));
            let init_tools = ToolsManager::new(tools_dir.clone(), Arc::new(AtomicUsize::new(0)))
                .with_mutation_flag(Arc::clone(&shared_tool_mutating));
            let executor = Arc::new(
                RealDownloadExecutor::new_with_runtime(
                    init_tools,
                    EngineRuntimeConfig {
                        advanced: adv_settings,
                        secrets_dir,
                        proxy_cred_target: DEFAULT_PROXY_CRED_TARGET.to_string(),
                    },
                )
                .map_err(|e| std::io::Error::other(e.to_string()))?
                .with_database(db.clone()),
            );
            let config = TaskManagerConfig::new(temp_root, save_dir)
                .with_tools_mutation_flag(Arc::clone(&shared_tool_mutating));

            let manager = TaskManager::new(
                db,
                sink,
                Arc::clone(&executor) as Arc<dyn crate::core::task_manager::TaskExecutor>,
                config,
            )
            .map_err(|e| std::io::Error::other(e.to_string()))?;
            let tools = ToolsManager::new(tools_dir, manager.active_job_counter())
                .with_mutation_flag(shared_tool_mutating);
            let _ = manager.purge_expired_removals();
            manager.start_scheduler();

            let tools_installing = Arc::new(AtomicBool::new(false));
            let init_status = tools.status();
            if !init_status.ytdlp_present
                || !init_status.ffmpeg_present
                || !init_status.ffprobe_present
            {
                let bg_app = app.handle().clone();
                let bg_tools = tools.clone();
                let bg_flag = Arc::clone(&tools_installing);
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = run_tools_bootstrap(bg_app, bg_tools, bg_flag).await {
                        tracing::warn!(error = %e, "Background download tool bootstrap did not complete");
                    }
                });
            }

            let exiting = Arc::new(AtomicBool::new(false));
            app.manage(AppState {
                manager,
                executor,
                tools,
                tools_installing,
                exiting: Arc::clone(&exiting),
                app_data_dir,
            });

            // Configure native macOS menu bar extra (status item) & menu
            let status_item = MenuItemBuilder::with_id("tray_status", "Grabber — Idle")
                .enabled(false)
                .build(app)?;
            let _ = tray_status_cell.set(status_item.clone());
            let open_item = MenuItemBuilder::with_id("tray_open", "Open Grabber").build(app)?;
            let hide_item = MenuItemBuilder::with_id("tray_hide", "Hide window").build(app)?;
            let pause_item = MenuItemBuilder::with_id("tray_pause", "Pause all").build(app)?;
            let resume_item = MenuItemBuilder::with_id("tray_resume", "Resume all").build(app)?;
            let quit_label = if cfg!(target_os = "macos") {
                "Quit Grabber"
            } else {
                "Exit Grabber"
            };
            let quit_item = MenuItemBuilder::with_id("tray_quit", quit_label).build(app)?;

            let tray_menu = MenuBuilder::new(app)
                .item(&status_item)
                .separator()
                .item(&open_item)
                .item(&hide_item)
                .separator()
                .item(&pause_item)
                .item(&resume_item)
                .separator()
                .item(&quit_item)
                .build()?;

            let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                .menu(&tray_menu)
                .tooltip("Grabber — Idle")
                .show_menu_on_left_click(false)
                .on_menu_event(|app_h, ev| match ev.id().as_ref() {
                    "tray_open" => restore_main_window(app_h),
                    "tray_hide" => {
                        if let Some(w) = app_h.get_webview_window("main") {
                            let _ = w.hide();
                        }
                    }
                    "tray_pause" => {
                        if let Some(st) = app_h.try_state::<AppState>() {
                            let _ = st.manager.pause_all();
                        }
                    }
                    "tray_resume" => {
                        if let Some(st) = app_h.try_state::<AppState>() {
                            let _ = st.manager.resume_all();
                        }
                    }
                    "tray_quit" => {
                        if let Some(st) = app_h.try_state::<AppState>() {
                            st.exiting.store(true, Ordering::SeqCst);
                            st.manager.shutdown();
                        }
                        app_h.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = ev
                    {
                        restore_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _tray = tray_builder.build(app)?;

            #[cfg(target_os = "macos")]
            {
                let app_sub = SubmenuBuilder::new(app, "Grabber")
                    .item(&PredefinedMenuItem::about(app, None, None)?)
                    .separator()
                    .item(&PredefinedMenuItem::hide(app, None)?)
                    .item(&PredefinedMenuItem::hide_others(app, None)?)
                    .item(&PredefinedMenuItem::show_all(app, None)?)
                    .separator()
                    .item(&PredefinedMenuItem::quit(app, None)?)
                    .build()?;

                let edit_sub = SubmenuBuilder::new(app, "Edit")
                    .item(&PredefinedMenuItem::undo(app, None)?)
                    .item(&PredefinedMenuItem::redo(app, None)?)
                    .separator()
                    .item(&PredefinedMenuItem::cut(app, None)?)
                    .item(&PredefinedMenuItem::copy(app, None)?)
                    .item(&PredefinedMenuItem::paste(app, None)?)
                    .item(&PredefinedMenuItem::select_all(app, None)?)
                    .build()?;

                let window_sub = SubmenuBuilder::new(app, "Window")
                    .item(&PredefinedMenuItem::minimize(app, None)?)
                    .item(&PredefinedMenuItem::maximize(app, None)?)
                    .item(&PredefinedMenuItem::close_window(app, None)?)
                    .build()?;

                let app_menu = MenuBuilder::new(app)
                    .item(&app_sub)
                    .item(&edit_sub)
                    .item(&window_sub)
                    .build()?;
                app.set_menu(app_menu)?;
            }

            if launched_minimized_arg || simple_settings.start_minimized_to_tray {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                let app_h = window.app_handle();
                if let Some(st) = app_h.try_state::<AppState>() {
                    if st.exiting.load(Ordering::SeqCst) {
                        return;
                    }
                    let fallback = st.manager.default_save_dir().display().to_string();
                    let settings =
                        load_simple_settings(st.manager.db(), &fallback).unwrap_or_default();
                    let active_count = st
                        .manager
                        .list_tasks(false)
                        .map(|list| {
                            list.iter()
                                .filter(|t| {
                                    matches!(
                                        t.state,
                                        TaskState::Downloading
                                            | TaskState::Processing
                                            | TaskState::Retrying
                                    )
                                })
                                .count()
                        })
                        .unwrap_or(0);

                    if settings.close_behavior == "tray" {
                        api.prevent_close();
                        let _ = window.hide();
                    } else if active_count > 0 && settings.confirm_before_exit {
                        api.prevent_close();
                        let _ = app_h.emit("grabber://confirm-exit", active_count);
                    }
                }
            }
            WindowEvent::Resized(_) => {
                let app_h = window.app_handle();
                if window.is_minimized().unwrap_or(false) {
                    if let Some(st) = app_h.try_state::<AppState>() {
                        let fallback = st.manager.default_save_dir().display().to_string();
                        let settings =
                            load_simple_settings(st.manager.db(), &fallback).unwrap_or_default();
                        if settings.minimize_to_tray {
                            let _ = window.hide();
                        }
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_core_status,
            list_tasks,
            get_playlist_groups,
            submit_link,
            submit_links,
            start_ready_tasks,
            pause_task,
            pause_all_tasks,
            resume_task,
            resume_all_tasks,
            cancel_task,
            retry_task,
            remove_tasks_batch,
            remove_interrupted_tasks,
            undo_removed_batch,
            check_db_integrity,
            create_db_backup,
            get_tools_status,
            install_or_repair_tools,
            update_ytdlp,
            rollback_ytdlp,
            get_settings,
            save_settings,
            get_disk_space_info,
            read_clipboard_link,
            read_clipboard_links,
            extract_urls_from_drop,
            open_task_file,
            show_task_in_folder,
            download_again,
            clear_history,
            refresh_history_files,
            locate_missing_file,
            preview_keep_first_only,
            preview_remove_duplicates,
            check_existing_url_duplicates,
            get_latest_undoable_batch,
            list_recently_removed,
            restore_removed_tasks,
            discard_removed_tasks_permanently,
            reorder_queue_tasks,
            move_tasks_to_edge,
            set_tasks_priority,
            set_tasks_schedule,
            hide_completed_from_queue,
            bulk_pause_tasks,
            bulk_resume_tasks,
            bulk_cancel_tasks,
            bulk_retry_tasks,
            get_advanced_settings,
            save_advanced_settings_cmd,
            reset_advanced_settings,
            get_auth_status,
            import_cookie_file,
            clear_auth_config,
            save_proxy_credentials_cmd,
            clear_proxy_credentials_cmd,
            test_network_connection,
            get_tool_versions,
            get_diagnostic_logs,
            export_diagnostics_bundle,
            export_settings_bundle,
            import_settings_bundle,
            restore_db_from_backup,
            run_media_conversion,
            hide_to_tray,
            show_main_window,
            quit_app_cleanly,
            pause_and_quit,
            cancel_auto_shutdown,
            confirm_auto_exit_now,
            preview_v2_import_cmd,
            execute_v2_import_cmd,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Grabber V3");

    app.run(|app_handle, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows,
            ..
        } => {
            if !has_visible_windows {
                restore_main_window(app_handle);
            }
        }
        RunEvent::Exit => {
            if let Some(state) = app_handle.try_state::<AppState>() {
                state.manager.shutdown();
            }
        }
        _ => {}
    });
}
