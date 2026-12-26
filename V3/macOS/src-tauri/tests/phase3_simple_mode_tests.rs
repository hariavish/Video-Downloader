use grabber_v3_lib::core::scheduler::SchedulerLimits;
use grabber_v3_lib::core::state_machine::TaskState;
use grabber_v3_lib::core::task_manager::{
    BoxFuture, CoreEvent, EventSink, ExecutionContext, ExecutionOutcome, StartReadyItem,
    SubmitLinkSpec, TaskExecutor, TaskManager, TaskManagerConfig,
};
use grabber_v3_lib::core::watchdog::WatchdogConfig;
use grabber_v3_lib::db::repository::{
    self, load_simple_settings, resolve_preferred_video_quality, save_simple_settings, EngineKind,
    LinkMetadata, NewTaskParams, OutputKind, PlaylistEntryMeta, QualityOptionMeta, SimpleSettings,
    TaskRecord,
};
use grabber_v3_lib::db::Database;
use grabber_v3_lib::engines::tools_mgr::{ToolsManager, FFMPEG_BINARY_NAME, YTDLP_BINARY_NAME};
use grabber_v3_lib::engines::ytdlp::{
    build_format_sort, build_ytdlp_check_args, build_ytdlp_download_args, parse_ytdlp_check_json,
    YtdlpDownloadParams,
};
use grabber_v3_lib::engines::RealDownloadExecutor;
use grabber_v3_lib::platform::{
    extract_valid_urls_from_text, get_disk_space, open_media_file, show_in_folder, PlatformError,
};
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

struct RecordingSink {
    events: Mutex<Vec<CoreEvent>>,
}

impl RecordingSink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            events: Mutex::new(Vec::new()),
        })
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: CoreEvent) {
        self.events.lock().unwrap().push(event);
    }
}

struct PlaylistMockExecutor {
    playlist_extractions: AtomicUsize,
}

impl PlaylistMockExecutor {
    fn new() -> Self {
        Self {
            playlist_extractions: AtomicUsize::new(0),
        }
    }
}

