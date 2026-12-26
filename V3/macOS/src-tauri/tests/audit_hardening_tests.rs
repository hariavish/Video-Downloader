use grabber_v3_lib::core::diagnostics::{
    write_redacted_diagnostics_bundle, DiagnosticBundle, DiagnosticLogger, DiagnosticTaskSummary,
};
use grabber_v3_lib::core::scheduler::{is_within_schedule_window, select_fair_downloads_at};
use grabber_v3_lib::core::security::redact_secrets;
use grabber_v3_lib::core::state_machine::TaskState;
use grabber_v3_lib::db::repository::{
    insert_tasks, list_tasks, set_tasks_schedule, AdvancedSettings, CoreStatusSnapshot, EngineKind,
    NewTaskParams, OutputKind,
};
use grabber_v3_lib::db::Database;
use std::fs;
use tempfile::TempDir;

#[test]
fn group1_redact_secrets_covers_headers_cookies_cli_urls_and_multiline() {
    let raw = concat!(
        "2026-12-26 ERROR Request failed:\n",
        "Authorization: Bearer ya29.a0AfH6SMBxSuperSecretBearerToken999\n",
        "aUtHoRiZaTiOn: Basic dXNlcjpQYXNzd29yZDEyMw==\n",
        "Proxy-Authorization: Basic cHJveHlVc2VyOnByb3h5U2VjcmV0\n",
        "Cookie: SID=abc123SecretCookie; HSID=xyz987AnotherSecret\n",
        "sEt-cOoKiE: session=top_secret_session_id; Path=/; HttpOnly\n",
        "X-Api-Key: \"live_api_secret_key_value_42\"\n",
        "Proxy: https://proxyuser:ProxyPass999@proxy.example.com:8443/path\n",
        "Request URL: https://cdn.example.com/v.mp4?token=UrlTok111&access_token=AccTok222&api_key=Key333&password=Pwd444&auth=Auth555&sig=Sig666&v=keep_this_id\n",
        "Command: yt-dlp --cookies \"C:\\Users\\Alice\\secrets\\cookies.txt\" --proxy-password MyProxyCliPass --password \"User Pass!\" -- https://youtube.com/watch?v=dQw4w9WgXcQ\n",
        "Status: HTTP 403 Forbidden on video metadata"
    );

    let clean = redact_secrets(raw);

    let forbidden_secrets = [
        "ya29.a0AfH6SMBxSuperSecretBearerToken999",
        "dXNlcjpQYXNzd29yZDEyMw==",
        "cHJveHlVc2VyOnByb3h5U2VjcmV0",
        "abc123SecretCookie",
        "xyz987AnotherSecret",
        "top_secret_session_id",
        "live_api_secret_key_value_42",
        "ProxyPass999",
        "proxyuser",
        "UrlTok111",
        "AccTok222",
        "Key333",
        "Pwd444",
        "Auth555",
        "Sig666",
        "MyProxyCliPass",
        "User Pass!",
        "cookies.txt",
    ];
    for secret in forbidden_secrets {
        assert!(
            !clean.contains(secret),
            "Secret `{secret}` leaked into redacted output:\n{clean}"
        );
    }

    assert!(clean.contains("HTTP 403 Forbidden"));
    assert!(clean.contains("https://youtube.com/watch?v=dQw4w9WgXcQ"));
    assert!(clean.contains("v=keep_this_id"));
    assert!(clean.contains("proxy.example.com:8443"));
}

#[test]
fn group1_diagnostics_logger_and_bundle_export_scrub_all_secrets() {
    let dir = TempDir::new().expect("temp dir");
    let logger = DiagnosticLogger::new(dir.path().to_path_buf());
    logger.record(
        "ERROR",
        "ytdlp",
        Some("task-1"),
        "Authorization: Bearer SecretLogToken123\nhttps://u:SecretPass456@proxy.local:3128?token=QuerySecret789",
    );

    let logs = logger.list_recent(10);
    assert_eq!(logs.len(), 1);
    assert!(!logs[0].message.contains("SecretLogToken123"));
    assert!(!logs[0].message.contains("SecretPass456"));
    assert!(!logs[0].message.contains("QuerySecret789"));

    let bundle_path = dir.path().join("diag_bundle.json");
    let bundle = DiagnosticBundle {
        exported_at_utc: "2026-12-26T00:00:00Z".into(),
        app_version: "3.0.0",
        os: "windows",
        arch: "x86_64",
        core: CoreStatusSnapshot {
            app_version: "3.0.0".into(),
            db_path: "grabber.db".into(),
            task_count: 1,
        },
        ytdlp_present: true,
        ffmpeg_present: true,
        ffprobe_present: true,
        advanced_settings_redacted: AdvancedSettings::default(),
        task_summary: vec![DiagnosticTaskSummary {
            id: "t1".into(),
            state: "Failed".into(),
            engine: "Ytdlp".into(),
            output_kind: "Video".into(),
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            error_code: Some("auth_error".into()),
            error_message: Some("Cookie: session=LeakInErrMsg".into()),
            error_details: Some("Set-Cookie: sid=LeakInDetails; HttpOnly".into()),
        }],
        recent_logs: logs,
    };

    write_redacted_diagnostics_bundle(&bundle_path, &bundle).expect("write bundle");
    let written = fs::read_to_string(&bundle_path).expect("read bundle");
    for secret in [
        "SecretLogToken123",
        "SecretPass456",
        "QuerySecret789",
        "LeakInErrMsg",
        "LeakInDetails",
    ] {
        assert!(
            !written.contains(secret),
            "Bundle leaked `{secret}`:\n{written}"
        );
    }
}

#[test]
fn group2_overnight_schedule_and_weekday_logic() {
    // 1. Monday (1) 23:00 -> Tuesday (2) 06:00 with ONLY Monday enabled
    assert!(!is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[1],
        1,
        22 * 60 + 59
    ));
    assert!(is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[1],
        1,
        23 * 60
    ));
    assert!(is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[1],
        1,
        23 * 60 + 59
    ));
    assert!(is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[1],
        2,
        0
    ));
    assert!(is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[1],
        2,
        2 * 60
    ));
    assert!(is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[1],
        2,
        5 * 60 + 59
    ));
    assert!(!is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[1],
        2,
        6 * 60
    ));

    // 2. Tuesday enabled, Monday disabled -> Tuesday 02:00 is Monday's tail, so FALSE; Tuesday 23:00 is TRUE
    assert!(!is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[2],
        2,
        2 * 60
    ));
    assert!(is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[2],
        2,
        23 * 60
    ));

    // 3. Saturday (6) overnight into Sunday (0)
    assert!(is_within_schedule_window(
        true,
        "22:30",
        "05:30",
        &[6],
        0,
        2 * 60
    ));
    assert!(!is_within_schedule_window(
        true,
        "22:30",
        "05:30",
        &[0],
        0,
        2 * 60
    ));

    // 4. Sunday (0) overnight into Monday (1)
    assert!(is_within_schedule_window(
        true,
        "23:15",
        "04:45",
        &[0],
        1,
        2 * 60
    ));
    assert!(!is_within_schedule_window(
        true,
        "23:15",
        "04:45",
        &[1],
        1,
        2 * 60
    ));

    // 5. Same-day window and boundaries
    assert!(!is_within_schedule_window(
        true,
        "09:00",
        "17:00",
        &[3],
        3,
        8 * 60 + 59
    ));
    assert!(is_within_schedule_window(
        true,
        "09:00",
        "17:00",
        &[3],
        3,
        9 * 60
    ));
    assert!(is_within_schedule_window(
        true,
        "09:00",
        "17:00",
        &[3],
        3,
        16 * 60 + 59
    ));
    assert!(!is_within_schedule_window(
        true,
        "09:00",
        "17:00",
        &[3],
        3,
        17 * 60
    ));

    // 6. Equal start/end values represent a 24-hour window on allowed weekdays
    assert!(is_within_schedule_window(
        true,
        "08:00",
        "08:00",
        &[1],
        1,
        8 * 60
    ));
    assert!(is_within_schedule_window(
        true,
        "08:00",
        "08:00",
        &[1],
        1,
        12 * 60
    ));
    assert!(!is_within_schedule_window(
        true,
        "08:00",
        "08:00",
        &[1],
        2,
        12 * 60
    ));

    // 7. Empty allowed_days means every day is permitted during the configured hours
    assert!(is_within_schedule_window(
        true,
        "09:00",
        "17:00",
        &[],
        1,
        12 * 60
    ));
    assert!(!is_within_schedule_window(
        true,
        "09:00",
        "17:00",
        &[],
        1,
        18 * 60
    ));
    assert!(is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[],
        2,
        2 * 60
    ));
    assert!(!is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[],
        2,
        12 * 60
    ));

    // 8. All seven weekdays active
    let all_days = [0, 1, 2, 3, 4, 5, 6];
    for day in all_days {
        assert!(is_within_schedule_window(
            true,
            "23:00",
            "06:00",
            &all_days,
            day,
            2 * 60
        ));
        assert!(is_within_schedule_window(
            true,
            "09:00",
            "17:00",
            &all_days,
            day,
            12 * 60
        ));
    }

    // 9. Disabled schedule always allows downloads; invalid HH:MM fails open safely
    assert!(is_within_schedule_window(
        false,
        "09:00",
        "10:00",
        &[],
        1,
        0
    ));
    assert!(is_within_schedule_window(
        true,
        "bad",
        "06:00",
        &[1],
        1,
        2 * 60
    ));
}

