use grabber_v3_lib::core::security::{ensure_path_inside_root, ensure_safe_to_open};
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
use grabber_v3_lib::platform::mac_integration::{
    render_launch_agent_plist, DesktopNoticeKind, NotificationRateLimiter, LAUNCH_AGENT_LABEL,
};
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
            "createdAt": 1700000000001i64
        },
        {
            "id": "h3",
            "url": "https://www.youtube.com/watch?v=v2MovedVid",
            "platform": "youtube",
            "videoId": "v2MovedVid",
            "title": "V2 Moved File",
            "vformat": "mp4",
            "aformat": "m4a",
            "quality": "720p",
            "dir": v2_downloads.display().to_string(),
            "status": "done",
            "file": v2_downloads.join("no_longer_there.mp4").display().to_string(),
            "createdAt": 1700000000002i64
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
            "quality": "2160p",
            "dir": v2_downloads.display().to_string(),
            "status": "queued",
            "createdAt": 1700000000003i64
        },
        {
            "id": "q_bad",
            "url": "javascript:alert(1)",
            "title": "Malicious Url",
            "status": "queued"
        }
    ])
    .to_string();
    std::fs::write(v2_dir.join("jobs.json"), &v2_jobs_json).unwrap();

    let db = Database::open_or_recover(&v3_data).unwrap();
    insert_tasks(
        &db,
        &[NewTaskParams {
            id: "v3_existing".into(),
            url: "https://www.youtube.com/watch?v=existingInV3".into(),
            canonical_url: "https://www.youtube.com/watch?v=existingInV3".into(),
            media_key: "youtube:existinginv3".into(),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: TaskState::Completed,
            title: "Existing V3 Item".into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: v3_downloads.display().to_string(),
            temp_dir: v3_data.join("t1").display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 3,
            metadata_json: None,
            save_subtitles: false,
        }],
    )
    .unwrap();

    let mgr = TaskManager::new(
        db,
        Arc::new(NoopSink),
        Arc::new(NoopExec),
        TaskManagerConfig::new(v3_data.join("tmp"), v3_downloads.clone()),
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
        &v3_data.join("tmp"),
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
    assert!(Path::new(&res.backup_path).is_file());

    let s = load_simple_settings(mgr.db(), "").unwrap();
    assert_eq!(s.default_quality, "1440p");
    let adv = load_advanced_settings(mgr.db()).unwrap();
    assert_eq!(adv.max_concurrent_downloads, 4);
    assert!(!repository::get_setting(mgr.db(), "advanced_settings")
        .unwrap()
        .unwrap()
        .contains("MustNeverBeCopiedIntoV3"));

    mgr.shutdown();
}

#[test]
fn notification_rate_limiter_and_launch_agent_plist_generation_work() {
    let limiter = NotificationRateLimiter::new(Duration::from_secs(10));
    assert!(!limiter.should_send(DesktopNoticeKind::DownloadCompleted, false, true, true));
    assert!(limiter.should_send(DesktopNoticeKind::DownloadCompleted, true, true, true));
    assert!(!limiter.should_send(DesktopNoticeKind::DownloadFailed, true, true, true));
    assert!(limiter.should_send(DesktopNoticeKind::QueueCompleted, true, true, true));

    let plist = render_launch_agent_plist(Path::new(
        "/Applications/Grabber.app/Contents/MacOS/Grabber",
    ));
    assert!(plist.contains(LAUNCH_AGENT_LABEL));
    assert!(plist.contains("--minimized"));
    assert!(plist.contains("<true/>"));

    let bad_plist = render_launch_agent_plist(Path::new("/tmp/Evil<&>App"));
    assert!(bad_plist.contains("Evil&lt;&amp;&gt;App"));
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
fn macos_branding_icons_entitlements_and_blocked_bundle_extensions_are_valid() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    assert!(manifest_dir.join("icons").join("icon.icns").is_file());
    assert!(manifest_dir.join("icons").join("128x128@2x.png").is_file());
    assert!(manifest_dir.join("entitlements.plist").is_file());

    let conf = std::fs::read_to_string(manifest_dir.join("tauri.conf.json")).unwrap();
    assert!(conf.contains("\"dmg\""));
    assert!(conf.contains("minimumSystemVersion"));
    assert!(conf.contains("entitlements.plist"));

    for bad in [
        "Payload.app",
        "Install.pkg",
        "Disk.dmg",
        "Run.command",
        "script.sh",
    ] {
        assert!(
            ensure_safe_to_open(Path::new(bad)).is_err(),
            "{bad} must be blocked"
        );
    }
    assert!(ensure_safe_to_open(Path::new("My Video.mp4")).is_ok());
}
