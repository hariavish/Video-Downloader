use grabber_v3_lib::core::security::ensure_path_inside_root;
use grabber_v3_lib::core::state_machine::TaskState;
use grabber_v3_lib::core::task_manager::{
    CoreEvent, EventSink, ExecutionContext, ExecutionOutcome, TaskExecutor, TaskManager,
    TaskManagerConfig,
};
use grabber_v3_lib::core::v2_import::{execute_v2_import, preview_v2_import, V2ImportRequest};
use grabber_v3_lib::db::repository::{
    self, insert_tasks, load_advanced_settings, load_simple_settings, EngineKind, NewTaskParams,
    OutputKind,
};
use grabber_v3_lib::db::Database;
use grabber_v3_lib::engines::promote_verified_file;
use grabber_v3_lib::platform::win_integration::{DesktopNoticeKind, NotificationRateLimiter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&self, _event: CoreEvent) {}
}

struct NoopExec;
impl TaskExecutor for NoopExec {
    fn check_link<'a>(
        &'a self,
        _ctx: ExecutionContext,
        _task: repository::TaskRecord,
    ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move { ExecutionOutcome::Cancelled })
    }
    fn run_download<'a>(
        &'a self,
        _ctx: ExecutionContext,
        _task: repository::TaskRecord,
    ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move { ExecutionOutcome::Cancelled })
    }
}

#[test]
fn v2_import_readonly_preview_selective_migration_and_duplicate_skip() {
    let dir = TempDir::new().unwrap();
    let v2_dir = dir.path().join("GrabberDownloader_V2");
    let v3_data = dir.path().join("v3_data");
    let v3_downloads = dir.path().join("v3_downloads");
    let v2_downloads = dir.path().join("v2_downloads");
    std::fs::create_dir_all(&v2_dir).unwrap();
    std::fs::create_dir_all(&v3_downloads).unwrap();
    std::fs::create_dir_all(&v2_downloads).unwrap();

    let existing_v2_media = v2_downloads.join("kept_video.mp4");
    std::fs::write(&existing_v2_media, b"real-v2-video-bytes").unwrap();

    let v2_settings_json = serde_json::json!({
        "dir": v2_downloads.display().to_string(),
        "quality": "1440p",
        "parallel": 4,
        "timeout": 45,
        "retries": 5,
        "meta": true,
        "thumbs": true,
        "proxy": true,
        "ptype": "http",
        "phost": "127.0.0.1",
        "pport": "8080",
        "ppass": "MustNeverBeCopiedIntoV3"
    })
    .to_string();
    std::fs::write(v2_dir.join("settings.json"), &v2_settings_json).unwrap();

    let v2_history_json = serde_json::json!([
        {
            "id": "h1",
            "url": "https://www.youtube.com/watch?v=existingInV3",
            "platform": "youtube",
            "videoId": "existingInV3",
            "title": "Already In V3",
            "vformat": "mp4",
            "aformat": "m4a",
            "quality": "1080p",
            "dir": v2_downloads.display().to_string(),
            "status": "done",
            "file": existing_v2_media.display().to_string(),
            "createdAt": 1700000000000i64
        },
        {
            "id": "h2",
            "url": "https://www.youtube.com/watch?v=v2PresentVid",
            "platform": "youtube",
            "videoId": "v2PresentVid",
            "title": "V2 Present Video",
            "vformat": "mp4",
            "aformat": "m4a",
            "quality": "1080p",
            "dir": v2_downloads.display().to_string(),
            "status": "done",
            "file": existing_v2_media.display().to_string(),
            "createdAt": 1700000001000i64
        },
        {
            "id": "h3",
            "url": "https://www.youtube.com/watch?v=v2MissingVid",
            "platform": "youtube",
            "videoId": "v2MissingVid",
            "title": "V2 Moved File",
            "vformat": "mp4",
            "aformat": "m4a",
            "quality": "720p",
            "dir": v2_downloads.display().to_string(),
            "status": "done",
            "file": v2_downloads.join("missing.mp4").display().to_string(),
            "createdAt": 1700000002000i64
        },
        {
            "id": "h4-bad",
            "url": "javascript:alert(1)",
            "title": "Bad Script URL",
            "status": "done"
        }
    ])
    .to_string();
    std::fs::write(v2_dir.join("history.json"), &v2_history_json).unwrap();

    let v2_jobs_json = serde_json::json!([
        {
            "id": "q1",
            "url": "https://www.youtube.com/watch?v=v2QueuedVid",
            "platform": "youtube",
            "videoId": "v2QueuedVid",
            "title": "V2 Interrupted Job",
            "vformat": "mp4",
            "aformat": "m4a",
            "quality": "1080p",
            "dir": v2_downloads.display().to_string(),
            "status": "downloading",
            "createdAt": 1700000003000i64
        }
    ])
    .to_string();
    std::fs::write(v2_dir.join("jobs.json"), &v2_jobs_json).unwrap();

    // Obsolete V2 binary present in folder: must be completely ignored!
    std::fs::write(v2_dir.join("Grabber.exe"), b"MZ-legacy").unwrap();

    let db = Database::open_or_recover(&v3_data).unwrap();
    let mgr = TaskManager::new(
        db,
        Arc::new(NoopSink),
        Arc::new(NoopExec),
        TaskManagerConfig::new(v3_data.join("temp"), v3_downloads.clone()),
    )
    .unwrap();

    // Pre-existing completed task in V3 matching `existingInV3`
    insert_tasks(
        mgr.db(),
        &[NewTaskParams {
            id: "pre-v3-1".into(),
            url: "https://www.youtube.com/watch?v=existingInV3".into(),
            canonical_url: "https://www.youtube.com/watch?v=existingInV3".into(),
            media_key: "youtube:existingInV3".into(),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: TaskState::Completed,
            title: "Existing V3".into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: v3_downloads.display().to_string(),
            temp_dir: v3_data.join("temp").join("pre-v3-1").display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 3,
            metadata_json: None,
            save_subtitles: false,
        }],
    )
    .unwrap();

    let preview = preview_v2_import(mgr.db(), Some(&v2_dir));
    assert!(preview.v2_dir_found);
    assert!(preview.settings_found);
    assert_eq!(preview.history_importable_count, 2);
    assert_eq!(preview.queue_importable_count, 1);
    assert_eq!(preview.skipped_duplicates_count, 1);
    assert_eq!(preview.skipped_invalid_count, 1);

    let res = execute_v2_import(
        mgr.db(),
        &v3_data.join("temp"),
        &v3_downloads,
        &V2ImportRequest {
            v2_dir: Some(v2_dir.display().to_string()),
            import_settings: true,
            import_history: true,
            import_queue: true,
        },
    )
    .unwrap();

    assert!(res.settings_imported);
    assert_eq!(res.history_imported, 2);
    assert_eq!(res.queue_imported, 1);
    assert_eq!(res.skipped_duplicates, 1);
    assert_eq!(res.skipped_invalid, 1);
    assert!(
        Path::new(&res.backup_path).is_file(),
        "pre-import backup created"
    );

    let s = load_simple_settings(mgr.db(), "").unwrap();
    let adv = load_advanced_settings(mgr.db()).unwrap();
    assert_eq!(s.default_quality, "1440p");
    assert_eq!(adv.max_concurrent_downloads, 4);
    assert_eq!(adv.proxy_host, "127.0.0.1");
    assert_eq!(adv.proxy_port, 8080);

    // Ensure plaintext V2 password never entered SQLite
    let adv_json = repository::get_setting(mgr.db(), "advanced_settings")
        .unwrap()
        .unwrap();
    assert!(!adv_json.contains("MustNeverBeCopiedIntoV3"));

    let tasks = mgr.list_tasks(false).unwrap();
    assert_eq!(tasks.len(), 4); // 1 existing + 2 history + 1 paused queue
    let present = tasks
        .iter()
        .find(|t| t.title == "V2 Present Video")
        .unwrap();
    assert_eq!(present.state, TaskState::Completed);
    assert!(!present.file_missing);
    let missing = tasks.iter().find(|t| t.title == "V2 Moved File").unwrap();
    assert_eq!(missing.state, TaskState::Completed);
    assert!(missing.file_missing);
    let paused_q = tasks
        .iter()
        .find(|t| t.title == "V2 Interrupted Job")
        .unwrap();
    assert_eq!(paused_q.state, TaskState::Paused);

    // V2 source files remain 100% unmodified
    assert_eq!(
        std::fs::read_to_string(v2_dir.join("settings.json")).unwrap(),
        v2_settings_json
    );
    assert_eq!(
        std::fs::read_to_string(v2_dir.join("history.json")).unwrap(),
        v2_history_json
    );
    assert_eq!(
        std::fs::read_to_string(v2_dir.join("jobs.json")).unwrap(),
        v2_jobs_json
    );
    assert!(!v3_downloads.join("Grabber.exe").exists());

    mgr.shutdown();
}