#[test]
fn group2_per_task_scheduled_start_respects_future_timestamps() {
    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let save = dir.path().join("dl");
    let t1_dir = dir.path().join("t1");
    let t2_dir = dir.path().join("t2");
    fs::create_dir_all(&save).unwrap();
    fs::create_dir_all(&t1_dir).unwrap();
    fs::create_dir_all(&t2_dir).unwrap();

    insert_tasks(
        &db,
        &[
            NewTaskParams {
                id: "ready-now".into(),
                url: "https://example.com/1".into(),
                canonical_url: "https://example.com/1".into(),
                media_key: "ex:1".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "Ready Now".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "best".into(),
                format_ext: "mp4".into(),
                save_dir: save.display().to_string(),
                temp_dir: t1_dir.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 2,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "future-task".into(),
                url: "https://example.com/2".into(),
                canonical_url: "https://example.com/2".into(),
                media_key: "ex:2".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "Future Task".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "best".into(),
                format_ext: "mp4".into(),
                save_dir: save.display().to_string(),
                temp_dir: t2_dir.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 2,
                metadata_json: None,
                save_subtitles: false,
            },
        ],
    )
    .unwrap();

    set_tasks_schedule(&db, &["ready-now".into()], Some(1000)).unwrap();
    set_tasks_schedule(&db, &["future-task".into()], Some(5000)).unwrap();

    let tasks = list_tasks(&db, false).unwrap();
    let picked = select_fair_downloads_at(&tasks, 2, 2000);
    assert_eq!(picked, vec!["ready-now".to_string()]);

    let picked_later = select_fair_downloads_at(&tasks, 2, 6000);
    assert_eq!(picked_later.len(), 2);
}

