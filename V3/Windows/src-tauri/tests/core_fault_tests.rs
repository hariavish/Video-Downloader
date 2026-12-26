use grabber_v3_lib::core::process_win::{spawn_in_job, OutputLine};
use grabber_v3_lib::core::scheduler::select_fair_downloads;
use grabber_v3_lib::core::scheduler::SchedulerLimits;
use grabber_v3_lib::core::security::{
    ensure_path_inside_root, ensure_safe_to_open, redact_secrets, sanitize_filename_stem,
    validate_download_url, validate_ytdlp_extra_args,
};
use grabber_v3_lib::core::state_machine::TaskState;
use grabber_v3_lib::core::task_manager::{
    AddTaskInput, BoxFuture, CoreEvent, EventSink, ExecutionContext, ExecutionOutcome,
    TaskExecutor, TaskManager, TaskManagerConfig,
};
use grabber_v3_lib::core::watchdog::WatchdogConfig;
use grabber_v3_lib::db::repository::{self, EngineKind, NewTaskParams, OutputKind, TaskRecord};
use grabber_v3_lib::db::{Database, DbRecoveryStatus};
use std::fs;
use std::path::Path;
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

    fn snapshot(&self) -> Vec<CoreEvent> {
        self.events.lock().unwrap().clone()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: CoreEvent) {
        self.events.lock().unwrap().push(event);
    }
}

fn make_sample_task(
    id: &str,
    temp_root: &Path,
    save_dir: &Path,
    state: TaskState,
) -> NewTaskParams {
    let temp_dir = temp_root.join(id);
    fs::create_dir_all(&temp_dir).unwrap();
    NewTaskParams {
        id: id.to_string(),
        url: format!("https://example.com/watch?v={id}"),
        canonical_url: format!("https://example.com/watch?v={id}"),
        media_key: format!("example:{id}"),
        output_kind: OutputKind::Video,
        engine: EngineKind::Ytdlp,
        initial_state: state,
        title: format!("Video {id}"),
        uploader: Some("Channel".to_string()),
        thumbnail_url: None,
        duration_secs: Some(120),
        quality: "1080p".to_string(),
        format_ext: "mp4".to_string(),
        save_dir: save_dir.display().to_string(),
        temp_dir: temp_dir.display().to_string(),
        playlist_group_id: None,
        playlist_index: None,
        max_retries: 2,
        metadata_json: None,
        save_subtitles: false,
    }
}

#[test]
fn state_machine_enforces_all_valid_and_rejects_invalid_transitions() {
    use TaskState::*;

    let all = [
        WaitingToCheck,
        Checking,
        Ready,
        Queued,
        Downloading,
        Processing,
        Completed,
        Paused,
        Retrying,
        Failed,
        Cancelled,
        Removed,
    ];

    // Valid transitions sample & critical rules
    assert_eq!(WaitingToCheck.transition_to(Checking), Ok(Checking));
    assert_eq!(Checking.transition_to(Ready), Ok(Ready));
    assert_eq!(Ready.transition_to(Queued), Ok(Queued));
    assert_eq!(Ready.transition_to(Cancelled), Ok(Cancelled));
    assert_eq!(Queued.transition_to(Downloading), Ok(Downloading));
    assert_eq!(Downloading.transition_to(Processing), Ok(Processing));
    assert_eq!(Processing.transition_to(Completed), Ok(Completed));
    assert_eq!(Downloading.transition_to(Paused), Ok(Paused));
    assert_eq!(Paused.transition_to(Queued), Ok(Queued));
    assert_eq!(Removed.transition_to(Paused), Ok(Paused));

    // Critical forbidden transitions
    assert!(Processing.transition_to(Paused).is_err());
    assert!(Completed.transition_to(Queued).is_err());
    assert!(Completed.transition_to(Removed).is_err());
    assert!(Ready.transition_to(Downloading).is_err());
    assert!(WaitingToCheck.transition_to(Completed).is_err());
    assert!(Paused.transition_to(Completed).is_err());

    // Roundtrip DB string mapping for every state
    for s in all {
        assert_eq!(TaskState::from_db_str(s.as_db_str()), Some(s));
    }
}