impl TaskExecutor for PlaylistMockExecutor {
    fn check_link<'a>(
        &'a self,
        _ctx: ExecutionContext,
        task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move {
            if task.url.contains("playlist?list=PL_A") || task.url.contains("playlist?list=PL123") {
                self.playlist_extractions
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let entries = if task.url.contains("PL_A") {
                    vec![
                        PlaylistEntryMeta {
                            index: 1,
                            id: "pa1".into(),
                            url: "https://www.youtube.com/watch?v=pa1_4k".into(),
                            title: "Playlist A - Clip 1 (4K)".into(),
                            duration_secs: Some(60),
                            uploader: Some("Author A".into()),
                            thumbnail_url: Some(
                                "https://i.ytimg.com/vi/pa1_4k/hqdefault.jpg".into(),
                            ),
                            unavailable: false,
                        },
                        PlaylistEntryMeta {
                            index: 2,
                            id: "pa2".into(),
                            url: "https://www.youtube.com/watch?v=pa2_1080".into(),
                            title: "Playlist A - Clip 2 (1080p)".into(),
                            duration_secs: Some(90),
                            uploader: Some("Author A".into()),
                            thumbnail_url: Some(
                                "https://i.ytimg.com/vi/pa2_1080/hqdefault.jpg".into(),
                            ),
                            unavailable: false,
                        },
                        PlaylistEntryMeta {
                            index: 3,
                            id: "pa3".into(),
                            url: "https://www.youtube.com/watch?v=pa3_720".into(),
                            title: "Playlist A - Clip 3 (720p)".into(),
                            duration_secs: Some(120),
                            uploader: Some("Author A".into()),
                            thumbnail_url: Some(
                                "https://i.ytimg.com/vi/pa3_720/hqdefault.jpg".into(),
                            ),
                            unavailable: false,
                        },
                    ]
                } else {
                    vec![
                        PlaylistEntryMeta {
                            index: 1,
                            id: "vid1".into(),
                            url: "https://www.youtube.com/watch?v=vid1".into(),
                            title: "Lesson 1".into(),
                            duration_secs: Some(120),
                            uploader: Some("Teacher".into()),
                            thumbnail_url: None,
                            unavailable: false,
                        },
                        PlaylistEntryMeta {
                            index: 2,
                            id: "vid2".into(),
                            url: String::new(),
                            title: "[Private video]".into(),
                            duration_secs: None,
                            uploader: None,
                            thumbnail_url: None,
                            unavailable: true,
                        },
                        PlaylistEntryMeta {
                            index: 3,
                            id: "vid3".into(),
                            url: "https://www.youtube.com/watch?v=vid3".into(),
                            title: "Lesson 3".into(),
                            duration_secs: Some(240),
                            uploader: Some("Teacher".into()),
                            thumbnail_url: None,
                            unavailable: false,
                        },
                    ]
                };
                let title = if task.url.contains("PL_A") {
                    "Playlist Alpha"
                } else {
                    "Course Series"
                };
                let meta = LinkMetadata {
                    is_playlist: true,
                    playlist_title: Some(title.into()),
                    is_combined_video_playlist: false,
                    entries,
                    quality_options: Vec::new(),
                    available_heights: Vec::new(),
                    unavailable_qualities: Vec::new(),
                    subtitles_available: false,
                    platform: "youtube".into(),
                    canonical_video_id: String::new(),
                    playlist_id: task.url,
                    ..LinkMetadata::default()
                };
                return ExecutionOutcome::CheckedReady {
                    title: Some(title.into()),
                    uploader: Some("Teacher".into()),
                    thumbnail_url: None,
                    duration_secs: None,
                    metadata_json: serde_json::to_string(&meta).ok(),
                };
            }

            if task.url.contains("playlist?list=PL_B") {
                self.playlist_extractions
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let meta = LinkMetadata {
                    is_playlist: true,
                    playlist_title: Some("Playlist Beta".into()),
                    is_combined_video_playlist: false,
                    entries: vec![
                        PlaylistEntryMeta {
                            index: 1,
                            id: "pb1".into(),
                            url: "https://www.youtube.com/watch?v=pb1_1080".into(),
                            title: "Playlist B - Intro".into(),
                            duration_secs: Some(45),
                            uploader: Some("Author B".into()),
                            thumbnail_url: None,
                            unavailable: false,
                        },
                        PlaylistEntryMeta {
                            index: 2,
                            id: "pb2".into(),
                            url: "https://www.youtube.com/watch?v=pb2_1080".into(),
                            title: "Playlist B - Outro".into(),
                            duration_secs: Some(50),
                            uploader: Some("Author B".into()),
                            thumbnail_url: None,
                            unavailable: false,
                        },
                    ],
                    platform: "youtube".into(),
                    playlist_id: task.url,
                    ..LinkMetadata::default()
                };
                return ExecutionOutcome::CheckedReady {
                    title: Some("Playlist Beta".into()),
                    uploader: Some("Author B".into()),
                    thumbnail_url: None,
                    duration_secs: None,
                    metadata_json: serde_json::to_string(&meta).ok(),
                };
            }

            let (heights, title) = if task.url.contains("pa1_4k") {
                (vec![2160, 1440, 1080, 720, 480], "Playlist A - Clip 1 (4K)")
            } else if task.url.contains("pa3_720") {
                (vec![720, 480, 360], "Playlist A - Clip 3 (720p)")
            } else {
                (vec![1080, 720, 480], task.title.as_str())
            };

            let q_opts = heights
                .iter()
                .map(|&h| QualityOptionMeta {
                    id: format!("{h}p"),
                    label: format!("{h}p"),
                    height: Some(h),
                    output_kind: OutputKind::Video,
                    estimate_bytes: Some((h as i64) * 50_000),
                    format_ext: "mp4".into(),
                    estimates_by_ext: BTreeMap::new(),
                })
                .collect();

            let meta = LinkMetadata {
                is_playlist: false,
                available_heights: heights,
                quality_options: q_opts,
                subtitles_available: true,
                platform: "youtube".into(),
                ..LinkMetadata::default()
            };
            ExecutionOutcome::CheckedReady {
                title: Some(title.to_string()),
                uploader: Some("Channel".into()),
                thumbnail_url: Some("https://i.ytimg.com/vi/thumb/hqdefault.jpg".into()),
                duration_secs: Some(120),
                metadata_json: serde_json::to_string(&meta).ok(),
            }
        })
    }

    fn run_download<'a>(
        &'a self,
        _ctx: ExecutionContext,
        _task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(250)).await;
            ExecutionOutcome::Paused
        })
    }
}