#[test]
fn group3_duplicate_cleanup_protects_paused_and_validates_stale_state_transactionally() {
    use grabber_v3_lib::core::queue_tools::{
        preview_remove_duplicates, CleanupAction, DuplicateMatchMode,
    };
    use grabber_v3_lib::core::task_manager::{
        CoreEvent, EventSink, ExecutionContext, ExecutionOutcome, TaskExecutor, TaskManager,
        TaskManagerConfig,
    };
    use grabber_v3_lib::db::repository::{
        create_playlist_group, get_playlist_group_title, get_task, transition_task_state,
    };
    use std::collections::HashMap;
    use std::sync::Arc;

    struct NoopSink;
    impl EventSink for NoopSink {
        fn emit(&self, _event: CoreEvent) {}
    }
    struct IdleExec;
    impl TaskExecutor for IdleExec {
        fn check_link<'a>(
            &'a self,
            _ctx: ExecutionContext,
            _task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async { ExecutionOutcome::Cancelled })
        }
        fn run_download<'a>(
            &'a self,
            _ctx: ExecutionContext,
            _task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async { ExecutionOutcome::Cancelled })
        }
    }

    let dir = TempDir::new().unwrap();
    let appdata = dir.path().join("appdata");
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("downloads");
    fs::create_dir_all(&save_dir).unwrap();
    let db = Database::open_or_recover(&appdata).unwrap();
    let mgr = TaskManager::new(
        db.clone(),
        Arc::new(NoopSink),
        Arc::new(IdleExec),
        TaskManagerConfig::new(temp_root.clone(), save_dir.clone()),
    )
    .unwrap();

    // Group A: Completed + Paused (Paused MUST remain unchecked by default!)
    // Group B: Downloading + Paused (Paused MUST remain unchecked by default!)
    // Group C: Two Paused duplicates (second Paused MUST remain unchecked!)
    // Group D: Processing + Queued (Queued IS checked!)
    // Group E: Same media MP3 vs MP4 (Completed MP3 + Completed MP4 -> distinct, NOT duplicates!)
    let specs = [
        (
            "a-done",
            "youtube:A",
            OutputKind::Video,
            "mp4",
            TaskState::Completed,
        ),
        (
            "a-paused",
            "youtube:A",
            OutputKind::Video,
            "mp4",
            TaskState::Paused,
        ),
        (
            "b-dl",
            "youtube:B",
            OutputKind::Video,
            "mp4",
            TaskState::Downloading,
        ),
        (
            "b-paused",
            "youtube:B",
            OutputKind::Video,
            "mp4",
            TaskState::Paused,
        ),
        (
            "c-p1",
            "youtube:C",
            OutputKind::Video,
            "mp4",
            TaskState::Paused,
        ),
        (
            "c-p2",
            "youtube:C",
            OutputKind::Video,
            "mp4",
            TaskState::Paused,
        ),
        (
            "d-proc",
            "youtube:D",
            OutputKind::Video,
            "mp4",
            TaskState::Processing,
        ),
        (
            "d-queued",
            "youtube:D",
            OutputKind::Video,
            "mp4",
            TaskState::Queued,
        ),
        (
            "e-mp4",
            "youtube:E",
            OutputKind::Video,
            "mp4",
            TaskState::Completed,
        ),
        (
            "e-mp3",
            "youtube:E",
            OutputKind::Audio,
            "mp3",
            TaskState::Queued,
        ),
    ];
    let params: Vec<NewTaskParams> = specs
        .iter()
        .map(|(id, mk, kind, ext, state)| {
            let td = temp_root.join(id);
            fs::create_dir_all(&td).unwrap();
            NewTaskParams {
                id: (*id).into(),
                url: format!("https://youtube.com/watch?v={id}"),
                canonical_url: format!("https://youtube.com/watch?v={id}"),
                media_key: (*mk).into(),
                output_kind: *kind,
                engine: EngineKind::Ytdlp,
                initial_state: *state,
                title: format!("Title {id}"),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: (*ext).into(),
                save_dir: save_dir.display().to_string(),
                temp_dir: td.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 2,
                metadata_json: None,
                save_subtitles: false,
            }
        })
        .collect();
    insert_tasks(&db, &params).unwrap();

    let tasks = list_tasks(&db, false).unwrap();
    let preview = preview_remove_duplicates(
        &tasks,
        &HashMap::new(),
        DuplicateMatchMode::FormatAndOutputKind,
    );

    let find_item = |id: &str| {
        preview
            .items
            .iter()
            .find(|i| i.task_id == id)
            .unwrap_or_else(|| panic!("missing item {id}"))
    };

    assert_eq!(find_item("a-done").action, CleanupAction::Keep);
    assert!(find_item("a-done").locked_keep);
    assert!(find_item("a-paused").is_active_or_paused);
    assert!(!find_item("a-paused").default_checked_for_removal);

    assert_eq!(find_item("b-dl").action, CleanupAction::Keep);
    assert!(find_item("b-paused").is_active_or_paused);
    assert!(!find_item("b-paused").default_checked_for_removal);

    assert_eq!(find_item("c-p1").action, CleanupAction::Keep);
    assert!(find_item("c-p2").is_active_or_paused);
    assert!(!find_item("c-p2").default_checked_for_removal);

    assert_eq!(find_item("d-proc").action, CleanupAction::Keep);
    assert!(find_item("d-queued").default_checked_for_removal);

    // MP3 and MP4 are distinct, so neither e-mp4 nor e-mp3 appears in duplicate items.
    assert!(preview
        .items
        .iter()
        .all(|i| i.task_id != "e-mp4" && i.task_id != "e-mp3"));

    // Stale-preview revalidation: simulate d-queued transitioning Downloading -> Processing -> Completed between preview and confirm!
    transition_task_state(
        &db,
        "d-queued",
        TaskState::Downloading,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    transition_task_state(
        &db,
        "d-queued",
        TaskState::Processing,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    transition_task_state(
        &db,
        "d-queued",
        TaskState::Completed,
        None,
        None,
        None,
        false,
    )
    .unwrap();

    let mut expected = HashMap::new();
    expected.insert("d-queued".to_string(), TaskState::Queued);
    let stale_err = mgr
        .remove_tasks_batch_checked(
            "remove_duplicates",
            "dup",
            &["d-queued".into()],
            Some(&expected),
        )
        .unwrap_err();
    assert!(
        stale_err.to_string().contains("changed"),
        "expected stale state error, got {stale_err}"
    );
    assert_eq!(
        get_task(&db, "d-queued").unwrap().state,
        TaskState::Completed
    );

    // Now test clean removal + undo across restart using another queued duplicate
    create_playlist_group(&db, "pg-1", "https://ex/pl", "Real Playlist Name").unwrap();
    assert_eq!(
        get_playlist_group_title(&db, "pg-1").unwrap().as_deref(),
        Some("Real Playlist Name")
    );

    insert_tasks(
        &db,
        &[NewTaskParams {
            id: "f-queued-dup".into(),
            url: "https://youtube.com/watch?v=A".into(),
            canonical_url: "https://youtube.com/watch?v=A".into(),
            media_key: "youtube:A".into(),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: TaskState::Queued,
            title: "Dup Queued".into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: save_dir.display().to_string(),
            temp_dir: temp_root.join("f-queued-dup").display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 2,
            metadata_json: None,
            save_subtitles: false,
        }],
    )
    .unwrap();
    let mut exp2 = HashMap::new();
    exp2.insert("f-queued-dup".to_string(), TaskState::Queued);
    let (batch_id, removed) = mgr
        .remove_tasks_batch_checked(
            "remove_duplicates",
            "dup",
            &["f-queued-dup".into()],
            Some(&exp2),
        )
        .unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(
        get_task(&db, "f-queued-dup").unwrap().state,
        TaskState::Removed
    );

    // Reopen DB & manager (simulating app restart) and undo batch
    mgr.shutdown();
    drop(db);
    let db2 = Database::open_or_recover(&appdata).unwrap();
    let mgr2 = TaskManager::new(
        db2.clone(),
        Arc::new(NoopSink),
        Arc::new(IdleExec),
        TaskManagerConfig::new(temp_root, save_dir),
    )
    .unwrap();
    mgr2.undo_removed_batch(&batch_id).unwrap();
    assert_eq!(
        get_task(&db2, "f-queued-dup").unwrap().state,
        TaskState::Queued
    );
    mgr2.shutdown();
}

#[test]
fn group4_playlist_output_template_uses_real_title_sanitizes_and_avoids_uuids() {
    use grabber_v3_lib::core::security::ensure_path_inside_root;
    use grabber_v3_lib::db::repository::{
        create_playlist_group, get_playlist_group_title, get_task, reorder_queue_tasks, TaskRecord,
    };
    use grabber_v3_lib::engines::promote_task_output;

    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let save_dir = dir.path().join("downloads");
    fs::create_dir_all(&save_dir).unwrap();

    for (pg, name) in [
        ("uuid-never-use-this", "Rust Systems Course"),
        ("uuid-uni", "音楽プレイリスト"),
        ("uuid-empty", "   "),
        ("uuid-evil", "../../Windows/System32"),
    ] {
        create_playlist_group(&db, pg, "https://youtube.com/playlist?list=PL1", name).unwrap();
    }

    let mk_task =
        |id: &str, title: &str, pg: Option<&str>, idx: Option<i64>, kind: OutputKind, ext: &str| {
            let td = dir.path().join(id);
            fs::create_dir_all(&td).unwrap();
            insert_tasks(
                &db,
                &[NewTaskParams {
                    id: id.into(),
                    url: format!("https://youtube.com/watch?v={id}"),
                    canonical_url: format!("https://youtube.com/watch?v={id}"),
                    media_key: format!("yt:{id}"),
                    output_kind: kind,
                    engine: EngineKind::Ytdlp,
                    initial_state: TaskState::Queued,
                    title: title.into(),
                    uploader: Some("Creator".into()),
                    thumbnail_url: None,
                    duration_secs: Some(60),
                    quality: "1080p".into(),
                    format_ext: ext.into(),
                    save_dir: save_dir.display().to_string(),
                    temp_dir: td.display().to_string(),
                    playlist_group_id: pg.map(str::to_string),
                    playlist_index: idx,
                    max_retries: 2,
                    metadata_json: None,
                    save_subtitles: false,
                }],
            )
            .unwrap();
            get_task(&db, id).unwrap()
        };

    let stage = |name: &str| {
        let p = dir.path().join(name);
        fs::write(&p, b"media-payload").unwrap();
        p
    };

    let template = "{playlist}/{index} - {title}";

    // 1. Normal playlist title from SQLite (must NEVER emit UUID playlist_group_id)
    let t1: TaskRecord = mk_task(
        "v1",
        "Intro",
        Some("uuid-never-use-this"),
        Some(1),
        OutputKind::Video,
        "mp4",
    );
    let resolved_t1 = get_playlist_group_title(&db, "uuid-never-use-this").unwrap();
    let out1 = promote_task_output(
        &stage("1.mp4"),
        &save_dir,
        &t1,
        resolved_t1.as_deref(),
        template,
        "mp4",
    )
    .unwrap();
    let s1 = out1.to_string_lossy();
    assert!(s1.contains("Rust Systems Course"), "got {s1}");
    assert!(
        !s1.contains("uuid-never-use-this"),
        "UUID leaked into path: {s1}"
    );
    assert!(s1.contains("01 - Intro.mp4"), "got {s1}");
    ensure_path_inside_root(&out1, &save_dir).unwrap();

    // 2. Duplicate filename collision preserves index & adds collision suffix without overwrite
    let out1_dup = promote_task_output(
        &stage("1b.mp4"),
        &save_dir,
        &t1,
        resolved_t1.as_deref(),
        template,
        "mp4",
    )
    .unwrap();
    assert_ne!(out1, out1_dup);
    assert!(out1.is_file() && out1_dup.is_file());

    // 3. Unicode playlist title & MP3 audio output
    let t2 = mk_task(
        "v2",
        "東京サウンド",
        Some("uuid-uni"),
        Some(2),
        OutputKind::Audio,
        "mp3",
    );
    let resolved_t2 = get_playlist_group_title(&db, "uuid-uni").unwrap();
    let out2 = promote_task_output(
        &stage("2.mp3"),
        &save_dir,
        &t2,
        resolved_t2.as_deref(),
        template,
        "mp3",
    )
    .unwrap();
    let s2 = out2.to_string_lossy();
    assert!(
        s2.contains("音楽プレイリスト") && s2.contains("02 - 東京サウンド.mp3"),
        "got {s2}"
    );
    ensure_path_inside_root(&out2, &save_dir).unwrap();

    // 4. Empty playlist title -> sensible "Playlist" fallback
    let t3 = mk_task(
        "v3",
        "Track Three",
        Some("uuid-empty"),
        Some(3),
        OutputKind::Video,
        "mp4",
    );
    let resolved_t3 = get_playlist_group_title(&db, "uuid-empty").unwrap();
    assert_eq!(resolved_t3, None);
    let out3 = promote_task_output(
        &stage("3.mp4"),
        &save_dir,
        &t3,
        resolved_t3.as_deref(),
        template,
        "mp4",
    )
    .unwrap();
    assert!(
        out3.to_string_lossy().contains("Playlist"),
        "got {}",
        out3.display()
    );
    ensure_path_inside_root(&out3, &save_dir).unwrap();

    // 5. Malicious traversal playlist title -> sanitized and confined inside save_dir
    let t4 = mk_task(
        "v4",
        "Legit",
        Some("uuid-evil"),
        Some(4),
        OutputKind::Video,
        "mp4",
    );
    let resolved_t4 = get_playlist_group_title(&db, "uuid-evil").unwrap();
    let out4 = promote_task_output(
        &stage("4.mp4"),
        &save_dir,
        &t4,
        resolved_t4.as_deref(),
        template,
        "mp4",
    )
    .unwrap();
    ensure_path_inside_root(&out4, &save_dir).unwrap();

    // 6. Single video without playlist -> "Single Videos"
    let t5 = mk_task("v5", "Solo Clip", None, None, OutputKind::Video, "mp4");
    let out5 = promote_task_output(
        &stage("5.mp4"),
        &save_dir,
        &t5,
        None,
        "{playlist}/{title}",
        "mp4",
    )
    .unwrap();
    assert!(
        out5.to_string_lossy().contains("Single Videos"),
        "got {}",
        out5.display()
    );
    ensure_path_inside_root(&out5, &save_dir).unwrap();

    // 7. Queue reordering must not change original playlist_index
    reorder_queue_tasks(&db, &["v3".into(), "v1".into()]).unwrap();
    let t3_after = get_task(&db, "v3").unwrap();
    assert_eq!(t3_after.playlist_index, Some(3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn group5_shutdown_when_done_debounce_and_safety_guards() {
    use grabber_v3_lib::core::task_manager::{
        CoreEvent, EventSink, ExecutionContext, ExecutionOutcome, TaskExecutor, TaskManager,
        TaskManagerConfig,
    };
    use grabber_v3_lib::db::repository::{
        load_advanced_settings, save_advanced_settings, set_tasks_schedule, transition_task_state,
    };
    use std::sync::{Arc, Mutex};

    struct CollectSink(Arc<Mutex<Vec<CoreEvent>>>);
    impl EventSink for CollectSink {
        fn emit(&self, ev: CoreEvent) {
            self.0.lock().unwrap().push(ev);
        }
    }

    struct FastOkExec(std::path::PathBuf);
    impl TaskExecutor for FastOkExec {
        fn check_link<'a>(
            &'a self,
            _ctx: ExecutionContext,
            _task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async { ExecutionOutcome::Cancelled })
        }
        fn run_download<'a>(
            &'a self,
            _ctx: ExecutionContext,
            task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            let save_dir = self.0.clone();
            Box::pin(async move {
                let p = save_dir.join(format!("{}.mp4", task.id));
                fs::write(&p, b"ok-video").unwrap();
                ExecutionOutcome::DownloadVerified {
                    final_path: p.display().to_string(),
                    total_bytes: 8,
                }
            })
        }
    }

    let dir = TempDir::new().unwrap();
    let appdata = dir.path().join("appdata");
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("downloads");
    fs::create_dir_all(&save_dir).unwrap();

    let events = Arc::new(Mutex::new(Vec::new()));
    let db = Database::open_or_recover(&appdata).unwrap();
    let mut adv = load_advanced_settings(&db).unwrap();
    adv.shutdown_when_done = true;
    save_advanced_settings(&db, &adv).unwrap();

    let mgr = TaskManager::new(
        db.clone(),
        Arc::new(CollectSink(Arc::clone(&events))),
        Arc::new(FastOkExec(save_dir.clone())),
        TaskManagerConfig::new(temp_root.clone(), save_dir.clone()),
    )
    .unwrap();
    mgr.start_scheduler();

    // 1. Even with shutdown_when_done=true, nothing ran yet -> cannot auto-shutdown on boot!
    assert!(!mgr.can_auto_shutdown_now());
    assert!(mgr.arm_auto_shutdown_epoch().is_none());

    // 2. Insert a download + a future scheduled task: once download finishes, scheduled queued
    // task MUST prevent auto-shutdown!
    let td1 = temp_root.join("dl-1");
    let td2 = temp_root.join("sched-2");
    fs::create_dir_all(&td1).unwrap();
    fs::create_dir_all(&td2).unwrap();
    insert_tasks(
        &db,
        &[
            NewTaskParams {
                id: "dl-1".into(),
                url: "https://example.com/1".into(),
                canonical_url: "https://example.com/1".into(),
                media_key: "ex:1".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "Immediate".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: save_dir.display().to_string(),
                temp_dir: td1.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 1,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "sched-2".into(),
                url: "https://example.com/2".into(),
                canonical_url: "https://example.com/2".into(),
                media_key: "ex:2".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "Future Scheduled".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: save_dir.display().to_string(),
                temp_dir: td2.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 1,
                metadata_json: None,
                save_subtitles: false,
            },
        ],
    )
    .unwrap();
    let far_future = chrono::Utc::now().timestamp_millis() + 3_600_000;
    set_tasks_schedule(&db, &["sched-2".into()], Some(far_future)).unwrap();
    mgr.trigger_pump();

    // Wait for dl-1 to finish
    for _ in 0..40 {
        if mgr.get_task("dl-1").unwrap().state == TaskState::Completed {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(mgr.get_task("dl-1").unwrap().state, TaskState::Completed);
    // Scheduled queued task still remains -> CANNOT auto-shutdown!
    assert!(!mgr.can_auto_shutdown_now());
    assert!(mgr.arm_auto_shutdown_epoch().is_none());

    // 3. Cancel the future scheduled task -> now queue is truly done!
    mgr.cancel_task("sched-2").unwrap();
    assert!(mgr.can_auto_shutdown_now());

    // Arm once -> succeeds; second arm -> debounced (None)!
    let epoch = mgr.arm_auto_shutdown_epoch().expect("arms once");
    assert!(mgr.is_auto_shutdown_epoch_valid(epoch));
    assert!(mgr.arm_auto_shutdown_epoch().is_none());

    // 4. Disabling shutdown_when_done mid-session immediately invalidates the armed epoch!
    adv.shutdown_when_done = false;
    save_advanced_settings(&db, &adv).unwrap();
    mgr.apply_advanced_settings(&adv);
    assert!(!mgr.is_auto_shutdown_epoch_valid(epoch));

    // Re-enable, save, re-arm, then add/transition a task -> invalidates epoch safely!
    adv.shutdown_when_done = true;
    save_advanced_settings(&db, &adv).unwrap();
    mgr.apply_advanced_settings(&adv);
    let epoch2 = mgr.arm_auto_shutdown_epoch().expect("re-arms");
    let td3 = temp_root.join("new-3");
    fs::create_dir_all(&td3).unwrap();
    insert_tasks(
        &db,
        &[NewTaskParams {
            id: "new-3".into(),
            url: "https://example.com/3".into(),
            canonical_url: "https://example.com/3".into(),
            media_key: "ex:3".into(),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: TaskState::Paused,
            title: "Paused Item".into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: save_dir.display().to_string(),
            temp_dir: td3.display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 1,
            metadata_json: None,
            save_subtitles: false,
        }],
    )
    .unwrap();
    transition_task_state(&db, "new-3", TaskState::Queued, None, None, None, false).unwrap();
    // Resuming new-3 makes queue active again -> cannot shut down!
    assert!(!mgr.is_auto_shutdown_epoch_valid(epoch2));

    // Setting persists across reopen
    mgr.shutdown();
    drop(db);
    let db_reopened = Database::open_or_recover(&appdata).unwrap();
    assert!(
        load_advanced_settings(&db_reopened)
            .unwrap()
            .shutdown_when_done
    );
}

#[test]
fn group6_macos_bundle_entitlements_and_packaging_scripts_valid() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let project_root = manifest_dir.parent().unwrap();

    let conf = fs::read_to_string(manifest_dir.join("tauri.conf.json")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&conf).unwrap();
    assert_eq!(parsed["version"].as_str(), Some("3.0.0"));
    assert_eq!(
        parsed["bundle"]["macOS"]["hardenedRuntime"].as_bool(),
        Some(true)
    );
    assert_eq!(
        parsed["bundle"]["macOS"]["entitlements"].as_str(),
        Some("entitlements.plist")
    );
    assert!(manifest_dir.join("entitlements.plist").is_file());
    assert!(manifest_dir.join("icons").join("icon.icns").is_file());
    assert!(project_root.join("README.md").is_file());
}

#[test]
fn group7_bounded_header_check_pending_restore_and_rollback() {
    use grabber_v3_lib::db::backup::{
        apply_pending_restore_if_present, create_wal_safe_backup, stage_pending_restore,
        verify_db_file,
    };
    use grabber_v3_lib::db::repository::{get_setting, set_setting};
    use std::io::Write;

    let dir = TempDir::new().unwrap();
    let appdata = dir.path().join("appdata");
    fs::create_dir_all(&appdata).unwrap();

    // 1. Corrupt, truncated, empty, and huge non-SQLite files must fail fast via bounded 16-byte header read.
    let empty_f = dir.path().join("empty.db");
    fs::write(&empty_f, b"").unwrap();
    assert!(!verify_db_file(&empty_f).unwrap());

    let trunc_f = dir.path().join("trunc.db");
    fs::write(&trunc_f, b"SQLite format 3\0short").unwrap();
    assert!(!verify_db_file(&trunc_f).unwrap());

    let large_bad = dir.path().join("large_bad.db");
    {
        let mut f = fs::File::create(&large_bad).unwrap();
        f.write_all(b"NOT_SQLITE_HEAD!").unwrap();
        f.set_len(12 * 1024 * 1024).unwrap(); // 12 MB sparse non-SQLite file
    }
    assert!(!verify_db_file(&large_bad).unwrap());

    let fake_hdr_corrupt = dir.path().join("fake_hdr.db");
    let mut bytes = b"SQLite format 3\0".to_vec();
    bytes.resize(4096, 0xAA);
    fs::write(&fake_hdr_corrupt, &bytes).unwrap();
    assert!(!verify_db_file(&fake_hdr_corrupt).unwrap());

    // 2. Valid DB + backup rotation never collides in same ms & keeps at least one backup.
    let db = Database::open_or_recover(&appdata).unwrap();
    set_setting(&db, "snapshot_marker", "before_change").unwrap();
    let snap_v1 = db.create_backup().unwrap();
    assert!(verify_db_file(&snap_v1).unwrap());
    let exported_v1 = dir.path().join("external_snap_v1.db.bak");
    fs::copy(&snap_v1, &exported_v1).unwrap();

    let b2 = db
        .with_conn(|c| Ok(create_wal_safe_backup(c, db.backup_dir(), 1)?))
        .unwrap();
    assert!(
        verify_db_file(&b2).unwrap(),
        "at least one valid backup must always remain"
    );

    // 3. Stage corrupt backup must be rejected cleanly without writing pending_restore.db.
    assert!(stage_pending_restore(&fake_hdr_corrupt, &appdata).is_err());
    assert!(!appdata.join("pending_restore.db").exists());

    // 4. Modify live DB, write a CORRUPT pending_restore.db manually -> open_or_recover quarantines
    // corrupt pending restore and preserves live DB intact!
    set_setting(&db, "snapshot_marker", "live_v2").unwrap();
    drop(db);
    fs::write(
        appdata.join("pending_restore.db"),
        b"CORRUPT_RESTORE_IMAGE_DATA_TOO_SHORT",
    )
    .unwrap();
    let db_after_bad = Database::open_or_recover(&appdata).unwrap();
    assert_eq!(
        get_setting(&db_after_bad, "snapshot_marker")
            .unwrap()
            .as_deref(),
        Some("live_v2")
    );
    assert!(!appdata.join("pending_restore.db").exists());

    // 5. Stage REAL verified v1 backup -> open_or_recover atomically applies it!
    stage_pending_restore(&exported_v1, &appdata).unwrap();
    drop(db_after_bad);
    let db_restored = Database::open_or_recover(&appdata).unwrap();
    assert_eq!(
        get_setting(&db_restored, "snapshot_marker")
            .unwrap()
            .as_deref(),
        Some("before_change")
    );

    // 6. Simulate interrupted restore leaving pre_restore.tmp while grabber.db missing -> auto-rollback!
    drop(db_restored);
    let pre = appdata.join("grabber.db.pre_restore.tmp");
    fs::rename(appdata.join("grabber.db"), &pre).unwrap();
    assert!(!appdata.join("grabber.db").exists());
    let applied = apply_pending_restore_if_present(&appdata, &appdata.join("grabber.db")).unwrap();
    assert_eq!(applied, None);
    assert!(verify_db_file(&appdata.join("grabber.db")).unwrap());
}

#[test]
fn group8_cookie_acls_symlink_rejection_and_credential_manager() {
    use grabber_v3_lib::core::credentials::{
        count_stored_cookies, import_netscape_cookie_file, remove_stored_cookie_file,
        secrets_cookie_path,
    };

    let dir = TempDir::new().unwrap();
    let secrets = dir.path().join("secrets");
    let src_cookies = dir.path().join("cookies_src.txt");
    fs::write(
        &src_cookies,
        "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t2147483647\tSID\tSecretCookieVal\n",
    )
    .unwrap();

    // 1. Valid import applies restrictive permissions (0700/0600 on Unix/macOS)
    let count = import_netscape_cookie_file(&secrets, &src_cookies).unwrap();
    assert_eq!(count, 1);
    assert_eq!(count_stored_cookies(&secrets), 1);

    let dest = secrets_cookie_path(&secrets);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(&secrets).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            dir_mode, 0o700,
            "secrets dir must be 0700, got {dir_mode:o}"
        );
        assert_eq!(
            file_mode, 0o600,
            "cookies.txt must be 0600, got {file_mode:o}"
        );
    }

    // 2. Remove cleans up stored file cleanly
    remove_stored_cookie_file(&secrets).unwrap();
    assert!(!dest.exists());
    assert_eq!(count_stored_cookies(&secrets), 0);

    // 3. Symlink rejection when importing/removing (skip gracefully if host denies non-admin symlink creation)
    let outside = dir.path().join("outside_secret.txt");
    fs::write(
        &outside,
        "# Netscape HTTP Cookie File\n.a.com\tTRUE\t/\tTRUE\t1\tK\tV\n",
    )
    .unwrap();
    let link_path = dir.path().join("cookie_link.txt");
    #[cfg(windows)]
    let link_created = std::os::windows::fs::symlink_file(&outside, &link_path).is_ok();
    #[cfg(unix)]
    let link_created = std::os::unix::fs::symlink(&outside, &link_path).is_ok();
    if link_created {
        let err = import_netscape_cookie_file(&secrets, &link_path).unwrap_err();
        assert!(
            err.contains("symbolic") || err.contains("reparse"),
            "got {err}"
        );
    }

    // 4. Isolated macOS Keychain roundtrip + delete + idempotent delete (runs on macOS)
    #[cfg(target_os = "macos")]
    {
        use grabber_v3_lib::core::credentials::{
            delete_proxy_credentials, load_proxy_credentials, save_proxy_credentials,
        };
        let test_target = format!("GrabberV3:audit_test_cred_{}", std::process::id());
        let _ = delete_proxy_credentials(&test_target);
        save_proxy_credentials(&test_target, "audit_user", "AuditPass!987").unwrap();
        let loaded = load_proxy_credentials(&test_target).expect("load saved credential");
        assert_eq!(
            loaded,
            ("audit_user".to_string(), "AuditPass!987".to_string())
        );
        delete_proxy_credentials(&test_target).unwrap();
        assert!(load_proxy_credentials(&test_target).is_none());
        delete_proxy_credentials(&test_target).unwrap();
    }
}

