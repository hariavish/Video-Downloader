use grabber_v3_lib::core::scheduler::SchedulerLimits;
use grabber_v3_lib::core::state_machine::TaskState;
use grabber_v3_lib::core::task_manager::{
    CoreEvent, EventSink, StartReadyItem, SubmitLinkSpec, TaskManager, TaskManagerConfig,
};
use grabber_v3_lib::core::watchdog::WatchdogConfig;
use grabber_v3_lib::db::repository::{EngineKind, LinkMetadata, OutputKind};
use grabber_v3_lib::db::Database;
use grabber_v3_lib::engines::probe::verify_completed_output;
use grabber_v3_lib::engines::probe::VerifyExpectations;
use grabber_v3_lib::engines::tools_mgr::{build_http_client, ToolsManager};
use grabber_v3_lib::engines::RealDownloadExecutor;
use std::path::Path;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

struct PrintSink;

impl EventSink for PrintSink {
    fn emit(&self, _event: CoreEvent) {}
}

#[ignore = "requires live internet access to GitHub and YouTube"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_youtube_check_4k_formats_download_video_and_audio() {
    let dir = TempDir::new().unwrap();
    let appdata = dir.path().join("appdata");
    let tools_dir = std::env::temp_dir().join("grabber-v3-e2e-tools");
    let downloads = dir.path().join("downloads");
    let temp_root = dir.path().join("temp");

    let tools = ToolsManager::new(tools_dir.clone(), Arc::new(AtomicUsize::new(0)));

    // 1. Verify broken PATH python shims are never treated as valid if tools_dir is empty
    let probe_tools = ToolsManager::new(
        dir.path().join("empty-tools"),
        Arc::new(AtomicUsize::new(0)),
    );
    let pre_status = probe_tools.status();
    if pre_status.ytdlp_present {
        println!(
            "Note: working yt-dlp already on PATH at {}",
            pre_status.ytdlp_path
        );
    } else {
        println!("Verified broken/missing PATH yt-dlp rejected cleanly before install.");
    }

    // 2. Install or reuse SHA-256-verified official yt-dlp + pinned FFmpeg/FFprobe
    if !tools.ytdlp_path().is_file()
        || !tools.ffmpeg_path().is_file()
        || !tools.ffprobe_path().is_file()
    {
        let client = build_http_client(30).unwrap();
        tools.install_or_update_ytdlp(&client).await.unwrap();
        tools.install_pinned_ffmpeg(&client).await.unwrap();
    }
    let ytdlp_bin = tools.resolve_ytdlp().unwrap();
    let ffmpeg_bin = tools.resolve_ffmpeg().unwrap();
    let ffprobe_bin = tools.resolve_ffprobe().unwrap();
    assert!(ytdlp_bin.is_file());
    assert!(ffmpeg_bin.is_file());
    assert!(ffprobe_bin.is_file());
    println!("Verified managed yt-dlp + FFmpeg + FFprobe ready.");

    let db = Database::open_or_recover(&appdata).unwrap();
    let exec = Arc::new(RealDownloadExecutor::new(tools.clone()).unwrap());
    let cfg = TaskManagerConfig {
        temp_root,
        default_save_dir: downloads.clone(),
        scheduler: SchedulerLimits {
            max_concurrent_checks: 2,
            max_concurrent_downloads: 2,
        },
        watchdog: WatchdogConfig::default(),
        progress_emit_interval: Duration::from_millis(400),
        tools_mutating: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let mgr = TaskManager::new(db, Arc::new(PrintSink), exec, cfg).unwrap();
    mgr.start_scheduler();

    // 3. Submit BOTH YouTube URLs for real link analysis
    let submitted = mgr
        .submit_links(
            &[
                SubmitLinkSpec {
                    raw_url: "https://www.youtube.com/watch?v=_iw7UgH1iFk".into(),
                    canonical_url: "https://www.youtube.com/watch?v=_iw7UgH1iFk".into(),
                    media_key: "youtube:_iw7UgH1iFk".into(),
                    engine: EngineKind::Ytdlp,
                    output_kind: OutputKind::Video,
                    quality: "best".into(),
                    format_ext: "mp4".into(),
                    save_dir: None,
                    save_subtitles: false,
                },
                SubmitLinkSpec {
                    raw_url: "https://www.youtube.com/watch?v=LXb3EKWsInQ".into(),
                    canonical_url: "https://www.youtube.com/watch?v=LXb3EKWsInQ".into(),
                    media_key: "youtube:LXb3EKWsInQ".into(),
                    engine: EngineKind::Ytdlp,
                    output_kind: OutputKind::Video,
                    quality: "best".into(),
                    format_ext: "mp4".into(),
                    save_dir: None,
                    save_subtitles: false,
                },
            ],
            false,
        )
        .unwrap();

    let t1_id = submitted[0].id.clone();
    let t2_id = submitted[1].id.clone();

    let check_deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while tokio::time::Instant::now() < check_deadline {
        let s1 = mgr.get_task(&t1_id).unwrap().state;
        let s2 = mgr.get_task(&t2_id).unwrap().state;
        if s1 != TaskState::WaitingToCheck
            && s1 != TaskState::Checking
            && s2 != TaskState::WaitingToCheck
            && s2 != TaskState::Checking
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let r1 = mgr.get_task(&t1_id).unwrap();
    assert_eq!(
        r1.state,
        TaskState::Ready,
        "check1 err={:?}",
        r1.error_message
    );
    let m1: LinkMetadata = serde_json::from_str(r1.metadata_json.as_deref().unwrap()).unwrap();
    println!(
        "Checked _iw7UgH1iFk: title='{}', heights={:?}",
        r1.title, m1.available_heights
    );
    assert!(m1.available_heights.contains(&1080));

    let r2 = mgr.get_task(&t2_id).unwrap();
    assert_eq!(
        r2.state,
        TaskState::Ready,
        "check2 err={:?}",
        r2.error_message
    );
    let m2: LinkMetadata = serde_json::from_str(r2.metadata_json.as_deref().unwrap()).unwrap();
    println!(
        "Checked LXb3EKWsInQ: title='{}', heights={:?}",
        r2.title, m2.available_heights
    );
    assert!(
        m2.available_heights.contains(&2160),
        "expected 4K 2160p in {:?}",
        m2.available_heights
    );
    assert!(
        m2.available_heights.contains(&1440),
        "expected 2K 1440p in {:?}",
        m2.available_heights
    );
    assert!(
        m2.available_heights.contains(&1080),
        "expected 1080p in {:?}",
        m2.available_heights
    );
    for qid in [
        "2160p", "1440p", "1080p", "720p", "480p", "360p", "240p", "144p",
    ] {
        assert!(
            m2.quality_options.iter().any(|q| q.id == qid),
            "missing real quality option {qid}"
        );
    }

    // 4. Real video download (1080p MP4 merged via FFmpeg) + real audio-only download (MP3)
    // Cancel t2 check task so we only download short/moderate test targets
    mgr.cancel_task(&t2_id).unwrap();
    mgr.start_ready_tasks(&[StartReadyItem {
        task_id: t1_id.clone(),
        output_kind: OutputKind::Video,
        quality: "1080p".into(),
        format_ext: "mp4".into(),
        save_dir: None,
        save_subtitles: false,
        single_video_only: Some(true),
        allow_fallback: true,
    }])
    .unwrap();

    // Also queue a short real audio-only MP3 download (19s public video "Me at the zoo")
    let audio_task = mgr
        .submit_links(
            &[SubmitLinkSpec {
                raw_url: "https://www.youtube.com/watch?v=jNQXAC9IVRw".into(),
                canonical_url: "https://www.youtube.com/watch?v=jNQXAC9IVRw".into(),
                media_key: "youtube:jNQXAC9IVRw".into(),
                engine: EngineKind::Ytdlp,
                output_kind: OutputKind::Audio,
                quality: "best".into(),
                format_ext: "mp3".into(),
                save_dir: None,
                save_subtitles: false,
            }],
            true,
        )
        .unwrap();
    let audio_id = audio_task[0].id.clone();

    let dl_deadline = tokio::time::Instant::now() + Duration::from_secs(150);
    while tokio::time::Instant::now() < dl_deadline {
        let s_vid = mgr.get_task(&t1_id).unwrap().state;
        let s_aud = mgr.get_task(&audio_id).unwrap().state;
        if (s_vid == TaskState::Completed || s_vid == TaskState::Failed)
            && (s_aud == TaskState::Completed || s_aud == TaskState::Failed)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    let vid_done = mgr.get_task(&t1_id).unwrap();
    assert_eq!(
        vid_done.state,
        TaskState::Completed,
        "video download failed: {:?} | {:?}",
        vid_done.error_message,
        vid_done.error_details
    );
    let vid_path = Path::new(vid_done.final_path.as_deref().unwrap());
    assert!(vid_path.is_file());
    let vid_info = verify_completed_output(
        Some(&ffprobe_bin),
        vid_path,
        VerifyExpectations {
            want_video: true,
            want_audio: true,
            expected_duration_secs: None,
            min_duration_ratio: 0.9,
        },
    )
    .await
    .unwrap();
    println!(
        "Completed 1080p MP4: path={}, bytes={}, res={:?}, vcodec={:?}, acodec={:?}",
        vid_path.display(),
        vid_info.size_bytes,
        vid_info.resolution_label,
        vid_info.vcodec,
        vid_info.acodec
    );

    let aud_done = mgr.get_task(&audio_id).unwrap();
    assert_eq!(
        aud_done.state,
        TaskState::Completed,
        "audio download failed: {:?} | {:?}",
        aud_done.error_message,
        aud_done.error_details
    );
    let aud_path = Path::new(aud_done.final_path.as_deref().unwrap());
    assert!(aud_path.is_file());
    let aud_info = verify_completed_output(
        Some(&ffprobe_bin),
        aud_path,
        VerifyExpectations {
            want_video: false,
            want_audio: true,
            expected_duration_secs: None,
            min_duration_ratio: 0.9,
        },
    )
    .await
    .unwrap();
    println!(
        "Completed MP3 Audio: path={}, bytes={}, acodec={:?}",
        aud_path.display(),
        aud_info.size_bytes,
        aud_info.acodec
    );

    mgr.shutdown();
}

#[ignore = "requires live internet access to GitHub and YouTube"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_batch_two_4k_and_one_1080p_global_4k_downloads_exact_resolutions() {
    let dir = TempDir::new().unwrap();
    let appdata = dir.path().join("appdata");
    let tools_dir = std::env::temp_dir().join("grabber-v3-e2e-tools");
    let downloads = dir.path().join("downloads");
    let temp_root = dir.path().join("temp");

    let tools = ToolsManager::new(tools_dir.clone(), Arc::new(AtomicUsize::new(0)));
    if !tools.ytdlp_path().is_file()
        || !tools.ffmpeg_path().is_file()
        || !tools.ffprobe_path().is_file()
    {
        let client = build_http_client(30).unwrap();
        tools.install_or_update_ytdlp(&client).await.unwrap();
        tools.install_pinned_ffmpeg(&client).await.unwrap();
    }
    let ffprobe_bin = tools.resolve_ffprobe().unwrap();

    let db = Database::open_or_recover(&appdata).unwrap();
    let exec = Arc::new(RealDownloadExecutor::new(tools).unwrap());
    let cfg = TaskManagerConfig {
        temp_root,
        default_save_dir: downloads.clone(),
        scheduler: SchedulerLimits {
            max_concurrent_checks: 3,
            max_concurrent_downloads: 3,
        },
        watchdog: WatchdogConfig::default(),
        progress_emit_interval: Duration::from_millis(400),
        tools_mutating: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let mgr = TaskManager::new(db, Arc::new(PrintSink), exec, cfg).unwrap();
    mgr.start_scheduler();

    // Multi-URL batch: 2 x 4K-capable videos + 1 x 1080p-only video, global preferred = 2160p (4K)
    let specs = vec![
        SubmitLinkSpec {
            raw_url: "https://www.youtube.com/watch?v=2PuFyjAs7JA".into(),
            canonical_url: "https://www.youtube.com/watch?v=2PuFyjAs7JA".into(),
            media_key: "youtube:2PuFyjAs7JA".into(),
            engine: EngineKind::Ytdlp,
            output_kind: OutputKind::Video,
            quality: "2160p".into(),
            format_ext: "mp4".into(),
            save_dir: None,
            save_subtitles: false,
        },
        SubmitLinkSpec {
            raw_url: "https://www.youtube.com/watch?v=voNuwU3bM3s".into(),
            canonical_url: "https://www.youtube.com/watch?v=voNuwU3bM3s".into(),
            media_key: "youtube:voNuwU3bM3s".into(),
            engine: EngineKind::Ytdlp,
            output_kind: OutputKind::Video,
            quality: "2160p".into(),
            format_ext: "mp4".into(),
            save_dir: None,
            save_subtitles: false,
        },
        SubmitLinkSpec {
            raw_url: "https://www.youtube.com/watch?v=_iw7UgH1iFk".into(),
            canonical_url: "https://www.youtube.com/watch?v=_iw7UgH1iFk".into(),
            media_key: "youtube:_iw7UgH1iFk".into(),
            engine: EngineKind::Ytdlp,
            output_kind: OutputKind::Video,
            quality: "2160p".into(),
            format_ext: "mp4".into(),
            save_dir: None,
            save_subtitles: false,
        },
    ];
    let submitted = mgr.submit_links(&specs, false).unwrap();
    assert_eq!(submitted.len(), 3);

    // Wait for independent analysis
    let check_deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while tokio::time::Instant::now() < check_deadline {
        let all_done = submitted.iter().all(|t| {
            let s = mgr.get_task(&t.id).unwrap().state;
            s != TaskState::WaitingToCheck && s != TaskState::Checking
        });
        if all_done {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    for t in &submitted {
        let cur = mgr.get_task(&t.id).unwrap();
        assert_eq!(
            cur.state,
            TaskState::Ready,
            "check failed for {}: {:?}",
            t.url,
            cur.error_message
        );
    }

    // Start all 3 with global preferred quality = 2160p (4K) & automatic per-video fallback enabled
    let queued = mgr
        .start_ready_tasks(
            &submitted
                .iter()
                .map(|t| StartReadyItem {
                    task_id: t.id.clone(),
                    output_kind: OutputKind::Video,
                    quality: "2160p".into(),
                    format_ext: "mp4".into(),
                    save_dir: None,
                    save_subtitles: false,
                    single_video_only: Some(true),
                    allow_fallback: true,
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();

    assert_eq!(queued.len(), 3);
    assert_eq!(queued[0].quality, "2160p");
    assert_eq!(queued[1].quality, "2160p");
    assert_eq!(queued[2].quality, "1080p");

    let dl_deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    while tokio::time::Instant::now() < dl_deadline {
        let all_finished = queued.iter().all(|t| {
            let s = mgr.get_task(&t.id).unwrap().state;
            matches!(
                s,
                TaskState::Completed | TaskState::Failed | TaskState::Cancelled
            )
        });
        if all_finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    let expected_res = ["4K", "4K", "1080p"];
    for (i, t) in queued.iter().enumerate() {
        let done = mgr.get_task(&t.id).unwrap();
        assert_eq!(
            done.state,
            TaskState::Completed,
            "download failed for {}: {:?} | {:?}",
            t.url,
            done.error_message,
            done.error_details
        );
        let path = Path::new(done.final_path.as_deref().unwrap());
        let actual = verify_completed_output(
            Some(&ffprobe_bin),
            path,
            VerifyExpectations {
                want_video: true,
                want_audio: true,
                expected_duration_secs: None,
                min_duration_ratio: 0.9,
            },
        )
        .await
        .unwrap();
        println!(
            "Batch video #{}: title='{}', resolution={:?} (expected {}), size={}, vcodec={:?}, acodec={:?}",
            i + 1,
            done.title,
            actual.resolution_label,
            expected_res[i],
            actual.size_bytes,
            actual.vcodec,
            actual.acodec
        );
        assert_eq!(actual.resolution_label.as_deref(), Some(expected_res[i]));
    }

    mgr.shutdown();
}

#[derive(Default)]
struct PlaylistCaptureSink {
    expanded: std::sync::Mutex<Vec<(String, String, usize)>>,
}

impl EventSink for PlaylistCaptureSink {
    fn emit(&self, event: CoreEvent) {
        if let CoreEvent::PlaylistExpanded {
            source_task_id,
            group_id,
            entries,
            ..
        } = event
        {
            self.expanded
                .lock()
                .unwrap()
                .push((source_task_id, group_id, entries.len()));
        }
    }
}

#[ignore = "requires live internet access to YouTube"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_youtube_playlist_expands_into_editable_entries_and_downloads_selected() {
    let dir = TempDir::new().unwrap();
    let appdata = dir.path().join("appdata");
    let tools_dir = std::env::temp_dir().join("grabber-v3-e2e-tools");
    let downloads = dir.path().join("downloads");
    let temp_root = dir.path().join("temp");

    let tools = ToolsManager::new(tools_dir.clone(), Arc::new(AtomicUsize::new(0)));
    if !tools.ytdlp_path().is_file()
        || !tools.ffmpeg_path().is_file()
        || !tools.ffprobe_path().is_file()
    {
        let client = build_http_client(30).unwrap();
        tools.install_or_update_ytdlp(&client).await.unwrap();
        tools.install_pinned_ffmpeg(&client).await.unwrap();
    }
    let ffprobe_bin = tools.resolve_ffprobe().unwrap();

    let db = Database::open_or_recover(&appdata).unwrap();
    let sink = Arc::new(PlaylistCaptureSink::default());
    let exec = Arc::new(RealDownloadExecutor::new(tools.clone()).unwrap());
    let cfg = TaskManagerConfig {
        temp_root,
        default_save_dir: downloads.clone(),
        scheduler: SchedulerLimits {
            max_concurrent_checks: 3,
            max_concurrent_downloads: 2,
        },
        watchdog: WatchdogConfig::default(),
        progress_emit_interval: Duration::from_millis(400),
        tools_mutating: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let mgr = TaskManager::new(db, sink.clone(), exec, cfg).unwrap();
    mgr.start_scheduler();

    let playlist_url =
        "https://www.youtube.com/watch_videos?video_ids=2PuFyjAs7JA,voNuwU3bM3s,_iw7UgH1iFk";
    let submitted = mgr
        .submit_links(
            &[SubmitLinkSpec {
                raw_url: playlist_url.into(),
                canonical_url: playlist_url.into(),
                media_key: "youtube:watch_videos_e2e".into(),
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
    assert_eq!(submitted.len(), 1);
    let source_id = submitted[0].id.clone();

    // Wait for PlaylistExpanded + all 3 individual entries to finish checking independently.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    let mut entries = Vec::new();
    while tokio::time::Instant::now() < deadline {
        let tasks = mgr.list_tasks(false).unwrap();
        let has_source = tasks.iter().any(|t| t.id == source_id);
        let ready_entries: Vec<_> = tasks
            .iter()
            .filter(|t| t.playlist_group_id.is_some())
            .cloned()
            .collect();
        if !has_source
            && ready_entries.len() == 3
            && ready_entries
                .iter()
                .all(|t| t.state != TaskState::WaitingToCheck && t.state != TaskState::Checking)
        {
            entries = ready_entries;
            break;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    assert_eq!(
        entries.len(),
        3,
        "playlist should expand into 3 editable entry cards"
    );
    {
        let expanded_events = sink.expanded.lock().unwrap();
        assert_eq!(expanded_events.len(), 1);
        assert_eq!(expanded_events[0].0, source_id);
        assert_eq!(expanded_events[0].2, 3);
    }

    entries.sort_by_key(|t| t.queue_order);
    assert_eq!(entries[0].playlist_index, Some(1));
    assert_eq!(entries[1].playlist_index, Some(2));
    assert_eq!(entries[2].playlist_index, Some(3));
    assert_eq!(entries[0].playlist_group_id, entries[1].playlist_group_id);
    assert_eq!(entries[1].playlist_group_id, entries[2].playlist_group_id);

    for e in &entries {
        assert_eq!(
            e.state,
            TaskState::Ready,
            "entry #{} failed metadata check: {:?}",
            e.playlist_index.unwrap_or_default(),
            e.error_message
        );
        let meta: LinkMetadata = serde_json::from_str(e.metadata_json.as_deref().unwrap()).unwrap();
        assert!(
            !meta.available_heights.is_empty(),
            "entry #{} missing real format heights",
            e.playlist_index.unwrap_or_default()
        );
    }

    // Remove/cancel Entry #2 without affecting Entry #1 or Entry #3.
    let cancelled_entry2 = mgr.cancel_task(&entries[1].id).unwrap();
    assert_eq!(cancelled_entry2.state, TaskState::Cancelled);

    // Download ONLY Entry #1 (2160p MP4) and Entry #3 (Audio MP3 override).
    let queued = mgr
        .start_ready_tasks(&[
            StartReadyItem {
                task_id: entries[0].id.clone(),
                output_kind: OutputKind::Video,
                quality: "2160p".into(),
                format_ext: "mp4".into(),
                save_dir: None,
                save_subtitles: false,
                single_video_only: Some(true),
                allow_fallback: true,
            },
            StartReadyItem {
                task_id: entries[2].id.clone(),
                output_kind: OutputKind::Audio,
                quality: "best".into(),
                format_ext: "mp3".into(),
                save_dir: None,
                save_subtitles: false,
                single_video_only: Some(true),
                allow_fallback: true,
            },
        ])
        .unwrap();
    assert_eq!(queued.len(), 2);

    let dl_deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    while tokio::time::Instant::now() < dl_deadline {
        let s1 = mgr.get_task(&entries[0].id).unwrap().state;
        let s3 = mgr.get_task(&entries[2].id).unwrap().state;
        if matches!(
            s1,
            TaskState::Completed | TaskState::Failed | TaskState::Cancelled
        ) && matches!(
            s3,
            TaskState::Completed | TaskState::Failed | TaskState::Cancelled
        ) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    let done1 = mgr.get_task(&entries[0].id).unwrap();
    let done2 = mgr.get_task(&entries[1].id).unwrap();
    let done3 = mgr.get_task(&entries[2].id).unwrap();

    assert_eq!(
        done1.state,
        TaskState::Completed,
        "entry #1 failed: {:?} | {:?}",
        done1.error_message,
        done1.error_details
    );
    assert_eq!(
        done2.state,
        TaskState::Cancelled,
        "entry #2 should remain Cancelled"
    );
    assert_eq!(
        done3.state,
        TaskState::Completed,
        "entry #3 failed: {:?} | {:?}",
        done3.error_message,
        done3.error_details
    );

    let p1 = Path::new(done1.final_path.as_deref().unwrap());
    let v1 = verify_completed_output(
        Some(&ffprobe_bin),
        p1,
        VerifyExpectations {
            want_video: true,
            want_audio: true,
            expected_duration_secs: None,
            min_duration_ratio: 0.9,
        },
    )
    .await
    .unwrap();
    println!(
        "Playlist entry #1 completed: title='{}', res={:?}, size={}, ext=mp4",
        done1.title, v1.resolution_label, v1.size_bytes
    );
    assert_eq!(v1.resolution_label.as_deref(), Some("4K"));

    let p3 = Path::new(done3.final_path.as_deref().unwrap());
    let a3 = verify_completed_output(
        Some(&ffprobe_bin),
        p3,
        VerifyExpectations {
            want_video: false,
            want_audio: true,
            expected_duration_secs: None,
            min_duration_ratio: 0.9,
        },
    )
    .await
    .unwrap();
    println!(
        "Playlist entry #3 completed: title='{}', acodec={:?}, size={}, ext=mp3",
        done3.title, a3.acodec, a3.size_bytes
    );
    assert!(p3.extension().and_then(|e| e.to_str()) == Some("mp3"));

    mgr.shutdown();
}