#[test]
fn security_guards_block_injection_traversal_and_executables() {
    // URL validation
    assert!(validate_download_url("https://example.com/watch?v=1").is_ok());
    assert!(validate_download_url("http://127.0.0.1:8080/video.mp4").is_ok());
    assert!(validate_download_url("--exec=calc").is_err());
    assert!(validate_download_url("-o /tmp/x").is_err());
    assert!(validate_download_url("javascript:alert(1)").is_err());
    assert!(validate_download_url("file:///C:/Windows/win.ini").is_err());
    assert!(validate_download_url("https://example.com/a b").is_err());
    assert!(validate_download_url("").is_err());

    // Filename sanitization
    let sanitized = sanitize_filename_stem("..\\../evil:title*?.mp4");
    assert!(!sanitized.contains(".."));
    assert!(!sanitized.contains('/') && !sanitized.contains('\\') && !sanitized.contains(':'));
    assert_eq!(sanitized, "____evil_title__.mp4");
    assert_eq!(sanitize_filename_stem("CON"), "_CON");
    assert_eq!(sanitize_filename_stem("   ... "), "video");

    // Path containment (prevents Grabber-other sibling bypass)
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("Grabber");
    let sibling = tmp.path().join("Grabber-other");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&sibling).unwrap();

    assert!(ensure_path_inside_root(&root.join("clip.mp4"), &root).is_ok());
    assert!(ensure_path_inside_root(&sibling.join("secret.mp4"), &root).is_err());
    assert!(ensure_path_inside_root(
        &root.join("..").join("Grabber-other").join("secret.mp4"),
        &root
    )
    .is_err());

    // Executable blocking
    assert!(ensure_safe_to_open(Path::new("C:\\Videos\\payload.exe")).is_err());
    assert!(ensure_safe_to_open(Path::new("C:\\Videos\\script.ps1")).is_err());
    assert!(ensure_safe_to_open(Path::new("C:\\Videos\\movie.mp4")).is_ok());

    // yt-dlp extra options allowlist
    assert!(validate_ytdlp_extra_args(&[
        "--embed-metadata".into(),
        "--sleep-interval".into(),
        "2".into()
    ])
    .is_ok());
    assert!(validate_ytdlp_extra_args(&["--exec".into(), "calc.exe".into()]).is_err());
    assert!(validate_ytdlp_extra_args(&["--update-to=nightly".into()]).is_err());

    // Secret redaction
    let leaked = "Failed via http://alice:supersecret@proxy.local:8080 Cookie=abc123";
    let safe = redact_secrets(leaked);
    assert!(!safe.contains("supersecret"));
    assert!(!safe.contains("abc123"));
    assert!(safe.contains("[REDACTED]"));
}

#[test]
fn sqlite_wal_safe_backup_and_corruption_recovery_never_overwrites_with_empty_db() {
    let dir = TempDir::new().unwrap();
    let data_dir = dir.path().join("appdata");
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("save");

    let db = Database::open_or_recover(&data_dir).unwrap();
    assert_eq!(db.recovery_status(), &DbRecoveryStatus::Healthy);
    assert!(db.check_integrity().unwrap());

    let t1 = make_sample_task("keep-me-1", &temp_root, &save_dir, TaskState::Queued);
    let t2 = make_sample_task("keep-me-2", &temp_root, &save_dir, TaskState::Completed);
    repository::insert_tasks(&db, &[t1, t2]).unwrap();
    repository::set_setting(&db, "download_dir", "\"C:\\\\Videos\\\\Grabber\"").unwrap();

    // WAL-safe online backup while DB is open in WAL mode
    let backup_path = db.create_backup().unwrap();
    assert!(backup_path.exists());
    drop(db);

    // Case A: Truncate database to simulate sudden disk/power corruption
    let db_path = data_dir.join("grabber.db");
    fs::write(&db_path, b"corrupted-truncated-header").unwrap();

    let recovered = Database::open_or_recover(&data_dir).unwrap();
    match recovered.recovery_status() {
        DbRecoveryStatus::RestoredFromBackup {
            corrupt_archive, ..
        } => {
            assert!(
                Path::new(corrupt_archive).exists(),
                "corrupt db must be quarantined, not deleted"
            );
        }
        other => panic!("Expected RestoredFromBackup, got {other:?}"),
    }

    let tasks = repository::list_tasks(&recovered, false).unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].id, "keep-me-1");
    assert_eq!(tasks[1].id, "keep-me-2");
    assert_eq!(
        repository::get_setting(&recovered, "download_dir")
            .unwrap()
            .as_deref(),
        Some("\"C:\\\\Videos\\\\Grabber\"")
    );
    drop(recovered);

    // Case B: Corrupt both DB and backups -> must quarantine, never silently fail
    fs::write(&db_path, b"not sqlite").unwrap();
    for entry in fs::read_dir(data_dir.join("backups")).unwrap() {
        fs::remove_file(entry.unwrap().path()).unwrap();
    }
    let clean_with_notice = Database::open_or_recover(&data_dir).unwrap();
    assert!(matches!(
        clean_with_notice.recovery_status(),
        DbRecoveryStatus::QuarantinedNoBackup { .. }
    ));
}

#[test]
fn startup_recovery_and_500_task_persistence() {
    let dir = TempDir::new().unwrap();
    let data_dir = dir.path().join("appdata");
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("save");
    fs::create_dir_all(&save_dir).unwrap();

    let db = Database::open_or_recover(&data_dir).unwrap();
    let mut batch = Vec::with_capacity(500);
    for i in 0..500 {
        let state = match i {
            0..=19 => TaskState::Downloading,
            20..=24 => TaskState::Checking,
            25..=49 => TaskState::Ready,
            50..=99 => TaskState::Completed,
            _ => TaskState::Queued,
        };
        batch.push(make_sample_task(
            &format!("task-{i:03}"),
            &temp_root,
            &save_dir,
            state,
        ));
    }
    repository::insert_tasks(&db, &batch).unwrap();
    drop(db);

    // Simulate process restart after hard kill during 20 active downloads
    let reopened = Database::open_or_recover(&data_dir).unwrap();
    let sink = RecordingSink::new();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.enter();
    let mgr = TaskManager::new(
        reopened,
        sink,
        Arc::new(grabber_v3_lib::core::task_manager::Phase1StubExecutor),
        TaskManagerConfig::new(temp_root, save_dir),
    )
    .unwrap();

    assert_eq!(mgr.startup_summary().interrupted_downloads, 20);
    assert_eq!(mgr.startup_summary().reset_checks, 5);

    let all = mgr.list_tasks(false).unwrap();
    assert_eq!(all.len(), 500);
    assert_eq!(
        all.iter().filter(|t| t.state == TaskState::Paused).count(),
        20
    );
    assert_eq!(
        all.iter()
            .filter(|t| t.state == TaskState::WaitingToCheck)
            .count(),
        5
    );
    assert_eq!(
        all.iter().filter(|t| t.state == TaskState::Ready).count(),
        25
    );
    assert_eq!(
        all.iter()
            .filter(|t| t.state == TaskState::Completed)
            .count(),
        50
    );
    assert_eq!(
        all.iter().filter(|t| t.state == TaskState::Queued).count(),
        400
    );
}