#[tokio::test]
async fn group9_http_resume_validation_probe_without_ffprobe_converter_and_tool_swap() {
    use grabber_v3_lib::engines::converter::pick_non_overwriting_output_path;
    use grabber_v3_lib::engines::direct::{
        download_direct, inspect_direct, DirectError, StreamHeaders,
    };
    use grabber_v3_lib::engines::probe::{verify_completed_output, ProbeError, VerifyExpectations};
    use grabber_v3_lib::engines::tools_mgr::{build_http_client_no_proxy, ToolsManager};
    use sha2::{Digest, Sha256};
    use std::io::Write;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_util::sync::CancellationToken;

    let dir = TempDir::new().unwrap();

    // 1. probe_media WITHOUT ffprobe must reject HTML/JSON/corrupt garbage while accepting valid MP4/MP3 headers!
    let fake_html_mp4 = dir.path().join("error_page.mp4");
    fs::write(
        &fake_html_mp4,
        b"<!DOCTYPE html><html><body>Rate limited</body></html>",
    )
    .unwrap();
    let html_err = verify_completed_output(None, &fake_html_mp4, VerifyExpectations::default())
        .await
        .unwrap_err();
    assert!(matches!(html_err, ProbeError::InvalidMedia(_)));

    let fake_trash_mp4 = dir.path().join("garbage.mp4");
    fs::write(
        &fake_trash_mp4,
        b"\xDE\xAD\xBE\xEF\x00\x01\x02\x03not_a_movie",
    )
    .unwrap();
    assert!(matches!(
        verify_completed_output(None, &fake_trash_mp4, VerifyExpectations::default()).await,
        Err(ProbeError::InvalidMedia(_))
    ));

    let valid_mp4 = dir.path().join("valid.mp4");
    fs::write(
        &valid_mp4,
        b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isomiso2",
    )
    .unwrap();
    let ok_info = verify_completed_output(None, &valid_mp4, VerifyExpectations::default())
        .await
        .unwrap();
    assert!(!ok_info.ffprobe_verified);
    assert!(
        ok_info
            .verification_note
            .as_deref()
            .unwrap_or("")
            .contains("FFprobe not installed"),
        "expected reduced-verification notice, got {:?}",
        ok_info.verification_note
    );

    // 2. Same-file case-insensitive conversion protection
    let src_vid = dir.path().join("SampleClip.mp4");
    fs::write(&src_vid, b"source").unwrap();
    let diff_case_dir = std::path::PathBuf::from(dir.path().to_string_lossy().to_ascii_lowercase());
    let picked = pick_non_overwriting_output_path(&src_vid, &diff_case_dir, "mp4").unwrap();
    assert_ne!(
        picked.to_string_lossy().to_ascii_lowercase(),
        src_vid.to_string_lossy().to_ascii_lowercase()
    );
    assert!(picked.to_string_lossy().contains("(converted)"));

    // 3. Direct HTTP: reject HTML GET response, reject wrong Content-Range start byte on 206, and handle Last-Modified mismatch cleanly!
    let full_bytes: Vec<u8> = b"\x00\x00\x00\x18ftypisom"
        .iter()
        .copied()
        .chain((0..2048u32).map(|i| (i % 251) as u8))
        .collect();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let body_clone = full_bytes.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let data = body_clone.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first = req.lines().next().unwrap_or("");
                let method = first.split_whitespace().next().unwrap_or("GET");
                let path = first.split_whitespace().nth(1).unwrap_or("/");
                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nLast-Modified: Mon, 20 Dec 2026 00:00:00 GMT\r\n\r\n",
                        data.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    return;
                }
                match path {
                    "/bad_range.mp4" => {
                        // Buggy proxy answers 206 with start=0 even though client asked for bytes=100-
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nContent-Range: bytes 0-{}/{}\r\n\r\n",
                            data.len(),
                            data.len() - 1,
                            data.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&data).await;
                    }
                    "/html_on_get.mp4" => {
                        let b = b"<html>Rate limit login</html>";
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n",
                            b.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(b).await;
                    }
                    "/fallback_200.mp4" => {
                        // Server ignores Range and answers HTTP 200 with full file
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\n\r\n",
                            data.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&data).await;
                    }
                    _ => {}
                }
            });
        }
    });

    let client = build_http_client_no_proxy(5).unwrap();

    // 3a. Wrong Content-Range start must fail instead of seeking & corrupting
    let info_bad = inspect_direct(
        &client,
        &format!("http://{addr}/bad_range.mp4"),
        &StreamHeaders::default(),
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    let part_bad = dir.path().join("bad_range.part");
    fs::write(&part_bad, &full_bytes[..100]).unwrap();
    fs::write(
        format!("{}.meta.json", part_bad.display()),
        serde_json::json!({
            "url": info_bad.url,
            "etag": "",
            "last_modified": "Mon, 20 Dec 2026 00:00:00 GMT",
            "total_bytes": full_bytes.len(),
        })
        .to_string(),
    )
    .unwrap();
    let err_range = download_direct(
        &client,
        &info_bad,
        &part_bad,
        &StreamHeaders::default(),
        CancellationToken::new(),
        || 0,
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err_range, DirectError::Invalid(_)),
        "expected Invalid range error, got {err_range:?}"
    );

    // 3b. HTML returned on GET must be rejected as NotMedia
    let info_html = inspect_direct(
        &client,
        &format!("http://{addr}/html_on_get.mp4"),
        &StreamHeaders::default(),
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    let part_html = dir.path().join("html_get.part");
    let err_html = download_direct(
        &client,
        &info_html,
        &part_html,
        &StreamHeaders::default(),
        CancellationToken::new(),
        || 0,
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(matches!(err_html, DirectError::NotMedia));

    // 3c. HTTP 200 fallback when partial had different Last-Modified restarts cleanly from 0
    let info_200 = inspect_direct(
        &client,
        &format!("http://{addr}/fallback_200.mp4"),
        &StreamHeaders::default(),
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    let part_200 = dir.path().join("fallback_200.part");
    fs::write(&part_200, b"OLD_STALE_BYTES_FROM_OTHER_VERSION").unwrap();
    fs::write(
        format!("{}.meta.json", part_200.display()),
        serde_json::json!({
            "url": info_200.url,
            "etag": "",
            "last_modified": "Fri, 01 Jan 2020 00:00:00 GMT",
            "total_bytes": full_bytes.len(),
        })
        .to_string(),
    )
    .unwrap();
    let (written, resumed) = download_direct(
        &client,
        &info_200,
        &part_200,
        &StreamHeaders::default(),
        CancellationToken::new(),
        || 0,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resumed, 0);
    assert_eq!(written as usize, full_bytes.len());
    assert_eq!(fs::read(&part_200).unwrap(), full_bytes);

    // 4. Incomplete zip archive lacking ffprobe must preserve existing FFmpeg+FFprobe pair!
    let tools_dir = dir.path().join("tools");
    fs::create_dir_all(&tools_dir).unwrap();
    let ff_bin = tools_dir.join(if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    });
    let fp_bin = tools_dir.join(if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    });
    fs::write(&ff_bin, b"KEEP-FFMPEG").unwrap();
    fs::write(&fp_bin, b"KEEP-FFPROBE").unwrap();

    let incomplete_zip = {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            zw.start_file("bin/ffmpeg.exe", zip::write::SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"NEW-ONLY-FFMPEG").unwrap();
            zw.finish().unwrap();
        }
        cursor.into_inner()
    };
    let mut hasher = Sha256::new();
    hasher.update(&incomplete_zip);
    let zip_sha = hex::encode(hasher.finalize());

    let l2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a2 = l2.local_addr().unwrap();
    let zb = incomplete_zip.clone();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = l2.accept().await {
            let mut b = [0u8; 1024];
            let _ = s.read(&mut b).await;
            let h = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", zb.len());
            let _ = s.write_all(h.as_bytes()).await;
            let _ = s.write_all(&zb).await;
        }
    });
    let tm = ToolsManager::new(tools_dir.clone(), Arc::new(AtomicUsize::new(0)));
    assert!(tm
        .install_pinned_ffmpeg_from(&client, &format!("http://{a2}/bad.zip"), &zip_sha, "bad")
        .await
        .is_err());
    assert_eq!(fs::read(&ff_bin).unwrap(), b"KEEP-FFMPEG");
    assert_eq!(fs::read(&fp_bin).unwrap(), b"KEEP-FFPROBE");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn group10_worker_panic_concurrent_cancel_pause_and_duplicate_pump_safety() {
    use grabber_v3_lib::core::task_manager::{
        CoreEvent, EventSink, ExecutionContext, ExecutionOutcome, TaskExecutor, TaskManager,
        TaskManagerConfig,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    struct NoopSink;
    impl EventSink for NoopSink {
        fn emit(&self, _event: CoreEvent) {}
    }

    struct ChaosExec {
        save_dir: std::path::PathBuf,
        dl_invocations: Arc<AtomicUsize>,
    }

    impl TaskExecutor for ChaosExec {
        fn check_link<'a>(
            &'a self,
            ctx: ExecutionContext,
            task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async move {
                if task.id == "panic-check" {
                    panic!("simulated check worker panic!");
                }
                if task.id == "slow-start-cancel" {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    if ctx.cancel_token.is_cancelled() {
                        return ExecutionOutcome::Cancelled;
                    }
                }
                ExecutionOutcome::CheckedReady {
                    title: Some(task.title),
                    uploader: None,
                    thumbnail_url: None,
                    duration_secs: Some(10),
                    metadata_json: None,
                }
            })
        }

        fn run_download<'a>(
            &'a self,
            ctx: ExecutionContext,
            task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            let save_dir = self.save_dir.clone();
            let dl_invocations = Arc::clone(&self.dl_invocations);
            Box::pin(async move {
                if task.id == "panic-dl" {
                    panic!("simulated download worker panic!");
                }
                if task.id == "dup-pump" {
                    dl_invocations.fetch_add(1, Ordering::SeqCst);
                }
                if task.id == "concurrent-cancel" || task.id == "pause-startup" {
                    for _ in 0..30 {
                        if ctx.cancel_token.is_cancelled() {
                            return ExecutionOutcome::Cancelled;
                        }
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                }
                let out = save_dir.join(format!("{}.mp4", task.id));
                fs::write(&out, b"\x00\x00\x00\x18ftypisom").unwrap();
                ExecutionOutcome::DownloadVerified {
                    final_path: out.display().to_string(),
                    total_bytes: 12,
                }
            })
        }
    }

    let dir = TempDir::new().unwrap();
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("downloads");
    fs::create_dir_all(&save_dir).unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();

    let dl_invocations = Arc::new(AtomicUsize::new(0));
    let active_jobs = Arc::new(AtomicUsize::new(0));
    let exec = Arc::new(ChaosExec {
        save_dir: save_dir.clone(),
        dl_invocations: Arc::clone(&dl_invocations),
    });
    let mgr = TaskManager::new(
        db.clone(),
        Arc::new(NoopSink),
        exec,
        TaskManagerConfig::new(temp_root.clone(), save_dir.clone()),
    )
    .unwrap();
    let _ = active_jobs;
    mgr.start_scheduler();

    let mk = |id: &str, state: TaskState| {
        let td = temp_root.join(id);
        fs::create_dir_all(&td).unwrap();
        NewTaskParams {
            id: id.into(),
            url: format!("https://example.com/{id}"),
            canonical_url: format!("https://example.com/{id}"),
            media_key: format!("ex:{id}"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: state,
            title: id.into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: save_dir.display().to_string(),
            temp_dir: td.display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 0,
            metadata_json: None,
            save_subtitles: false,
        }
    };

    insert_tasks(
        &db,
        &[
            mk("panic-check", TaskState::WaitingToCheck),
            mk("panic-dl", TaskState::Queued),
            mk("dup-pump", TaskState::Queued),
        ],
    )
    .unwrap();

    // Duplicate concurrent queue-pump bursts must NEVER double-spawn dup-pump!
    for _ in 0..8 {
        mgr.pump_once();
    }

    for _ in 0..60 {
        let c_st = mgr.get_task("panic-check").unwrap().state;
        let d_st = mgr.get_task("panic-dl").unwrap().state;
        let ok_st = mgr.get_task("dup-pump").unwrap().state;
        if c_st == TaskState::Failed && d_st == TaskState::Failed && ok_st == TaskState::Completed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    assert_eq!(
        mgr.get_task("panic-check").unwrap().state,
        TaskState::Failed
    );
    assert_eq!(
        mgr.get_task("panic-check").unwrap().error_code.as_deref(),
        Some("worker_aborted")
    );
    assert_eq!(mgr.get_task("panic-dl").unwrap().state, TaskState::Failed);
    assert_eq!(
        mgr.get_task("panic-dl").unwrap().error_code.as_deref(),
        Some("worker_aborted")
    );
    assert_eq!(
        mgr.get_task("dup-pump").unwrap().state,
        TaskState::Completed
    );
    assert_eq!(
        dl_invocations.load(Ordering::SeqCst),
        1,
        "dup-pump must execute exactly once"
    );
    assert_eq!(mgr.active_job_counter().load(Ordering::SeqCst), 0);

    // Cancel during check startup + pause while starting + two simultaneous cancels
    insert_tasks(
        &db,
        &[
            mk("slow-start-cancel", TaskState::WaitingToCheck),
            mk("concurrent-cancel", TaskState::Queued),
            mk("pause-startup", TaskState::Queued),
        ],
    )
    .unwrap();
    mgr.pump_once();
    tokio::time::sleep(Duration::from_millis(30)).await;

    // Two concurrent cancels on same task
    let m1 = Arc::clone(&mgr);
    let m2 = Arc::clone(&mgr);
    let (r1, r2) = tokio::join!(
        tokio::task::spawn_blocking(move || m1.cancel_task("concurrent-cancel")),
        tokio::task::spawn_blocking(move || m2.cancel_task("concurrent-cancel")),
    );
    assert!(r1.unwrap().is_ok());
    assert!(r2.unwrap().is_ok());
    assert_eq!(
        mgr.get_task("concurrent-cancel").unwrap().state,
        TaskState::Cancelled
    );
    assert!(!temp_root.join("concurrent-cancel").exists());

    assert_eq!(
        mgr.cancel_task("slow-start-cancel").unwrap().state,
        TaskState::Cancelled
    );
    let paused_res = mgr.pause_task("pause-startup").unwrap();
    assert_eq!(paused_res.state, TaskState::Paused);

    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(mgr.active_job_counter().load(Ordering::SeqCst), 0);

    // Completed task still rejects cancel cleanly
    assert!(mgr.cancel_task("dup-pump").is_err());

    mgr.shutdown();
}

#[tokio::test]
async fn sec3_1_retry_scheduling_respects_concurrency_limits_and_schedule_windows() {
    use chrono::Datelike;
    use grabber_v3_lib::core::scheduler::select_fair_downloads_with_retries;
    use grabber_v3_lib::core::task_manager::{
        CoreEvent, EventSink, ExecutionContext, ExecutionOutcome, TaskExecutor, TaskManager,
        TaskManagerConfig,
    };
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    // 1. Unit check: select_fair_downloads_with_retries obeys backoff timestamps,
    //    scheduled_start_at, and max_concurrent_downloads.
    let dir = TempDir::new().unwrap();
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("downloads");
    fs::create_dir_all(&save_dir).unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();

    let mk = |id: &str, state: TaskState, retry_count: i64| {
        let td = temp_root.join(id);
        fs::create_dir_all(&td).unwrap();
        let _ = retry_count;
        NewTaskParams {
            id: id.into(),
            url: format!("https://example.com/{id}"),
            canonical_url: format!("https://example.com/{id}"),
            media_key: format!("ex:{id}"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: state,
            title: id.into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: save_dir.display().to_string(),
            temp_dir: td.display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 2,
            metadata_json: None,
            save_subtitles: false,
        }
    };

    insert_tasks(
        &db,
        &[
            mk("r1", TaskState::Retrying, 1),
            mk("r2", TaskState::Retrying, 1),
            mk("r3-future", TaskState::Retrying, 1),
        ],
    )
    .unwrap();
    let now_ms = 1_700_000_000_000i64;
    set_tasks_schedule(&db, &["r3-future".into()], Some(now_ms + 60_000)).unwrap();
    let mut retry_map = HashMap::new();
    retry_map.insert("r1".to_string(), now_ms - 10);
    retry_map.insert("r2".to_string(), now_ms + 5_000);
    retry_map.insert("r3-future".to_string(), now_ms - 10);

    let all_tasks = list_tasks(&db, false).unwrap();
    assert_eq!(
        select_fair_downloads_with_retries(&all_tasks, 1, now_ms, Some(&retry_map)),
        vec!["r1".to_string()],
        "only ready retry within backoff and schedule window should be selected"
    );
    assert_eq!(
        select_fair_downloads_with_retries(&all_tasks, 1, now_ms + 10_000, Some(&retry_map)),
        vec!["r1".to_string()],
        "max_concurrent_downloads=1 must cap simultaneous retries"
    );
    assert_eq!(
        select_fair_downloads_with_retries(&all_tasks, 2, now_ms + 10_000, Some(&retry_map)),
        vec!["r1".to_string(), "r2".to_string()],
        "r3-future must remain blocked by scheduled_start_at"
    );

    // 2. Integration check: live TaskManager routes retries through central pump_once()
    //    without exceeding max_concurrent_downloads = 1.
    struct NoopSink;
    impl EventSink for NoopSink {
        fn emit(&self, _event: CoreEvent) {}
    }
    struct RetryExec {
        save_dir: std::path::PathBuf,
        current_active: Arc<AtomicUsize>,
        peak_active: Arc<AtomicUsize>,
        attempts: Arc<Mutex<HashMap<String, usize>>>,
    }
    impl TaskExecutor for RetryExec {
        fn check_link<'a>(
            &'a self,
            _ctx: ExecutionContext,
            task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async move {
                ExecutionOutcome::CheckedReady {
                    title: Some(task.title),
                    uploader: None,
                    thumbnail_url: None,
                    duration_secs: Some(5),
                    metadata_json: None,
                }
            })
        }
        fn run_download<'a>(
            &'a self,
            _ctx: ExecutionContext,
            task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            let save_dir = self.save_dir.clone();
            let current_active = Arc::clone(&self.current_active);
            let peak_active = Arc::clone(&self.peak_active);
            let attempts = Arc::clone(&self.attempts);
            Box::pin(async move {
                let now_act = current_active.fetch_add(1, Ordering::SeqCst) + 1;
                peak_active.fetch_max(now_act, Ordering::SeqCst);
                let try_no = {
                    let mut map = attempts.lock().unwrap();
                    let c = map.entry(task.id.clone()).or_insert(0);
                    *c += 1;
                    *c
                };
                tokio::time::sleep(Duration::from_millis(80)).await;
                current_active.fetch_sub(1, Ordering::SeqCst);
                if try_no == 1 {
                    ExecutionOutcome::Failed {
                        code: "network_timeout".into(),
                        message: "transient".into(),
                        details: "simulated transient failure".into(),
                        retryable: true,
                    }
                } else {
                    let out = save_dir.join(format!("{}.mp4", task.id));
                    fs::write(&out, b"\x00\x00\x00\x18ftypisom").unwrap();
                    ExecutionOutcome::DownloadVerified {
                        final_path: out.display().to_string(),
                        total_bytes: 12,
                    }
                }
            })
        }
    }

    use std::sync::Mutex;
    let dir2 = TempDir::new().unwrap();
    let tr2 = dir2.path().join("temp");
    let sd2 = dir2.path().join("dl");
    fs::create_dir_all(&sd2).unwrap();
    let db2 = Database::open_or_recover(&dir2.path().join("appdata")).unwrap();
    let current_active = Arc::new(AtomicUsize::new(0));
    let peak_active = Arc::new(AtomicUsize::new(0));
    let attempts = Arc::new(Mutex::new(HashMap::new()));
    let exec2 = Arc::new(RetryExec {
        save_dir: sd2.clone(),
        current_active,
        peak_active: Arc::clone(&peak_active),
        attempts,
    });
    let mut cfg = TaskManagerConfig::new(tr2.clone(), sd2.clone());
    cfg.scheduler.max_concurrent_downloads = 1;
    let mgr = TaskManager::new(db2.clone(), Arc::new(NoopSink), exec2, cfg).unwrap();
    let adv = AdvancedSettings {
        max_concurrent_downloads: 1,
        retry_delay_secs: 1,
        max_retries: 2,
        ..Default::default()
    };
    mgr.apply_advanced_settings(&adv);
    mgr.start_scheduler();

    let mk2 = |id: &str| {
        let td = tr2.join(id);
        fs::create_dir_all(&td).unwrap();
        NewTaskParams {
            id: id.into(),
            url: format!("https://example.com/{id}"),
            canonical_url: format!("https://example.com/{id}"),
            media_key: format!("ex:{id}"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: TaskState::Queued,
            title: id.into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: sd2.display().to_string(),
            temp_dir: td.display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 2,
            metadata_json: None,
            save_subtitles: false,
        }
    };
    insert_tasks(&db2, &[mk2("rt-a"), mk2("rt-b")]).unwrap();
    mgr.trigger_pump();

    for _ in 0..80 {
        let a = mgr.get_task("rt-a").unwrap().state;
        let b = mgr.get_task("rt-b").unwrap().state;
        if a == TaskState::Completed && b == TaskState::Completed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }

    assert_eq!(mgr.get_task("rt-a").unwrap().state, TaskState::Completed);
    assert_eq!(mgr.get_task("rt-b").unwrap().state, TaskState::Completed);
    assert_eq!(
        peak_active.load(Ordering::SeqCst),
        1,
        "retries re-entering central scheduler must never exceed max_concurrent_downloads=1"
    );

    // 3. Schedule window restriction blocks Retrying tasks when window is closed.
    let today_sun0 = chrono::Local::now().weekday().num_days_from_sunday() as u8;
    let other_day = (today_sun0 + 2) % 7;
    mgr.apply_advanced_settings(&AdvancedSettings {
        schedule_window_enabled: true,
        schedule_start_hhmm: "00:00".into(),
        schedule_end_hhmm: "23:59".into(),
        schedule_days: vec![other_day],
        pause_outside_window: false,
        ..adv.clone()
    });
    insert_tasks(&db2, &[mk2("blocked-retry")]).unwrap();
    grabber_v3_lib::db::repository::transition_task_state(
        &db2,
        "blocked-retry",
        TaskState::Downloading,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    grabber_v3_lib::db::repository::transition_task_state(
        &db2,
        "blocked-retry",
        TaskState::Retrying,
        None,
        None,
        None,
        true,
    )
    .unwrap();
    mgr.pump_once();
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(
        mgr.get_task("blocked-retry").unwrap().state,
        TaskState::Retrying,
        "retry must not launch outside recurring schedule window"
    );

    mgr.shutdown();
}

#[tokio::test]
async fn sec3_2_queue_finished_and_shutdown_respect_paused_retrying_and_scheduled_tasks() {
    use grabber_v3_lib::core::task_manager::{
        CoreEvent, EventSink, ExecutionContext, ExecutionOutcome, TaskExecutor, TaskManager,
        TaskManagerConfig,
    };
    use grabber_v3_lib::db::repository::transition_task_state;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    struct CaptureSink {
        events: Arc<Mutex<Vec<CoreEvent>>>,
    }
    impl EventSink for CaptureSink {
        fn emit(&self, event: CoreEvent) {
            self.events.lock().unwrap().push(event);
        }
    }
    struct FastExec {
        save_dir: std::path::PathBuf,
    }
    impl TaskExecutor for FastExec {
        fn check_link<'a>(
            &'a self,
            _ctx: ExecutionContext,
            task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async move {
                ExecutionOutcome::CheckedReady {
                    title: Some(task.title),
                    uploader: None,
                    thumbnail_url: None,
                    duration_secs: Some(3),
                    metadata_json: None,
                }
            })
        }
        fn run_download<'a>(
            &'a self,
            _ctx: ExecutionContext,
            task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            let save_dir = self.save_dir.clone();
            Box::pin(async move {
                let out = save_dir.join(format!("{}.mp4", task.id));
                fs::write(&out, b"\x00\x00\x00\x18ftypisom").unwrap();
                ExecutionOutcome::DownloadVerified {
                    final_path: out.display().to_string(),
                    total_bytes: 12,
                }
            })
        }
    }

    let dir = TempDir::new().unwrap();
    let tr = dir.path().join("temp");
    let sd = dir.path().join("dl");
    fs::create_dir_all(&sd).unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::new(CaptureSink {
        events: Arc::clone(&events),
    });
    let exec = Arc::new(FastExec {
        save_dir: sd.clone(),
    });
    let mgr = TaskManager::new(
        db.clone(),
        sink,
        exec,
        TaskManagerConfig::new(tr.clone(), sd.clone()),
    )
    .unwrap();
    mgr.apply_advanced_settings(&AdvancedSettings {
        shutdown_when_done: true,
        ..Default::default()
    });
    mgr.start_scheduler();

    let mk = |id: &str, state: TaskState| {
        let td = tr.join(id);
        fs::create_dir_all(&td).unwrap();
        NewTaskParams {
            id: id.into(),
            url: format!("https://example.com/{id}"),
            canonical_url: format!("https://example.com/{id}"),
            media_key: format!("ex:{id}"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: state,
            title: id.into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: sd.display().to_string(),
            temp_dir: td.display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 1,
            metadata_json: None,
            save_subtitles: false,
        }
    };

    // Active download alongside a Paused task: finishing active task MUST NOT fire QueueFinished!
    insert_tasks(
        &db,
        &[
            mk("done-1", TaskState::Queued),
            mk("paused-1", TaskState::Paused),
        ],
    )
    .unwrap();
    mgr.trigger_pump();
    for _ in 0..40 {
        if mgr.get_task("done-1").unwrap().state == TaskState::Completed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    assert_eq!(mgr.get_task("done-1").unwrap().state, TaskState::Completed);
    assert!(
        !mgr.can_auto_shutdown_now(),
        "Paused task must block auto-shutdown"
    );
    assert!(mgr.arm_auto_shutdown_epoch().is_none());
    assert!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, CoreEvent::QueueFinished { .. })),
        "QueueFinished must not emit while Paused task exists"
    );

    // Cancel paused-1 -> still blocked if a delayed Retrying task exists
    mgr.cancel_task("paused-1").unwrap();
    assert!(mgr.can_auto_shutdown_now());
    insert_tasks(&db, &[mk("retry-1", TaskState::Queued)]).unwrap();
    transition_task_state(
        &db,
        "retry-1",
        TaskState::Downloading,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    transition_task_state(&db, "retry-1", TaskState::Retrying, None, None, None, true).unwrap();
    assert!(
        !mgr.can_auto_shutdown_now(),
        "Retrying task must block auto-shutdown"
    );

    // Cancel retry-1 -> now queue is truly finished!
    mgr.cancel_task("retry-1").unwrap();
    assert!(mgr.can_auto_shutdown_now());
    assert!(
        events.lock().unwrap().iter().any(|e| matches!(
            e,
            CoreEvent::QueueFinished {
                shutdown_when_done: true,
                ..
            }
        )),
        "QueueFinished must fire once last unfinished task is resolved"
    );

    mgr.shutdown();
}