#[test]
fn notification_rate_limiter_respects_user_preferences_and_cooldown() {
    let limiter = NotificationRateLimiter::new(Duration::from_secs(10));

    // Disabled completion preference suppresses notice
    assert!(!limiter.should_send(DesktopNoticeKind::DownloadCompleted, false, true, true));

    // First allowed notice passes, immediate second is throttled by cooldown
    assert!(limiter.should_send(DesktopNoticeKind::DownloadCompleted, true, true, true));
    assert!(!limiter.should_send(DesktopNoticeKind::DownloadFailed, true, true, true));

    // Queue summary always notifies when enabled
    assert!(limiter.should_send(DesktopNoticeKind::QueueCompleted, true, true, true));
    assert!(!limiter.should_send(DesktopNoticeKind::QueueCompleted, true, true, false));
}

#[test]
fn unicode_non_english_paths_and_spaces_work_safely() {
    let dir = TempDir::new().unwrap();
    let unicode_root = dir.path().join("Users José & 李明").join("Grabber Data");
    let save_dir = unicode_root.join("My Videos 2026");
    std::fs::create_dir_all(&save_dir).unwrap();

    let db = Database::open_or_recover(&unicode_root).unwrap();
    assert!(db.check_integrity().unwrap());

    let src = unicode_root.join("temp.mp4");
    std::fs::write(&src, b"unicode-media").unwrap();
    let final_path = promote_verified_file(&src, &save_dir, "Café — テスト動画", "mp4").unwrap();
    assert!(final_path.is_file());
    ensure_path_inside_root(&final_path, &save_dir).unwrap();

    let bak = db.create_backup().unwrap();
    assert!(bak.is_file());
}

#[test]
fn branding_icons_and_windows_installer_script_are_valid_and_safe() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.parent().unwrap();

    assert!(manifest_dir.join("icons").join("icon.ico").is_file());
    assert!(manifest_dir.join("icons").join("128x128.png").is_file());

    let iss_path = root.join("installer").join("GrabberV3.iss");
    assert!(iss_path.is_file(), "Inno Setup script must exist");
    let iss = std::fs::read_to_string(&iss_path).unwrap();
    assert!(iss.contains("GrabberV3"));
    assert!(iss.contains("uninsdeletevalue"));
    assert!(iss.contains("UninstallDisplayIcon"));
    assert!(!iss.contains("deltree") && !iss.contains("DelTree"));
}