#[test]
fn batch_removal_undo_and_30_day_safe_expiration_preserve_completed_files() {
    let dir = TempDir::new().unwrap();
    let data_dir = dir.path().join("appdata");
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("save");
    fs::create_dir_all(&save_dir).unwrap();

    let db = Database::open_or_recover(&data_dir).unwrap();
    let t_queued = make_sample_task("q1", &temp_root, &save_dir, TaskState::Queued);
    let t_downloading = make_sample_task("d1", &temp_root, &save_dir, TaskState::Downloading);
    let t_done = make_sample_task("done1", &temp_root, &save_dir, TaskState::Completed);
    repository::insert_tasks(&db, &[t_queued, t_downloading, t_done]).unwrap();

    // Create partial file for d1 and final completed file for done1
    let d1_part = temp_root.join("d1").join("partial.part");
    fs::write(&d1_part, b"partial-bytes").unwrap();
    let done_file = save_dir.join("finished.mp4");
    fs::write(&done_file, b"real-video-bytes").unwrap();
    repository::set_task_final_output(&db, "done1", &done_file.display().to_string(), 16).unwrap();

    let sink = RecordingSink::new();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.enter();
    let mgr = TaskManager::new(
        db,
        sink,
        Arc::new(grabber_v3_lib::core::task_manager::Phase1StubExecutor),
        TaskManagerConfig::new(temp_root.clone(), save_dir.clone()),
    )
    .unwrap();

    // Startup recovery moves d1 to Paused; test removing q1, d1, and done1
    let (batch_id, removed) = mgr
        .remove_tasks_batch(
            "test",
            "Remove selection",
            &["q1".into(), "d1".into(), "done1".into()],
        )
        .unwrap();

    // Completed item must NEVER be removed
    assert_eq!(removed.len(), 2);
    assert!(
        done_file.exists(),
        "completed media file must never be deleted"
    );
    assert!(
        d1_part.exists(),
        "partial file must stay recoverable during 30-day window"
    );

    // Undo restores q1 and d1 cleanly
    let restored = mgr.undo_removed_batch(&batch_id).unwrap();
    assert_eq!(restored.len(), 2);
    assert_eq!(mgr.get_task("q1").unwrap().state, TaskState::Queued);
    assert_eq!(mgr.get_task("d1").unwrap().state, TaskState::Paused);

    // Now simulate a removal batch older than 30 days and verify safe expiration
    let (expired_batch_id, _) = mgr
        .remove_tasks_batch("test", "Expired", &["d1".into(), "done1".into()])
        .unwrap();
    let past_expiry = chrono::Utc::now().timestamp_millis() - 1000;
    mgr.db()
        .with_conn(|c| {
            c.execute(
                "UPDATE removed_batches SET expires_at = ?2 WHERE id = ?1",
                rusqlite::params![expired_batch_id, past_expiry],
            )?;
            Ok(())
        })
        .unwrap();

    let purged = mgr.purge_expired_removals().unwrap();
    assert_eq!(purged, 1);
    assert!(
        !d1_part.exists(),
        "expired incomplete temp dir must be cleaned"
    );
    assert!(
        done_file.exists(),
        "completed media file must NEVER be deleted by 30-day purge"
    );
}