#[tokio::test]
async fn finding14_bounded_process_pipes_survive_huge_line_and_high_throughput() {
    use grabber_v3_lib::core::process::{spawn_in_job, OutputLine};

    let py = if cfg!(unix) { "python3" } else { "python" };
    let script = "print('A' * 130000); [print(f'LINE_{i}') for i in range(1, 301)]";
    let mut spawned =
        spawn_in_job(py, &["-c".to_string(), script.to_string()], None).expect("spawn_in_job");

    let collector = tokio::spawn(async move {
        let mut line_count = 0usize;
        let mut max_line_len = 0usize;
        while let Some(ev) = spawned.output_rx.recv().await {
            match ev {
                OutputLine::Stdout(line) | OutputLine::Stderr(line) => {
                    line_count += 1;
                    max_line_len = max_line_len.max(line.len());
                }
            }
        }
        let exit = spawned.handle.wait_blocking();
        (line_count, max_line_len, exit)
    });

    let (count, max_len, exit) =
        tokio::time::timeout(std::time::Duration::from_secs(20), collector)
            .await
            .expect("bounded reader must complete without deadlock")
            .unwrap();

    assert!(exit.success);
    assert_eq!(exit.exit_code, 0);
    assert!(count >= 301, "expected at least 301 lines, got {count}");
    assert!(
        max_len <= 64 * 1024,
        "single line exceeded 64 KB cap: {max_len}"
    );
}