#[test]
fn simple_settings_persist_across_reopen() {
    let dir = TempDir::new().unwrap();
    let appdata = dir.path().join("appdata");
    let db = Database::open_or_recover(&appdata).unwrap();

    let defaults = load_simple_settings(&db, r"C:\Users\Test\Videos\Grabber").unwrap();
    assert_eq!(defaults.ui_mode, "simple");
    assert!(defaults.ask_quality_each_time);
    assert_eq!(defaults.theme, "system");
    assert_eq!(defaults.accent_color, "blue");

    let custom = SimpleSettings {
        default_save_dir: r"D:\Media\Grabber".into(),
        default_output_kind: OutputKind::Audio,
        default_quality: "720p".into(),
        ask_quality_each_time: false,
        offer_clipboard_links: true,
        notify_on_complete: false,
        close_behavior: "exit".into(),
        theme: "dark".into(),
        accent_color: "teal".into(),
        list_density: "compact".into(),
        reduce_motion: "on".into(),
        ui_mode: "advanced".into(),
        ..SimpleSettings::default()
    };
    save_simple_settings(&db, &custom).unwrap();
    drop(db);

    let db2 = Database::open_or_recover(&appdata).unwrap();
    let reloaded = load_simple_settings(&db2, r"C:\Fallback").unwrap();
    assert_eq!(reloaded.default_save_dir, r"D:\Media\Grabber");
    assert_eq!(reloaded.default_output_kind, OutputKind::Audio);
    assert!(!reloaded.ask_quality_each_time);
    assert_eq!(reloaded.theme, "dark");
    assert_eq!(reloaded.accent_color, "teal");
    assert_eq!(reloaded.list_density, "compact");
    assert_eq!(reloaded.reduce_motion, "on");
    assert_eq!(reloaded.ui_mode, "advanced");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn submit_and_start_ready_playlist_expands_only_available_entries() {
    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink = RecordingSink::new();
    let cfg = TaskManagerConfig {
        temp_root: dir.path().join("temp"),
        default_save_dir: dir.path().join("downloads"),
        scheduler: SchedulerLimits {
            max_concurrent_checks: 2,
            max_concurrent_downloads: 0, // hold queued items for inspection
        },
        watchdog: WatchdogConfig::default(),
        progress_emit_interval: Duration::from_millis(200),
        tools_mutating: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let exec = Arc::new(PlaylistMockExecutor::new());
    let mgr = TaskManager::new(db, sink, Arc::clone(&exec) as Arc<dyn TaskExecutor>, cfg).unwrap();

    let submitted = mgr
        .submit_links(
            &[SubmitLinkSpec {
                raw_url: "https://www.youtube.com/playlist?list=PL123".into(),
                canonical_url: "https://www.youtube.com/playlist?list=PL123".into(),
                media_key: "https://www.youtube.com/playlist?list=PL123".into(),
                engine: EngineKind::Ytdlp,
                output_kind: OutputKind::Video,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: None,
                save_subtitles: true,
            }],
            false,
        )
        .unwrap();
    assert_eq!(submitted.len(), 1);
    let container_id = submitted[0].id.clone();

    mgr.pump_once();
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(mgr.get_task(&container_id).is_err());

    mgr.pump_once();
    tokio::time::sleep(Duration::from_millis(120)).await;

    let all = mgr.list_tasks(false).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].title, "Lesson 1");
    assert_eq!(all[0].playlist_index, Some(1));
    assert_eq!(all[0].state, TaskState::Ready);
    assert_eq!(all[1].title, "[Private video]");
    assert_eq!(all[1].playlist_index, Some(2));
    assert_eq!(all[1].state, TaskState::Failed);
    assert!(
        mgr.retry_task(&all[1].id).is_err(),
        "permanently unavailable entry must not retry playlist"
    );
    assert_eq!(all[2].title, "Lesson 3");
    assert_eq!(all[2].playlist_index, Some(3));
    assert_eq!(all[2].state, TaskState::Ready);
    assert!(all[0].playlist_group_id.is_some());
    assert_eq!(all[0].playlist_group_id, all[2].playlist_group_id);
    assert_eq!(
        exec.playlist_extractions
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );

    let queued = mgr
        .start_ready_tasks(&[
            StartReadyItem {
                task_id: all[0].id.clone(),
                output_kind: OutputKind::Video,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: None,
                save_subtitles: true,
                single_video_only: None,
                allow_fallback: true,
            },
            StartReadyItem {
                task_id: all[2].id.clone(),
                output_kind: OutputKind::Video,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: None,
                save_subtitles: true,
                single_video_only: None,
                allow_fallback: true,
            },
        ])
        .unwrap();

    assert_eq!(queued.len(), 2);
    assert_eq!(queued[0].playlist_index, Some(1));
    assert_eq!(queued[1].playlist_index, Some(3));
    assert_eq!(queued[0].playlist_group_id, queued[1].playlist_group_id);
    assert!(queued[0].save_subtitles);
    assert_ne!(queued[0].id, queued[1].id);
    assert_ne!(queued[0].temp_dir, queued[1].temp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playlist_entries_editable_mixed_resolutions_order_and_second_playlist_append() {
    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink = RecordingSink::new();
    let exec = Arc::new(PlaylistMockExecutor::new());
    let cfg = TaskManagerConfig {
        temp_root: dir.path().join("temp"),
        default_save_dir: dir.path().join("downloads"),
        scheduler: SchedulerLimits {
            max_concurrent_checks: 4,
            max_concurrent_downloads: 0,
        },
        watchdog: WatchdogConfig::default(),
        progress_emit_interval: Duration::from_millis(200),
        tools_mutating: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let mgr = TaskManager::new(db, sink, Arc::clone(&exec) as Arc<dyn TaskExecutor>, cfg).unwrap();

    mgr.submit_links(
        &[SubmitLinkSpec {
            raw_url: "https://www.youtube.com/playlist?list=PL_A".into(),
            canonical_url: "https://www.youtube.com/playlist?list=PL_A".into(),
            media_key: "yt:PL_A".into(),
            engine: EngineKind::Ytdlp,
            output_kind: OutputKind::Video,
            quality: "2160p".into(),
            format_ext: "mp4".into(),
            save_dir: None,
            save_subtitles: false,
        }],
        false,
    )
    .unwrap();

    for _ in 0..4 {
        mgr.pump_once();
        tokio::time::sleep(Duration::from_millis(60)).await;
    }

    let list_a = mgr.list_tasks(false).unwrap();
    assert_eq!(list_a.len(), 3);
    assert!(list_a.iter().all(|t| t.state == TaskState::Ready));
    assert_eq!(
        list_a.iter().map(|t| t.playlist_index).collect::<Vec<_>>(),
        vec![Some(1), Some(2), Some(3)]
    );

    let r1 = resolve_preferred_video_quality(
        "2160p",
        &serde_json::from_str::<LinkMetadata>(list_a[0].metadata_json.as_deref().unwrap())
            .unwrap()
            .available_heights,
        true,
    )
    .unwrap();
    let r2 = resolve_preferred_video_quality(
        "2160p",
        &serde_json::from_str::<LinkMetadata>(list_a[1].metadata_json.as_deref().unwrap())
            .unwrap()
            .available_heights,
        true,
    )
    .unwrap();
    let r3 = resolve_preferred_video_quality(
        "2160p",
        &serde_json::from_str::<LinkMetadata>(list_a[2].metadata_json.as_deref().unwrap())
            .unwrap()
            .available_heights,
        true,
    )
    .unwrap();
    assert_eq!(r1, ("2160p".to_string(), false));
    assert_eq!(r2, ("1080p".to_string(), true));
    assert_eq!(r3, ("720p".to_string(), true));

    mgr.cancel_task(&list_a[1].id).unwrap();
    assert_eq!(mgr.get_task(&list_a[0].id).unwrap().state, TaskState::Ready);
    assert_eq!(mgr.get_task(&list_a[2].id).unwrap().state, TaskState::Ready);

    mgr.submit_links(
        &[SubmitLinkSpec {
            raw_url: "https://www.youtube.com/playlist?list=PL_B".into(),
            canonical_url: "https://www.youtube.com/playlist?list=PL_B".into(),
            media_key: "yt:PL_B".into(),
            engine: EngineKind::Ytdlp,
            output_kind: OutputKind::Video,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: None,
            save_subtitles: false,
        }],
        false,
    )
    .unwrap();

    for _ in 0..4 {
        mgr.pump_once();
        tokio::time::sleep(Duration::from_millis(60)).await;
    }

    let combined = mgr.list_tasks(false).unwrap();
    let ready_titles: Vec<&str> = combined
        .iter()
        .filter(|t| t.state == TaskState::Ready)
        .map(|t| t.title.as_str())
        .collect();
    assert_eq!(
        ready_titles,
        vec![
            "Playlist A - Clip 1 (4K)",
            "Playlist A - Clip 3 (720p)",
            "Playlist B - Intro",
            "Playlist B - Outro",
        ]
    );
    assert_eq!(repository::list_playlist_groups(mgr.db()).unwrap().len(), 2);
    assert_eq!(
        exec.playlist_extractions
            .load(std::sync::atomic::Ordering::SeqCst),
        2
    );

    let ready_rows: Vec<TaskRecord> = combined
        .into_iter()
        .filter(|t| t.state == TaskState::Ready)
        .collect();
    let custom_dir = dir.path().join("custom_music").display().to_string();
    let started = mgr
        .start_ready_tasks(&[
            StartReadyItem {
                task_id: ready_rows[0].id.clone(),
                output_kind: OutputKind::Video,
                quality: "480p".into(),
                format_ext: "mkv".into(),
                save_dir: None,
                save_subtitles: true,
                single_video_only: None,
                allow_fallback: true,
            },
            StartReadyItem {
                task_id: ready_rows[3].id.clone(),
                output_kind: OutputKind::Audio,
                quality: "best".into(),
                format_ext: "mp3".into(),
                save_dir: Some(custom_dir.clone()),
                save_subtitles: false,
                single_video_only: None,
                allow_fallback: true,
            },
        ])
        .unwrap();

    assert_eq!(started.len(), 2);
    assert_eq!(started[0].quality, "480p");
    assert_eq!(started[0].format_ext, "mkv");
    assert_eq!(started[0].playlist_index, Some(1));
    assert_eq!(started[1].output_kind, OutputKind::Audio);
    assert_eq!(started[1].format_ext, "mp3");
    assert_eq!(started[1].save_dir, custom_dir);
    assert_eq!(started[1].playlist_index, Some(2));
    assert_eq!(
        mgr.get_task(&ready_rows[1].id).unwrap().state,
        TaskState::Ready
    );
    assert_eq!(
        mgr.get_task(&ready_rows[2].id).unwrap().state,
        TaskState::Ready
    );
}

#[test]
fn clear_history_never_deletes_media_files_and_download_again_preserves_original() {
    let dir = TempDir::new().unwrap();
    let downloads = dir.path().join("downloads");
    fs::create_dir_all(&downloads).unwrap();
    let completed_file = downloads.join("Saved Video.mp4");
    fs::write(&completed_file, b"valid-video-bytes").unwrap();

    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink = RecordingSink::new();
    let mut cfg = TaskManagerConfig::new(dir.path().join("temp"), downloads.clone());
    cfg.scheduler.max_concurrent_downloads = 0;

    let mgr = TaskManager::new(db, sink, Arc::new(PlaylistMockExecutor::new()), cfg).unwrap();

    // Seed one Completed task and one Paused task.
    let done_id = "done-1";
    let paused_id = "paused-1";
    let td1 = dir.path().join("temp").join(done_id);
    let td2 = dir.path().join("temp").join(paused_id);
    fs::create_dir_all(&td1).unwrap();
    fs::create_dir_all(&td2).unwrap();

    repository::insert_tasks(
        mgr.db(),
        &[
            NewTaskParams {
                id: done_id.into(),
                url: "https://example.com/v1".into(),
                canonical_url: "https://example.com/v1".into(),
                media_key: "example:v1".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Direct,
                initial_state: TaskState::Completed,
                title: "Saved Video".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: Some(30),
                quality: "720p".into(),
                format_ext: "mp4".into(),
                save_dir: downloads.display().to_string(),
                temp_dir: td1.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 2,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: paused_id.into(),
                url: "https://example.com/v2".into(),
                canonical_url: "https://example.com/v2".into(),
                media_key: "example:v2".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Direct,
                initial_state: TaskState::Paused,
                title: "Active Work".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "best".into(),
                format_ext: "mp4".into(),
                save_dir: downloads.display().to_string(),
                temp_dir: td2.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 2,
                metadata_json: None,
                save_subtitles: false,
            },
        ],
    )
    .unwrap();
    repository::set_task_final_output(mgr.db(), done_id, &completed_file.display().to_string(), 17)
        .unwrap();

    // Download again creates a distinct queued task and leaves original Completed untouched.
    let copy_task = mgr.download_again(done_id).unwrap();
    assert_ne!(copy_task.id, done_id);
    assert_eq!(copy_task.state, TaskState::Queued);
    assert_eq!(mgr.get_task(done_id).unwrap().state, TaskState::Completed);

    // Refresh history verifies file exists, then deleting file triggers file_missing=true.
    let refreshed = mgr.refresh_history_files().unwrap();
    assert!(
        !refreshed
            .iter()
            .find(|t| t.id == done_id)
            .unwrap()
            .file_missing
    );
    fs::remove_file(&completed_file).unwrap();
    let refreshed_missing = mgr.refresh_history_files().unwrap();
    assert!(
        refreshed_missing
            .iter()
            .find(|t| t.id == done_id)
            .unwrap()
            .file_missing
    );

    // Relocate to restored file
    let relocated_file = downloads.join("Relocated Video.mp4");
    fs::write(&relocated_file, b"moved-bytes").unwrap();
    let relocated = mgr.locate_missing_file(done_id, &relocated_file).unwrap();
    assert!(!relocated.file_missing);

    // Clear history removes Completed row ONLY, keeps queued/paused rows AND keeps file on disk!
    let cleared = mgr.clear_history().unwrap();
    assert_eq!(cleared, 1);
    assert!(relocated_file.is_file(), "media file must NEVER be deleted");
    assert_eq!(mgr.get_task(paused_id).unwrap().state, TaskState::Paused);
    assert_eq!(
        mgr.get_task(&copy_task.id).unwrap().state,
        TaskState::Queued
    );
}

#[test]
fn platform_guards_block_unapproved_paths_and_executables_and_report_disk_space() {
    let dir = TempDir::new().unwrap();
    let approved = dir.path().join("downloads");
    let unapproved = dir.path().join("other");
    fs::create_dir_all(&approved).unwrap();
    fs::create_dir_all(&unapproved).unwrap();

    let non_existent_child = approved.join("sub").join("Grabber");
    let space = get_disk_space(&non_existent_child);
    if cfg!(unix) {
        assert!(space.supported);
        assert!(space.total_bytes > 0);
        assert!(space.free_bytes > 0);
    }

    for bad_name in ["payload.exe", "Payload.app", "Install.pkg"] {
        let exe_file = approved.join(bad_name);
        fs::write(&exe_file, b"MZ").unwrap();
        let err_exe =
            open_media_file(&exe_file, std::slice::from_ref(&approved), None).unwrap_err();
        assert!(matches!(err_exe, PlatformError::Security(_)));
    }

    let outside_mp4 = unapproved.join("secret.mp4");
    fs::write(&outside_mp4, b"mp4").unwrap();
    let err_outside = show_in_folder(&outside_mp4, &[approved], None).unwrap_err();
    assert!(matches!(err_outside, PlatformError::Security(_)));
}

#[test]
fn ytdlp_metadata_parser_and_subtitle_args_handle_playlists_and_subtitles() {
    let check_pl =
        build_ytdlp_check_args("https://www.youtube.com/watch?v=abc&list=PLxyz", 30).unwrap();
    assert!(check_pl.contains(&"--yes-playlist".to_string()));
    assert!(!check_pl.contains(&"--no-playlist".to_string()));

    let check_single = build_ytdlp_check_args("https://www.youtube.com/watch?v=abc", 30).unwrap();
    assert!(check_single.contains(&"--no-playlist".to_string()));

    let json = serde_json::json!({
        "_type": "playlist",
        "title": "My Playlist",
        "uploader": "Channel A",
        "subtitles": { "en": [{ "ext": "vtt" }] },
        "formats": [
            { "vcodec": "none", "acodec": "mp4a", "filesize": 5000000 },
            { "vcodec": "avc1", "acodec": "none", "height": 1080, "filesize": 95000000 },
            { "vcodec": "avc1", "acodec": "none", "height": 720, "filesize": 45000000 }
        ],
        "entries": [
            { "id": "v1", "title": "First", "duration": 100.2 },
            { "id": "v2", "title": "[Deleted video]" }
        ]
    });

    let info = parse_ytdlp_check_json("https://www.youtube.com/watch?v=v1&list=PLxyz", &json);
    assert!(info.metadata.is_playlist);
    assert!(info.metadata.is_combined_video_playlist);
    assert!(info.metadata.subtitles_available);
    assert_eq!(info.metadata.entries.len(), 2);
    assert!(!info.metadata.entries[0].unavailable);
    assert!(info.metadata.entries[1].unavailable);
    assert_eq!(
        info.metadata
            .quality_options
            .iter()
            .find(|q| q.id == "1080p")
            .and_then(|q| q.estimate_bytes),
        Some(100_000_000)
    );

    let dir = TempDir::new().unwrap();
    let dl_args = build_ytdlp_download_args(&YtdlpDownloadParams {
        url: "https://www.youtube.com/watch?v=v1",
        temp_dir: dir.path(),
        ffmpeg_path: None,
        output_kind: OutputKind::Video,
        quality: "1080p",
        format_ext: "mp4",
        save_subtitles: true,
        limit_rate: None,
        socket_timeout_secs: 30,
        extra_args: &[],
    })
    .unwrap();
    assert!(dl_args.contains(&"--write-subs".to_string()));
    assert!(dl_args.contains(&"--sub-langs".to_string()));
}

#[test]
fn full_resolution_ladder_and_per_format_size_estimates() {
    let json = serde_json::json!({
        "title": "8K Demo",
        "duration": 100.0,
        "formats": [
            { "vcodec": "none", "acodec": "mp4a.40.2", "ext": "m4a", "filesize": 2_000_000 },
            { "vcodec": "none", "acodec": "opus", "ext": "webm", "filesize": 1_500_000 },
            { "vcodec": "avc1", "acodec": "none", "ext": "mp4", "width": 256, "height": 144, "filesize": 1_000_000 },
            { "vcodec": "avc1", "acodec": "none", "ext": "mp4", "width": 426, "height": 240, "filesize": 2_000_000 },
            { "vcodec": "avc1", "acodec": "none", "ext": "mp4", "width": 640, "height": 360, "filesize": 3_000_000 },
            { "vcodec": "avc1", "acodec": "none", "ext": "mp4", "width": 854, "height": 480, "filesize": 5_000_000 },
            { "vcodec": "avc1", "acodec": "none", "ext": "mp4", "width": 1280, "height": 720, "filesize": 10_000_000 },
            { "vcodec": "avc1", "acodec": "none", "ext": "mp4", "width": 1920, "height": 1080, "filesize": 20_000_000 },
            { "vcodec": "vp09", "acodec": "none", "ext": "webm", "width": 2560, "height": 1440, "filesize": 40_000_000 },
            { "vcodec": "vp09", "acodec": "none", "ext": "mp4", "width": 3840, "height": 2160, "filesize": 80_000_000 },
            { "vcodec": "vp09", "acodec": "none", "ext": "webm", "width": 3840, "height": 2160, "filesize": 70_000_000 }
        ]
    });

    let info = parse_ytdlp_check_json("https://www.youtube.com/watch?v=demo8k", &json);
    assert_eq!(
        info.metadata.available_heights,
        vec![2160, 1440, 1080, 720, 480, 360, 240, 144]
    );
    assert!(info
        .metadata
        .unavailable_qualities
        .iter()
        .any(|q| q.contains("4320p")));

    let uhd = info
        .metadata
        .quality_options
        .iter()
        .find(|q| q.id == "2160p")
        .unwrap();
    assert_eq!(uhd.estimates_by_ext.get("mp4"), Some(&82_000_000));
    assert_eq!(uhd.estimates_by_ext.get("webm"), Some(&71_500_000));

    // Verify Best & 4K format sort never prioritizes H.264 over higher-res VP9/AV1
    let best_sort = build_format_sort(None, "mp4");
    assert!(best_sort.starts_with("res,"));
    assert!(!best_sort.contains("vcodec:h264"));
    let uhd_sort = build_format_sort(Some(2160), "mp4");
    assert!(uhd_sort.starts_with("res:2160,"));
    assert!(!uhd_sort.contains("vcodec:h264"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_silent_quality_downgrade_refuses_missing_4k() {
    let dir = TempDir::new().unwrap();
    let tools_dir = dir.path().join("tools");
    fs::create_dir_all(&tools_dir).unwrap();
    fs::write(tools_dir.join(YTDLP_BINARY_NAME), b"dummy").unwrap();
    fs::write(tools_dir.join(FFMPEG_BINARY_NAME), b"dummy").unwrap();

    let tools = ToolsManager::new(tools_dir, Arc::new(AtomicUsize::new(0)));
    let exec = Arc::new(RealDownloadExecutor::new(tools).unwrap());
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink = RecordingSink::new();
    let mut cfg = TaskManagerConfig::new(dir.path().join("temp"), dir.path().join("downloads"));
    cfg.scheduler.max_concurrent_downloads = 1;

    let mgr = TaskManager::new(db, sink, exec, cfg).unwrap();

    let meta = LinkMetadata {
        available_heights: vec![1080, 720, 480],
        ..LinkMetadata::default()
    };
    let td = dir.path().join("temp").join("t4k");
    fs::create_dir_all(&td).unwrap();

    repository::insert_tasks(
        mgr.db(),
        &[NewTaskParams {
            id: "t4k".into(),
            url: "https://www.youtube.com/watch?v=only1080".into(),
            canonical_url: "https://www.youtube.com/watch?v=only1080".into(),
            media_key: "youtube:only1080".into(),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: TaskState::Queued,
            title: "Only 1080p".into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: Some(60),
            quality: "2160p".into(),
            format_ext: "mp4".into(),
            save_dir: dir.path().join("downloads").display().to_string(),
            temp_dir: td.display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 0,
            metadata_json: serde_json::to_string(&meta).ok(),
            save_subtitles: false,
        }],
    )
    .unwrap();

    mgr.pump_once();
    tokio::time::sleep(Duration::from_millis(250)).await;

    let task = mgr.get_task("t4k").unwrap();
    assert_eq!(task.state, TaskState::Failed);
    assert_eq!(task.error_code.as_deref(), Some("quality_unavailable"));
    assert!(task
        .error_message
        .as_deref()
        .unwrap_or("")
        .contains("not available"));
}

#[test]
fn drop_and_clipboard_url_extraction_handles_multiline_and_url_shortcuts() {
    let raw = "[InternetShortcut]\r\nURL=https://www.youtube.com/watch?v=abc123\r\n# comment\r\njavascript:alert(1)\r\nfile:///C:/Windows/calc.exe\r\nhttps://youtu.be/xyz789\r\nhttps://youtu.be/xyz789\r\nhttps://www.youtube.com/watch?v=one https://www.youtube.com/watch?v=two\r\n";
    let extracted = extract_valid_urls_from_text(raw);
    assert_eq!(
        extracted,
        vec![
            "https://www.youtube.com/watch?v=abc123".to_string(),
            "https://youtu.be/xyz789".to_string(),
            "https://www.youtube.com/watch?v=one".to_string(),
            "https://www.youtube.com/watch?v=two".to_string(),
        ]
    );
}

#[test]
fn preferred_quality_fallback_policy_resolves_per_video_and_never_exceeds_cap() {
    let vid_4k = vec![2160, 1440, 1080, 720, 480];
    let vid_1080 = vec![1080, 720, 480, 360];
    let vid_only_hi = vec![1080, 720];

    // Video A & B with 4K + preferred 2160p -> exact 2160p, no fallback
    assert_eq!(
        resolve_preferred_video_quality("2160p", &vid_4k, true).unwrap(),
        ("2160p".to_string(), false)
    );
    // Video C (1080p max) + preferred 2160p -> automatic fallback to 1080p
    assert_eq!(
        resolve_preferred_video_quality("2160p", &vid_1080, true).unwrap(),
        ("1080p".to_string(), true)
    );
    // Best -> picks max without fallback flag
    assert_eq!(
        resolve_preferred_video_quality("best", &vid_1080, true).unwrap(),
        ("1080p".to_string(), false)
    );
    // Strict (allow_fallback=false) -> refuses missing 2160p
    assert!(resolve_preferred_video_quality("2160p", &vid_1080, false).is_err());
    // Never select a resolution higher than user's cap (preferred 480p on 720p/1080p-only source)
    assert!(resolve_preferred_video_quality("480p", &vid_only_hi, true).is_err());
}

struct MixedBatchMockExecutor {
    flaky_attempts: Mutex<usize>,
}

impl TaskExecutor for MixedBatchMockExecutor {
    fn check_link<'a>(
        &'a self,
        _ctx: ExecutionContext,
        task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move {
            if task.url.contains("slow-fail") {
                let mut n = self.flaky_attempts.lock().unwrap();
                *n += 1;
                if *n == 1 {
                    return ExecutionOutcome::Failed {
                        code: "network_timeout".into(),
                        message: "Temporary error".into(),
                        details: String::new(),
                        retryable: true,
                    };
                }
            }
            let heights = if task.url.contains("only1080") {
                vec![1080, 720, 480]
            } else {
                vec![2160, 1440, 1080, 720]
            };
            let meta = LinkMetadata {
                available_heights: heights,
                ..LinkMetadata::default()
            };
            ExecutionOutcome::CheckedReady {
                title: Some(format!("Title {}", task.url)),
                uploader: Some("Creator".into()),
                thumbnail_url: None,
                duration_secs: Some(90),
                metadata_json: serde_json::to_string(&meta).ok(),
            }
        })
    }

    fn run_download<'a>(
        &'a self,
        _ctx: ExecutionContext,
        _task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move { ExecutionOutcome::Paused })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multi_video_batch_retry_cancel_and_independent_resolution() {
    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink = RecordingSink::new();
    let exec = Arc::new(MixedBatchMockExecutor {
        flaky_attempts: Mutex::new(0),
    });
    let cfg = TaskManagerConfig {
        temp_root: dir.path().join("temp"),
        default_save_dir: dir.path().join("downloads"),
        scheduler: SchedulerLimits {
            max_concurrent_checks: 4,
            max_concurrent_downloads: 0,
        },
        watchdog: WatchdogConfig::default(),
        progress_emit_interval: Duration::from_millis(200),
        tools_mutating: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let mgr = TaskManager::new(db, sink, exec, cfg).unwrap();

    // Submit 4 videos: two 4K, one 1080p-only, one failing first check
    let submitted = mgr
        .submit_links(
            &[
                SubmitLinkSpec {
                    raw_url: "https://youtube.com/watch?v=k4a".into(),
                    canonical_url: "https://youtube.com/watch?v=k4a".into(),
                    media_key: "yt:k4a".into(),
                    engine: EngineKind::Ytdlp,
                    output_kind: OutputKind::Video,
                    quality: "2160p".into(),
                    format_ext: "mp4".into(),
                    save_dir: None,
                    save_subtitles: false,
                },
                SubmitLinkSpec {
                    raw_url: "https://youtube.com/watch?v=only1080".into(),
                    canonical_url: "https://youtube.com/watch?v=only1080".into(),
                    media_key: "yt:only1080".into(),
                    engine: EngineKind::Ytdlp,
                    output_kind: OutputKind::Video,
                    quality: "2160p".into(),
                    format_ext: "mp4".into(),
                    save_dir: None,
                    save_subtitles: false,
                },
                SubmitLinkSpec {
                    raw_url: "https://youtube.com/watch?v=slow-fail".into(),
                    canonical_url: "https://youtube.com/watch?v=slow-fail".into(),
                    media_key: "yt:slowfail".into(),
                    engine: EngineKind::Ytdlp,
                    output_kind: OutputKind::Video,
                    quality: "2160p".into(),
                    format_ext: "mp4".into(),
                    save_dir: None,
                    save_subtitles: false,
                },
                SubmitLinkSpec {
                    raw_url: "https://youtube.com/watch?v=k4b".into(),
                    canonical_url: "https://youtube.com/watch?v=k4b".into(),
                    media_key: "yt:k4b".into(),
                    engine: EngineKind::Ytdlp,
                    output_kind: OutputKind::Video,
                    quality: "2160p".into(),
                    format_ext: "mp4".into(),
                    save_dir: None,
                    save_subtitles: false,
                },
            ],
            false,
        )
        .unwrap();
    assert_eq!(submitted.len(), 4);

    mgr.pump_once();
    tokio::time::sleep(Duration::from_millis(150)).await;

    // 3 succeeded progressively while 1 failed — successful results preserved & order kept
    assert_eq!(
        mgr.get_task(&submitted[0].id).unwrap().state,
        TaskState::Ready
    );
    assert_eq!(
        mgr.get_task(&submitted[1].id).unwrap().state,
        TaskState::Ready
    );
    assert_eq!(
        mgr.get_task(&submitted[2].id).unwrap().state,
        TaskState::Failed
    );
    assert_eq!(
        mgr.get_task(&submitted[3].id).unwrap().state,
        TaskState::Ready
    );

    // Retry ONLY the failed check item -> re-analyzes to WaitingToCheck -> Ready without duplicating tasks
    mgr.retry_task(&submitted[2].id).unwrap();
    mgr.pump_once();
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(
        mgr.get_task(&submitted[2].id).unwrap().state,
        TaskState::Ready
    );
    assert_eq!(mgr.list_tasks(false).unwrap().len(), 4);

    // Cancel ONLY submitted[3] -> siblings remain Ready untouched
    mgr.cancel_task(&submitted[3].id).unwrap();
    assert_eq!(
        mgr.get_task(&submitted[3].id).unwrap().state,
        TaskState::Cancelled
    );
    assert_eq!(
        mgr.get_task(&submitted[0].id).unwrap().state,
        TaskState::Ready
    );

    // Start batch with preferred max 2160p (fallback enabled):
    // submitted[0] (4K) -> 2160p; submitted[1] (1080p only) -> 1080p; submitted[2] (manual 720p override) -> 720p
    let queued = mgr
        .start_ready_tasks(&[
            StartReadyItem {
                task_id: submitted[0].id.clone(),
                output_kind: OutputKind::Video,
                quality: "2160p".into(),
                format_ext: "mp4".into(),
                save_dir: None,
                save_subtitles: false,
                single_video_only: None,
                allow_fallback: true,
            },
            StartReadyItem {
                task_id: submitted[1].id.clone(),
                output_kind: OutputKind::Video,
                quality: "2160p".into(),
                format_ext: "mp4".into(),
                save_dir: None,
                save_subtitles: false,
                single_video_only: None,
                allow_fallback: true,
            },
            StartReadyItem {
                task_id: submitted[2].id.clone(),
                output_kind: OutputKind::Video,
                quality: "720p".into(),
                format_ext: "mkv".into(),
                save_dir: None,
                save_subtitles: false,
                single_video_only: None,
                allow_fallback: false,
            },
        ])
        .unwrap();

    assert_eq!(queued.len(), 3);
    assert_eq!(queued[0].quality, "2160p");
    assert_eq!(queued[1].quality, "1080p");
    assert_eq!(queued[2].quality, "720p");
    assert_eq!(queued[2].format_ext, "mkv");
}