#[test]
fn fair_round_robin_scheduler_prevents_playlist_starvation() {
    let dir = TempDir::new().unwrap();
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("save");

    let mut tasks = Vec::new();
    for i in 1..=5 {
        let mut t = make_sample_task(&format!("A{i}"), &temp_root, &save_dir, TaskState::Queued);
        t.playlist_group_id = Some("pl-A".into());
        t.playlist_index = Some(i);
        tasks.push(t);
    }
    let single = make_sample_task("S1", &temp_root, &save_dir, TaskState::Queued);
    tasks.push(single);
    for i in 1..=2 {
        let mut t = make_sample_task(&format!("B{i}"), &temp_root, &save_dir, TaskState::Queued);
        t.playlist_group_id = Some("pl-B".into());
        t.playlist_index = Some(i);
        tasks.push(t);
    }

    let records: Vec<TaskRecord> = tasks
        .into_iter()
        .enumerate()
        .map(|(idx, p)| TaskRecord {
            id: p.id,
            url: p.url,
            canonical_url: p.canonical_url,
            media_key: p.media_key,
            output_kind: p.output_kind,
            engine: p.engine,
            state: p.initial_state,
            prior_state: None,
            title: p.title,
            uploader: p.uploader,
            thumbnail_url: None,
            duration_secs: p.duration_secs,
            quality: p.quality,
            format_ext: p.format_ext,
            save_dir: p.save_dir,
            temp_dir: p.temp_dir,
            final_path: None,
            file_missing: false,
            playlist_group_id: p.playlist_group_id,
            playlist_index: p.playlist_index,
            queue_order: (idx + 1) as i64,
            progress: 0.0,
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bps: 0,
            eta_secs: None,
            attempt_count: 0,
            max_retries: 3,
            error_code: None,
            error_message: None,
            error_details: None,
            is_retryable: false,
            removed_batch_id: None,
            created_at: 0,
            updated_at: 0,
            started_at: None,
            completed_at: None,
            metadata_json: None,
            save_subtitles: false,
            priority: 0,
            scheduled_start_at: None,
            hidden_from_queue: false,
        })
        .collect();

    let picked = select_fair_downloads(&records, 4);
    // Round-robin picks one from pl-A, then single S1, then pl-B, then second from pl-A.
    assert_eq!(picked, vec!["A1", "S1", "B1", "A2"]);
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn win32_job_object_kills_entire_process_tree_including_grandchildren() {
    // Spawn Python which immediately spawns a sleeping grandchild process and prints grandchild PID.
    let script = r#"
import subprocess, sys, time
child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"])
print(f"GRANDCHILD_PID={child.pid}", flush=True)
time.sleep(30)
"#;
    let mut spawned = spawn_in_job(
        "python",
        &["-u".to_string(), "-c".to_string(), script.to_string()],
        None,
    )
    .expect("python must spawn in Win32 Job Object");

    let mut grandchild_pid: Option<u32> = None;
    let mut diagnostics = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, spawned.output_rx.recv()).await {
            Ok(Some(OutputLine::Stdout(line))) => {
                if let Some(pid_str) = line.strip_prefix("GRANDCHILD_PID=") {
                    grandchild_pid = pid_str.trim().parse::<u32>().ok();
                    break;
                }
                diagnostics.push(format!("stdout: {line}"));
            }
            Ok(Some(OutputLine::Stderr(line))) => {
                diagnostics.push(format!("stderr: {line}"));
            }
            Ok(None) | Err(_) => break,
        }
    }
    let Some(gc_pid) = grandchild_pid else {
        spawned.handle.terminate_tree();
        panic!(
            "expected grandchild PID from spawned python tree; output: {:?}",
            diagnostics
        );
    };
    let parent_pid = spawned.handle.pid();
    assert!(
        is_windows_pid_alive(gc_pid),
        "grandchild should be running before termination"
    );

    // Terminate the Job Object -> BOTH parent and grandchild must exit immediately.
    spawned.handle.terminate_tree();
    let status = tokio::task::spawn_blocking(move || spawned.handle.wait_blocking())
        .await
        .unwrap();
    assert!(!status.success);

    // Give kernel a brief moment to reap handles, then verify neither PID remains alive.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!is_windows_pid_alive(parent_pid), "parent PID must be dead");
    assert!(
        !is_windows_pid_alive(gc_pid),
        "grandchild PID must be dead (Job Object tree kill)"
    );
}

#[cfg(windows)]
fn is_windows_pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE as u32
    }
}

struct FaultTestExecutor;