#[tokio::test]
async fn finding14_json_pipe_limit_preserves_large_single_line_json_payload() {
    use grabber_v3_lib::core::process::{spawn_in_job_with_limit, OutputLine, JSON_MAX_LINE_BYTES};

    // Regression guard: yt-dlp --dump-single-json routinely emits >160 KB on a single line.
    // Using JSON_MAX_LINE_BYTES must preserve valid JSON without truncating.
    let py = if cfg!(unix) { "python3" } else { "python" };
    let script = "import json; print(json.dumps({'id': 'vid123', 'payload': 'X' * 175000}))";
    let mut spawned = spawn_in_job_with_limit(
        py,
        &["-c".to_string(), script.to_string()],
        None,
        JSON_MAX_LINE_BYTES,
    )
    .expect("spawn_in_job_with_limit");

    let mut out = String::new();
    while let Some(ev) = spawned.output_rx.recv().await {
        if let OutputLine::Stdout(line) = ev {
            out.push_str(&line);
        }
    }
    let exit = spawned.handle.wait_blocking();
    assert!(exit.success);
    assert!(
        out.len() > 175_000,
        "expected >175 KB line, got {}",
        out.len()
    );
    let parsed: serde_json::Value =
        serde_json::from_str(&out).expect("large single-line JSON must parse without truncation");
    assert_eq!(parsed.get("id").and_then(|v| v.as_str()), Some("vid123"));
}