impl TaskExecutor for FaultTestExecutor {
    fn check_link<'a>(
        &'a self,
        ctx: ExecutionContext,
        task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move {
            if task.url.contains("hang") {
                // Spawn real sleeping Windows process and wait until watchdog/cancel kills it
                if let Ok(spawned) = spawn_in_job(
                    "python",
                    &["-c".into(), "import time; time.sleep(30)".into()],
                    None,
                ) {
                    ctx.register_process(Arc::clone(&spawned.handle));
                    let _ =
                        tokio::task::spawn_blocking(move || spawned.handle.wait_blocking()).await;
                    ctx.unregister_process();
                }
                return ExecutionOutcome::Cancelled;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
            ExecutionOutcome::CheckedReady {
                title: Some("Fast Video".into()),
                uploader: None,
                thumbnail_url: None,
                duration_secs: Some(60),
                metadata_json: None,
            }
        })
    }

    fn run_download<'a>(
        &'a self,
        ctx: ExecutionContext,
        task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move {
            // Write task-isolated partial file and emit rapid progress updates to verify throttling
            let part = Path::new(&task.temp_dir).join("media.part");
            let _ = fs::write(&part, b"part-data");
            for i in 1..=10 {
                if ctx.cancel_token.is_cancelled() {
                    return ExecutionOutcome::Cancelled;
                }
                ctx.report_progress(i as f64 * 10.0, i * 100, Some(1000), 500, Some(10 - i));
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            if task.url.contains("stall") {
                if let Ok(spawned) = spawn_in_job(
                    "python",
                    &["-c".into(), "import time; time.sleep(30)".into()],
                    None,
                ) {
                    ctx.register_process(Arc::clone(&spawned.handle));
                    let _ =
                        tokio::task::spawn_blocking(move || spawned.handle.wait_blocking()).await;
                    ctx.unregister_process();
                }
                return ExecutionOutcome::Cancelled;
            }
            let out_dir = Path::new(&task.save_dir);
            let _ = fs::create_dir_all(out_dir);
            let final_path = out_dir.join(format!(
                "{}-{}.mp4",
                sanitize_filename_stem(&task.title),
                &task.id[..8]
            ));
            fs::rename(&part, &final_path).unwrap();
            ExecutionOutcome::DownloadVerified {
                final_path: final_path.display().to_string(),
                total_bytes: 9,
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn independent_link_checks_watchdog_slow_timeout_cancel_and_same_title_isolation() {
    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink = RecordingSink::new();

    let mut cfg = TaskManagerConfig::new(dir.path().join("temp"), dir.path().join("save"));
    cfg.scheduler = SchedulerLimits {
        max_concurrent_checks: 2,
        max_concurrent_downloads: 2,
    };
    cfg.watchdog = WatchdogConfig {
        slow_threshold: Duration::from_millis(250),
        check_timeout: Duration::from_millis(900),
        stall_timeout: Duration::from_millis(900),
    };
    cfg.progress_emit_interval = Duration::from_millis(500);

    let sink_dyn: Arc<dyn EventSink> = sink.clone();
    let mgr = TaskManager::new(db, sink_dyn, Arc::new(FaultTestExecutor), cfg).unwrap();
    mgr.start_scheduler();

    // 1. Hanging URL must not block Fast URL
    let hang = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/hang",
            title_hint: Some("Hanging Link"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::WaitingToCheck,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();
    let fast = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/fast",
            title_hint: Some("Fast Link"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::WaitingToCheck,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    // Fast link should become Ready quickly even while hang link is stuck
    tokio::time::sleep(Duration::from_millis(180)).await;
    assert_eq!(mgr.get_task(&fast.id).unwrap().state, TaskState::Ready);

    // Wait past check_timeout (900ms) -> slow warning then Failed
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let hang_after = mgr.get_task(&hang.id).unwrap();
    assert_eq!(hang_after.state, TaskState::Failed);
    assert_eq!(hang_after.error_code.as_deref(), Some("check_timeout"));

    let events = sink.snapshot();
    assert!(
        events.iter().any(
            |e| matches!(e, CoreEvent::TaskSlowWarning { task_id, .. } if task_id == &hang.id)
        ),
        "expected TaskSlowWarning before timeout"
    );

    // 2. Two same-title videos produce two distinct verified files
    let v1 = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/v1",
            title_hint: Some("Same Title"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();
    let v2 = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/v2",
            title_hint: Some("Same Title"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    tokio::time::sleep(Duration::from_millis(600)).await;
    let r1 = mgr.get_task(&v1.id).unwrap();
    let r2 = mgr.get_task(&v2.id).unwrap();
    assert_eq!(r1.state, TaskState::Completed);
    assert_eq!(r2.state, TaskState::Completed);
    assert_ne!(r1.final_path, r2.final_path);
    assert!(Path::new(r1.final_path.as_ref().unwrap()).exists());
    assert!(Path::new(r2.final_path.as_ref().unwrap()).exists());

    // Progress events for v1 (~150ms total run with 500ms throttle) must be <= 2
    let v1_prog_events = sink
        .snapshot()
        .into_iter()
        .filter(|e| matches!(e, CoreEvent::TaskProgress { task_id, .. } if task_id == &v1.id))
        .count();
    assert!(
        v1_prog_events <= 2,
        "expected throttled progress events, got {v1_prog_events}"
    );

    // 3. Cancel stalled download deletes ONLY its own temp_dir
    let stalled = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/stall",
            title_hint: Some("Stalled Download"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let cancelled = mgr.cancel_task(&stalled.id).unwrap();
    assert_eq!(cancelled.state, TaskState::Cancelled);
    assert!(
        !Path::new(&cancelled.temp_dir).exists(),
        "cancelled temp_dir must be cleaned"
    );

    // 4. Pause & Resume keeps partial files and rejects invalid transitions (Completed cannot be paused/cancelled)
    let pausable = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/stall-pause",
            title_hint: Some("Pausable"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let paused = mgr.pause_task(&pausable.id).unwrap();
    assert_eq!(paused.state, TaskState::Paused);
    assert!(
        Path::new(&paused.temp_dir).join("media.part").exists(),
        "pause must keep partial file"
    );

    let resumed = mgr.resume_task(&pausable.id).unwrap();
    assert_eq!(resumed.state, TaskState::Queued);

    // Completed task rejects pause/cancel
    assert!(mgr.pause_task(&v1.id).is_err());
    assert!(mgr.cancel_task(&v1.id).is_err());

    mgr.shutdown();
}

#[test]
fn startup_scheduler_works_outside_tokio_runtime_context() {
    // Regression test: Tauri's `setup` hook runs on the main OS thread without an entered
    // Tokio runtime context. Calling `start_scheduler()` and `add_task()` must not panic.
    assert!(
        tokio::runtime::Handle::try_current().is_err(),
        "test must run outside an entered Tokio runtime to reproduce Tauri setup context"
    );

    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink: Arc<dyn EventSink> = RecordingSink::new();
    let cfg = TaskManagerConfig::new(dir.path().join("temp"), dir.path().join("save"));

    let mgr = TaskManager::new(db, sink, Arc::new(FaultTestExecutor), cfg).unwrap();
    mgr.start_scheduler();

    let task = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/startup-check",
            title_hint: Some("Startup Runtime Check"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::WaitingToCheck,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    // Wait up to 3s for Tauri's async_runtime scheduler loop to process the check task.
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        if mgr.get_task(&task.id).unwrap().state == TaskState::Ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(mgr.get_task(&task.id).unwrap().state, TaskState::Ready);

    mgr.shutdown();
}

#[test]
fn tauri_production_config_and_embedded_assets_are_valid() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo_toml = fs::read_to_string(manifest_dir.join("Cargo.toml")).unwrap();
    assert!(
        cargo_toml.contains("custom-protocol") && cargo_toml.contains("tauri/custom-protocol"),
        "Cargo.toml must declare custom-protocol = [\"tauri/custom-protocol\"] for standalone asset embedding"
    );

    let conf_raw = fs::read_to_string(manifest_dir.join("tauri.conf.json")).unwrap();
    let conf: serde_json::Value = serde_json::from_str(&conf_raw).unwrap();
    assert_eq!(
        conf["build"]["frontendDist"].as_str(),
        Some("../dist"),
        "tauri.conf.json must point frontendDist to ../dist"
    );
    assert_eq!(
        conf["build"]["devUrl"].as_str(),
        Some("http://localhost:1420"),
        "devUrl should remain configured for intentional dev mode"
    );

    let dist_index = manifest_dir.join("..").join("dist").join("index.html");
    assert!(
        dist_index.exists(),
        "dist/index.html must be built before standalone packaging"
    );

    #[cfg(feature = "custom-protocol")]
    {
        const {
            assert!(
                !cfg!(dev),
                "custom-protocol builds must NOT enable Tauri dev mode (would load localhost devUrl)"
            );
        }
        let ctx: tauri::Context<tauri::Wry> = tauri::generate_context!();
        let index_asset = ctx
            .assets()
            .get(&tauri::utils::assets::AssetKey::from("index.html"));
        assert!(
            index_asset.is_some(),
            "Tauri context must embed index.html from frontendDist when custom-protocol is enabled"
        );
        let bytes = index_asset.expect("embedded index.html bytes");
        let html = String::from_utf8_lossy(&bytes);
        assert!(
            html.contains("<title>Grabber</title>"),
            "embedded index.html must match built Vite output"
        );
    }
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_and_resume_preserves_partial_bytes_and_completes_intact() {
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct PartialResumeExecutor {
        first_run_pid: Mutex<Option<u32>>,
        part1_ready: AtomicBool,
        pause_during_processing_checked: AtomicBool,
    }

    impl TaskExecutor for PartialResumeExecutor {
        fn check_link<'a>(
            &'a self,
            _ctx: ExecutionContext,
            _task: TaskRecord,
        ) -> BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async move {
                ExecutionOutcome::CheckedReady {
                    title: None,
                    uploader: None,
                    thumbnail_url: None,
                    duration_secs: None,
                    metadata_json: None,
                }
            })
        }

        fn run_download<'a>(
            &'a self,
            ctx: ExecutionContext,
            task: TaskRecord,
        ) -> BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async move {
                let part_path = Path::new(&task.temp_dir).join("download.part");
                if !part_path.exists() {
                    let script = format!(
                        "import time\nwith open(r'{}', 'wb') as f:\n    f.write(b'HEADER-PART1-')\n    f.flush()\nprint('PART1_WRITTEN', flush=True)\ntime.sleep(30)\n",
                        part_path.display()
                    );
                    let mut spawned =
                        spawn_in_job("python", &["-u".into(), "-c".into(), script], None).unwrap();
                    *self.first_run_pid.lock().unwrap() = Some(spawned.handle.pid());
                    ctx.register_process(Arc::clone(&spawned.handle));

                    while let Some(line) = spawned.output_rx.recv().await {
                        if matches!(line, OutputLine::Stdout(ref s) if s.trim() == "PART1_WRITTEN")
                        {
                            self.part1_ready.store(true, Ordering::SeqCst);
                            ctx.report_progress(50.0, 13, Some(23), 100, Some(1));
                            break;
                        }
                    }
                    let _ =
                        tokio::task::spawn_blocking(move || spawned.handle.wait_blocking()).await;
                    ctx.unregister_process();
                    return ExecutionOutcome::Paused;
                }

                // Second run (after resume): append to preserved partial bytes and verify Processing locks out Pause
                let mut f = fs::OpenOptions::new()
                    .append(true)
                    .open(&part_path)
                    .unwrap();
                f.write_all(b"TAIL-PART2").unwrap();
                f.flush().unwrap();

                ctx.transition_processing().unwrap();
                let pause_rejected = ctx.manager.pause_task(&task.id).is_err();
                self.pause_during_processing_checked
                    .store(pause_rejected, Ordering::SeqCst);

                fs::create_dir_all(&task.save_dir).unwrap();
                let final_path = Path::new(&task.save_dir).join("resumed-intact.mp4");
                fs::rename(&part_path, &final_path).unwrap();
                let total_bytes = fs::metadata(&final_path).unwrap().len() as i64;
                ExecutionOutcome::DownloadVerified {
                    final_path: final_path.display().to_string(),
                    total_bytes,
                }
            })
        }
    }

    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink: Arc<dyn EventSink> = RecordingSink::new();
    let exec = Arc::new(PartialResumeExecutor {
        first_run_pid: Mutex::new(None),
        part1_ready: AtomicBool::new(false),
        pause_during_processing_checked: AtomicBool::new(false),
    });

    let mgr = TaskManager::new(
        db,
        sink,
        exec.clone(),
        TaskManagerConfig::new(dir.path().join("temp"), dir.path().join("save")),
    )
    .unwrap();
    mgr.start_scheduler();

    let task = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/resumable.mp4",
            title_hint: Some("Resumable Video"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Direct,
            quality: "1080p",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !exec.part1_ready.load(Ordering::SeqCst) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(
        exec.part1_ready.load(Ordering::SeqCst),
        "part 1 must be written"
    );
    let pid = exec
        .first_run_pid
        .lock()
        .unwrap()
        .expect("child PID recorded");
    assert!(is_windows_pid_alive(pid));

    // Pause kills active child process, moves to Paused, and preserves exact partial bytes
    let paused = mgr.pause_task(&task.id).unwrap();
    assert_eq!(paused.state, TaskState::Paused);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !is_windows_pid_alive(pid),
        "paused child process must be terminated"
    );

    let part_file = Path::new(&paused.temp_dir).join("download.part");
    assert_eq!(fs::read(&part_file).unwrap(), b"HEADER-PART1-");

    // Resume continues from preserved partial bytes and produces an intact output file
    let resumed = mgr.resume_task(&task.id).unwrap();
    assert_eq!(resumed.state, TaskState::Queued);

    let done_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < done_deadline {
        if mgr.get_task(&task.id).unwrap().state == TaskState::Completed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    let completed = mgr.get_task(&task.id).unwrap();
    assert_eq!(completed.state, TaskState::Completed);
    assert!(
        exec.pause_during_processing_checked.load(Ordering::SeqCst),
        "Pause must be rejected during Processing"
    );
    let final_bytes = fs::read(completed.final_path.as_ref().unwrap()).unwrap();
    assert_eq!(final_bytes, b"HEADER-PART1-TAIL-PART2");

    mgr.shutdown();
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn process_cleanup_on_timeout_shutdown_and_child_failure() {
    struct ProcessAuditExecutor {
        pids: Mutex<Vec<(String, u32)>>,
    }

    impl TaskExecutor for ProcessAuditExecutor {
        fn check_link<'a>(
            &'a self,
            _ctx: ExecutionContext,
            _task: TaskRecord,
        ) -> BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async move {
                ExecutionOutcome::CheckedReady {
                    title: None,
                    uploader: None,
                    thumbnail_url: None,
                    duration_secs: None,
                    metadata_json: None,
                }
            })
        }

        fn run_download<'a>(
            &'a self,
            ctx: ExecutionContext,
            task: TaskRecord,
        ) -> BoxFuture<'a, ExecutionOutcome> {
            Box::pin(async move {
                let script = if task.url.contains("fail-exit") {
                    "import sys; sys.exit(42)".to_string()
                } else {
                    "import time; print('STARTED', flush=True); time.sleep(30)".to_string()
                };
                let mut spawned =
                    spawn_in_job("python", &["-u".into(), "-c".into(), script], None).unwrap();
                let pid = spawned.handle.pid();
                self.pids.lock().unwrap().push((task.url.clone(), pid));
                ctx.register_process(Arc::clone(&spawned.handle));

                let _ = spawned.output_rx.recv().await;
                let status = tokio::task::spawn_blocking(move || spawned.handle.wait_blocking())
                    .await
                    .unwrap();
                ctx.unregister_process();
                if status.success {
                    ExecutionOutcome::DownloadVerified {
                        final_path: String::new(),
                        total_bytes: 0,
                    }
                } else {
                    ExecutionOutcome::Failed {
                        code: "child_failed".into(),
                        message: format!("Process exited with {}", status.exit_code),
                        details: String::new(),
                        retryable: false,
                    }
                }
            })
        }
    }

    // 1. Spawning non-existent executable returns clean error without leaving handles
    assert!(spawn_in_job("definitely_missing_binary_xyz.exe", &[], None).is_err());

    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink: Arc<dyn EventSink> = RecordingSink::new();
    let exec = Arc::new(ProcessAuditExecutor {
        pids: Mutex::new(Vec::new()),
    });

    let mut cfg = TaskManagerConfig::new(dir.path().join("temp"), dir.path().join("save"));
    cfg.scheduler = SchedulerLimits {
        max_concurrent_checks: 2,
        max_concurrent_downloads: 3,
    };
    cfg.watchdog = WatchdogConfig {
        slow_threshold: Duration::from_millis(300),
        check_timeout: Duration::from_millis(1500),
        stall_timeout: Duration::from_millis(1500),
    };

    let mgr = TaskManager::new(db, sink, exec.clone(), cfg).unwrap();
    mgr.start_scheduler();

    // 2. Child failure exits cleanly -> Failed, no orphan
    let fail_task = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/fail-exit",
            title_hint: Some("Child Failure"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    // 3. Stalled download -> killed by stall watchdog timeout
    let timeout_task = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/stall-timeout",
            title_hint: Some("Timeout Task"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline {
        let f = mgr.get_task(&fail_task.id).unwrap().state;
        let t = mgr.get_task(&timeout_task.id).unwrap().state;
        if f == TaskState::Failed && t == TaskState::Failed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    let fail_final = mgr.get_task(&fail_task.id).unwrap();
    assert_eq!(fail_final.state, TaskState::Failed);
    assert_eq!(fail_final.error_code.as_deref(), Some("child_failed"));
    assert_eq!(fail_final.attempt_count, 0);
    assert_eq!(
        mgr.get_task(&timeout_task.id).unwrap().state,
        TaskState::Failed
    );
    assert_eq!(
        mgr.get_task(&timeout_task.id)
            .unwrap()
            .error_code
            .as_deref(),
        Some("stall_timeout")
    );

    // 4. Active download killed by application shutdown()
    let shutdown_task = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/shutdown-kill",
            title_hint: Some("Shutdown Task"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "best",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    let pid_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < pid_deadline {
        if exec
            .pids
            .lock()
            .unwrap()
            .iter()
            .any(|(u, _)| u.contains("shutdown-kill"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    mgr.shutdown();
    tokio::time::sleep(Duration::from_millis(250)).await;

    let recorded = exec.pids.lock().unwrap().clone();
    assert!(
        recorded.len() >= 3,
        "expected at least 3 spawned processes, got {:?}",
        recorded
    );
    for (url, pid) in recorded {
        assert!(
            !is_windows_pid_alive(pid),
            "process {pid} for {url} must not remain alive after failure/timeout/shutdown"
        );
    }
    assert_eq!(
        mgr.get_task(&shutdown_task.id).unwrap().state,
        TaskState::Paused
    );
}

#[test]
fn database_recovery_preserves_queue_order_playlists_and_recently_removed() {
    let dir = TempDir::new().unwrap();
    let data_dir = dir.path().join("appdata");
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("save");
    fs::create_dir_all(&save_dir).unwrap();

    let db = Database::open_or_recover(&data_dir).unwrap();
    repository::create_playlist_group(
        &db,
        "pl-1",
        "https://example.com/playlist?list=PL1",
        "My Playlist",
    )
    .unwrap();

    let single = make_sample_task("single-1", &temp_root, &save_dir, TaskState::Queued);
    let mut p1 = make_sample_task("pl-item-1", &temp_root, &save_dir, TaskState::Downloading);
    p1.playlist_group_id = Some("pl-1".into());
    p1.playlist_index = Some(1);
    let mut p2 = make_sample_task("pl-item-2", &temp_root, &save_dir, TaskState::Queued);
    p2.playlist_group_id = Some("pl-1".into());
    p2.playlist_index = Some(2);

    repository::insert_tasks(&db, &[single, p1, p2]).unwrap();

    // Remove pl-item-2 into a 30-day Recently Removed batch, then take a WAL-safe online backup
    repository::remove_tasks_in_batch(
        &db,
        "batch-keep-first",
        "keep_first",
        "Keep first video only",
        &["pl-item-2".into()],
        30,
    )
    .unwrap();
    db.create_backup().unwrap();
    drop(db);

    // Corrupt primary database file to force backup restoration + crash recovery
    fs::write(data_dir.join("grabber.db"), b"CORRUPTED").unwrap();

    let recovered_db = Database::open_or_recover(&data_dir).unwrap();
    assert!(matches!(
        recovered_db.recovery_status(),
        DbRecoveryStatus::RestoredFromBackup { .. }
    ));

    // Verify schema_migrations survived
    let mig_ver: i64 = recovered_db
        .with_conn(|c| {
            Ok(
                c.query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(mig_ver, 3);

    // Verify playlist_groups row survived
    let pl_title: String = recovered_db
        .with_conn(|c| {
            Ok(c.query_row(
                "SELECT title FROM playlist_groups WHERE id = 'pl-1'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(pl_title, "My Playlist");

    // Open TaskManager (runs crash recovery) and verify order, playlist links, and Undo batch
    let sink: Arc<dyn EventSink> = RecordingSink::new();
    let mgr = TaskManager::new(
        recovered_db,
        sink,
        Arc::new(grabber_v3_lib::core::task_manager::Phase1StubExecutor),
        TaskManagerConfig::new(temp_root, save_dir),
    )
    .unwrap();

    assert_eq!(mgr.startup_summary().interrupted_downloads, 1);
    let visible = mgr.list_tasks(false).unwrap();
    assert_eq!(visible.len(), 2);
    assert_eq!(visible[0].id, "single-1");
    assert_eq!(visible[0].queue_order, 1);
    assert_eq!(visible[0].playlist_group_id, None);
    assert_eq!(visible[1].id, "pl-item-1");
    assert_eq!(visible[1].state, TaskState::Paused);
    assert_eq!(visible[1].queue_order, 2);
    assert_eq!(visible[1].playlist_group_id.as_deref(), Some("pl-1"));
    assert_eq!(visible[1].playlist_index, Some(1));

    // Undo the Recently Removed batch restored from backup and verify order & playlist metadata
    let restored = mgr.undo_removed_batch("batch-keep-first").unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].id, "pl-item-2");
    assert_eq!(restored[0].state, TaskState::Queued);
    assert_eq!(restored[0].queue_order, 3);
    assert_eq!(restored[0].playlist_group_id.as_deref(), Some("pl-1"));
    assert_eq!(restored[0].playlist_index, Some(2));
}