#[tokio::test]
async fn finding15_tools_mutation_flag_blocks_worker_launch_and_rejects_active_swap() {
    use grabber_v3_lib::core::task_manager::{
        CoreEvent, EventSink, ExecutionContext, ExecutionOutcome, TaskExecutor, TaskManager,
        TaskManagerConfig,
    };
    use grabber_v3_lib::engines::tools_mgr::{ToolError, ToolsManager};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    struct NoopSink;
    impl EventSink for NoopSink {
        fn emit(&self, _event: CoreEvent) {}
    }
    struct DummyExec {
        save_dir: std::path::PathBuf,
    }
    impl TaskExecutor for DummyExec {
        fn check_link<'a>(
            &'a self,
            _ctx: ExecutionContext,
            task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async move {
                ExecutionOutcome::CheckedReady {
                    title: Some(task.title),
                    uploader: None,
                    thumbnail_url: None,
                    duration_secs: Some(5),
                    metadata_json: None,
                }
            })
        }
        fn run_download<'a>(
            &'a self,
            _ctx: ExecutionContext,
            task: grabber_v3_lib::db::repository::TaskRecord,
        ) -> grabber_v3_lib::core::task_manager::BoxFuture<'a, ExecutionOutcome> {
            let save_dir = self.save_dir.clone();
            Box::pin(async move {
                let out = save_dir.join(format!("{}.mp4", task.id));
                fs::write(&out, b"\x00\x00\x00\x18ftypisom").unwrap();
                ExecutionOutcome::DownloadVerified {
                    final_path: out.display().to_string(),
                    total_bytes: 12,
                }
            })
        }
    }

    let dir = TempDir::new().unwrap();
    let tr = dir.path().join("temp");
    let sd = dir.path().join("dl");
    let td_tools = dir.path().join("tools");
    fs::create_dir_all(&sd).unwrap();
    fs::create_dir_all(&td_tools).unwrap();

    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let shared_mutating = Arc::new(AtomicBool::new(false));
    let exec = Arc::new(DummyExec {
        save_dir: sd.clone(),
    });
    let mut cfg = TaskManagerConfig::new(tr.clone(), sd.clone())
        .with_tools_mutation_flag(Arc::clone(&shared_mutating));
    cfg.scheduler.max_concurrent_downloads = 2;

    let mgr = TaskManager::new(db.clone(), Arc::new(NoopSink), exec, cfg).unwrap();
    let tools = ToolsManager::new(td_tools, mgr.active_job_counter())
        .with_mutation_flag(Arc::clone(&shared_mutating));

    // 1. While tools_mutating is true, queued work must NOT launch.
    shared_mutating.store(true, Ordering::SeqCst);
    let task_td = tr.join("swap-blocked");
    fs::create_dir_all(&task_td).unwrap();
    insert_tasks(
        &db,
        &[NewTaskParams {
            id: "swap-blocked".into(),
            url: "https://example.com/swap".into(),
            canonical_url: "https://example.com/swap".into(),
            media_key: "ex:swap".into(),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: TaskState::Queued,
            title: "Swap Blocked".into(),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: sd.display().to_string(),
            temp_dir: task_td.display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 1,
            metadata_json: None,
            save_subtitles: false,
        }],
    )
    .unwrap();
    mgr.pump_once();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(mgr.active_job_counter().load(Ordering::SeqCst), 0);
    assert_eq!(
        mgr.get_task("swap-blocked").unwrap().state,
        TaskState::Queued
    );

    // 2. Active jobs running must reject tool rollback/update and always clear mutation_flag after.
    mgr.active_job_counter().fetch_add(1, Ordering::SeqCst);
    shared_mutating.store(false, Ordering::SeqCst);
    let rollback_err = tools.rollback_ytdlp().unwrap_err();
    assert!(
        matches!(rollback_err, ToolError::JobsActive(1)),
        "expected ToolError::JobsActive(1), got {rollback_err:?}"
    );
    assert!(
        !shared_mutating.load(Ordering::SeqCst),
        "mutation flag must always be reset on drop"
    );
    mgr.active_job_counter().fetch_sub(1, Ordering::SeqCst);

    // 3. Once active jobs == 0 and mutation ends, worker launches cleanly.
    mgr.pump_once();
    for _ in 0..40 {
        if mgr.get_task("swap-blocked").unwrap().state == TaskState::Completed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    assert_eq!(
        mgr.get_task("swap-blocked").unwrap().state,
        TaskState::Completed
    );

    mgr.shutdown();
}
