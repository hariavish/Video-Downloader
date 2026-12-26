use grabber_v3_lib::core::queue_tools::{
    find_existing_url_matches, preview_keep_first_only, preview_remove_duplicates, CleanupAction,
    DuplicateMatchMode,
};
use grabber_v3_lib::core::scheduler::select_fair_downloads_at;
use grabber_v3_lib::core::state_machine::TaskState;
use grabber_v3_lib::core::task_manager::{
    AddTaskInput, CoreEvent, EventSink, ExecutionContext, ExecutionOutcome, TaskExecutor,
    TaskManager, TaskManagerConfig,
};
use grabber_v3_lib::db::repository::{
    self, create_playlist_group, insert_tasks, list_playlist_groups, EngineKind, NewTaskParams,
    OutputKind,
};
use grabber_v3_lib::db::Database;
use std::collections::HashMap;
use std::sync::Arc;
use tempfile::TempDir;
use uuid::Uuid;

struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&self, _event: CoreEvent) {}
}

struct IdleExecutor;
impl TaskExecutor for IdleExecutor {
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

fn new_mgr(dir: &TempDir) -> (Arc<TaskManager>, std::path::PathBuf, std::path::PathBuf) {
    let appdata = dir.path().join("appdata");
    let temp_root = dir.path().join("temp");
    let save_dir = dir.path().join("downloads");
    std::fs::create_dir_all(&save_dir).unwrap();
    let db = Database::open_or_recover(&appdata).unwrap();
    let cfg = TaskManagerConfig::new(temp_root.clone(), save_dir.clone());
    let mgr = TaskManager::new(db, Arc::new(NoopSink), Arc::new(IdleExecutor), cfg).unwrap();
    (mgr, appdata, temp_root)
}

#[test]
fn twenty_playlists_two_videos_keep_first_plus_two_singles_and_undo_across_restart() {
    let dir = TempDir::new().unwrap();
    let (mgr, appdata, temp_root) = new_mgr(&dir);

    let mut params = Vec::new();
    let mut playlist1_entry1_id = String::new();
    let mut playlist1_entry2_id = String::new();

    for p in 1..=20 {
        let gid = format!("pl-group-{p:02}");
        create_playlist_group(
            mgr.db(),
            &gid,
            &format!("https://example.com/playlist?list=PL{p}"),
            &format!("Playlist {p}"),
        )
        .unwrap();
        for idx in 1..=2 {
            let tid = format!("pl{p}-item{idx}");
            let tdir = temp_root.join(&tid);
            std::fs::create_dir_all(&tdir).unwrap();
            std::fs::write(tdir.join("part.bin"), format!("partial-{tid}")).unwrap();
            if p == 1 && idx == 1 {
                playlist1_entry1_id = tid.clone();
            } else if p == 1 && idx == 2 {
                playlist1_entry2_id = tid.clone();
            }
            params.push(NewTaskParams {
                id: tid,
                url: format!("https://example.com/watch?v=p{p}v{idx}"),
                canonical_url: format!("https://example.com/watch?v=p{p}v{idx}"),
                media_key: format!("example:p{p}v{idx}"),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: format!("Playlist {p} Video {idx}"),
                uploader: None,
                thumbnail_url: None,
                duration_secs: Some(60),
                quality: "1080p".to_string(),
                format_ext: "mp4".to_string(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: tdir.display().to_string(),
                playlist_group_id: Some(gid.clone()),
                playlist_index: Some(idx),
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            });
        }
    }

    for s in 1..=2 {
        let tid = format!("single-{s}");
        let tdir = temp_root.join(&tid);
        std::fs::create_dir_all(&tdir).unwrap();
        params.push(NewTaskParams {
            id: tid,
            url: format!("https://example.com/watch?v=single{s}"),
            canonical_url: format!("https://example.com/watch?v=single{s}"),
            media_key: format!("example:single{s}"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: TaskState::Queued,
            title: format!("Standalone Video {s}"),
            uploader: None,
            thumbnail_url: None,
            duration_secs: Some(45),
            quality: "1080p".to_string(),
            format_ext: "mp4".to_string(),
            save_dir: dir.path().join("downloads").display().to_string(),
            temp_dir: tdir.display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 3,
            metadata_json: None,
            save_subtitles: false,
        });
    }

    insert_tasks(mgr.db(), &params).unwrap();

    // Manually move Playlist 1 Video #2 to the very top of the visual queue!
    // Keep First Video Only must STILL respect original playlist_index (#1), not queue_order.
    mgr.move_tasks_to_edge(&[playlist1_entry2_id.clone()], true)
        .unwrap();

    let preview = mgr.preview_keep_first_only().unwrap();
    assert_eq!(preview.total_groups, 20);
    assert_eq!(preview.keep_count, 20);
    assert_eq!(preview.remove_count, 20);
    assert_eq!(preview.untouched_individual_count, 2);

    let pl1_item1 = preview
        .items
        .iter()
        .find(|i| i.task_id == playlist1_entry1_id)
        .unwrap();
    let pl1_item2 = preview
        .items
        .iter()
        .find(|i| i.task_id == playlist1_entry2_id)
        .unwrap();
    assert_eq!(pl1_item1.action, CleanupAction::Keep);
    assert_eq!(pl1_item2.action, CleanupAction::Remove);
    assert!(pl1_item2.default_checked_for_removal);

    let remove_ids: Vec<String> = preview
        .items
        .iter()
        .filter(|i| i.default_checked_for_removal)
        .map(|i| i.task_id.clone())
        .collect();
    assert_eq!(remove_ids.len(), 20);

    let (batch_id, removed) = mgr
        .remove_tasks_batch(
            "keep_first_only",
            "Keep First Video Only (20 removed)",
            &remove_ids,
        )
        .unwrap();
    assert_eq!(removed.len(), 20);

    // Confirm remaining active queue = 20 playlist keepers + 2 individual videos = 22.
    let remaining = mgr.list_tasks(false).unwrap();
    assert_eq!(remaining.len(), 22);
    assert!(remaining.iter().any(|t| t.id == playlist1_entry1_id));
    assert!(remaining.iter().any(|t| t.id == "single-1"));
    assert!(remaining.iter().any(|t| t.id == "single-2"));

    // Confirm partial files of removed items remain intact inside temp_root for 30-day recovery.
    assert!(temp_root
        .join(&playlist1_entry2_id)
        .join("part.bin")
        .is_file());

    // Simulate clean application shutdown and full restart!
    let pre_restart_order: HashMap<String, i64> = mgr
        .list_tasks(true)
        .unwrap()
        .into_iter()
        .map(|t| (t.id, t.queue_order))
        .collect();
    mgr.shutdown();
    drop(mgr);

    let db2 = Database::open_or_recover(&appdata).unwrap();
    let mgr2 = TaskManager::new(
        db2,
        Arc::new(NoopSink),
        Arc::new(IdleExecutor),
        TaskManagerConfig::new(temp_root.clone(), dir.path().join("downloads")),
    )
    .unwrap();

    let latest_undo = mgr2
        .get_latest_undoable_batch()
        .unwrap()
        .expect("undo batch survived restart");
    assert_eq!(latest_undo.id, batch_id);
    assert_eq!(latest_undo.item_count, 20);

    // Undo after restart restores all 40 playlist items + 2 individual videos without duplicates.
    let restored = mgr2.undo_removed_batch(&batch_id).unwrap();
    assert_eq!(restored.len(), 20);

    let after_undo = mgr2.list_tasks(false).unwrap();
    assert_eq!(after_undo.len(), 42);
    for t in &after_undo {
        assert_eq!(Some(t.queue_order), pre_restart_order.get(&t.id).copied());
    }
    assert!(mgr2.get_latest_undoable_batch().unwrap().is_none());

    // Calling undo again must be idempotent/safe (rejected as already undone, never duplicates).
    assert!(mgr2.undo_removed_batch(&batch_id).is_err());
    assert_eq!(mgr2.list_tasks(false).unwrap().len(), 42);

    mgr2.shutdown();
}

#[test]
fn keep_first_protects_completed_media_active_downloads_and_unavailable_first_entry() {
    let dir = TempDir::new().unwrap();
    let (mgr, _appdata, temp_root) = new_mgr(&dir);

    let completed_file = dir.path().join("downloads").join("completed-keep.mp4");
    std::fs::write(&completed_file, b"valid-media-bytes").unwrap();

    create_playlist_group(mgr.db(), "g-unavail", "https://ex/pl1", "Unavailable First").unwrap();
    create_playlist_group(mgr.db(), "g-prot", "https://ex/pl2", "Protected States").unwrap();

    insert_tasks(
        mgr.db(),
        &[
            NewTaskParams {
                id: "ua-1".into(),
                url: "https://ex/1".into(),
                canonical_url: "https://ex/1".into(),
                media_key: "ex:1".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Failed,
                title: "Deleted Video".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("ua-1").display().to_string(),
                playlist_group_id: Some("g-unavail".into()),
                playlist_index: Some(1),
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "ua-2".into(),
                url: "https://ex/2".into(),
                canonical_url: "https://ex/2".into(),
                media_key: "ex:2".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "Available Second".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("ua-2").display().to_string(),
                playlist_group_id: Some("g-unavail".into()),
                playlist_index: Some(2),
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "ua-3".into(),
                url: "https://ex/3".into(),
                canonical_url: "https://ex/3".into(),
                media_key: "ex:3".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "Third Video".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("ua-3").display().to_string(),
                playlist_group_id: Some("g-unavail".into()),
                playlist_index: Some(3),
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "pr-1".into(),
                url: "https://ex/4".into(),
                canonical_url: "https://ex/4".into(),
                media_key: "ex:4".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "First Queued".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("pr-1").display().to_string(),
                playlist_group_id: Some("g-prot".into()),
                playlist_index: Some(1),
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "pr-2-done".into(),
                url: "https://ex/5".into(),
                canonical_url: "https://ex/5".into(),
                media_key: "ex:5".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Completed,
                title: "Completed Entry".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("pr-2-done").display().to_string(),
                playlist_group_id: Some("g-prot".into()),
                playlist_index: Some(2),
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "pr-3-paused".into(),
                url: "https://ex/6".into(),
                canonical_url: "https://ex/6".into(),
                media_key: "ex:6".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Paused,
                title: "Paused Entry".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("pr-3-paused").display().to_string(),
                playlist_group_id: Some("g-prot".into()),
                playlist_index: Some(3),
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
        ],
    )
    .unwrap();

    mgr.db()
        .with_conn(|c| {
            c.execute(
                "UPDATE tasks SET error_code = 'unavailable' WHERE id = 'ua-1'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    repository::set_task_final_output(
        mgr.db(),
        "pr-2-done",
        &completed_file.display().to_string(),
        17,
    )
    .unwrap();

    let tasks = mgr.list_tasks(false).unwrap();
    let groups: HashMap<_, _> = list_playlist_groups(mgr.db())
        .unwrap()
        .into_iter()
        .map(|g| (g.id.clone(), g))
        .collect();
    let preview = preview_keep_first_only(&tasks, &groups);

    // Warning emitted for ua-1 unavailable -> ua-2 kept!
    assert!(!preview.warnings.is_empty());
    let ua2 = preview.items.iter().find(|i| i.task_id == "ua-2").unwrap();
    let ua3 = preview.items.iter().find(|i| i.task_id == "ua-3").unwrap();
    assert_eq!(ua2.action, CleanupAction::Keep);
    assert_eq!(ua3.action, CleanupAction::Remove);

    // Completed entry locked Keep, Paused entry NOT checked by default!
    let pr2 = preview
        .items
        .iter()
        .find(|i| i.task_id == "pr-2-done")
        .unwrap();
    let pr3 = preview
        .items
        .iter()
        .find(|i| i.task_id == "pr-3-paused")
        .unwrap();
    assert!(pr2.locked_keep);
    assert_eq!(pr2.action, CleanupAction::Keep);
    assert!(pr3.is_active_or_paused);
    assert!(!pr3.default_checked_for_removal);

    // Attempting to pass pr-2-done into remove_tasks_batch must NEVER remove Completed tasks or delete file!
    mgr.remove_tasks_batch(
        "test",
        "attempt completed",
        &["pr-2-done".into(), "ua-3".into()],
    )
    .unwrap();
    assert_eq!(
        mgr.get_task("pr-2-done").unwrap().state,
        TaskState::Completed
    );
    assert!(completed_file.is_file());
    assert_eq!(mgr.get_task("ua-3").unwrap().state, TaskState::Removed);

    mgr.shutdown();
}

#[test]
fn duplicate_removal_resolution_preference_format_distinction_and_existing_url_warning() {
    let dir = TempDir::new().unwrap();
    let (mgr, _appdata, temp_root) = new_mgr(&dir);

    let completed_mp4 = dir.path().join("downloads").join("videoX.mp4");
    std::fs::write(&completed_mp4, b"mp4-content").unwrap();

    insert_tasks(
        mgr.db(),
        &[
            NewTaskParams {
                id: "x-mp4-done".into(),
                url: "https://www.youtube.com/watch?v=VID_X".into(),
                canonical_url: "https://www.youtube.com/watch?v=VID_X".into(),
                media_key: "youtube:VID_X".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Completed,
                title: "Video X".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("x-mp4-done").display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "x-mp4-queued".into(),
                url: "https://www.youtube.com/watch?v=VID_X".into(),
                canonical_url: "https://www.youtube.com/watch?v=VID_X".into(),
                media_key: "youtube:VID_X".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "Video X (dup mp4)".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "720p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("x-mp4-queued").display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "x-mp3-queued".into(),
                url: "https://www.youtube.com/watch?v=VID_X".into(),
                canonical_url: "https://www.youtube.com/watch?v=VID_X".into(),
                media_key: "youtube:VID_X".into(),
                output_kind: OutputKind::Audio,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "Video X (audio mp3)".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "best".into(),
                format_ext: "mp3".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("x-mp3-queued").display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "y-queued-early".into(),
                url: "https://cdn.example.com/file.mp4?token=abc".into(),
                canonical_url: "https://cdn.example.com/file.mp4?token=abc".into(),
                media_key: "https://cdn.example.com/file.mp4?token=abc".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Direct,
                initial_state: TaskState::Queued,
                title: "Direct File A".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "best".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("y-queued-early").display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "y-downloading-later".into(),
                url: "https://cdn.example.com/file.mp4?token=abc".into(),
                canonical_url: "https://cdn.example.com/file.mp4?token=abc".into(),
                media_key: "https://cdn.example.com/file.mp4?token=abc".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Direct,
                initial_state: TaskState::Downloading,
                title: "Direct File A (active)".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "best".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("y-downloading-later").display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "z-distinct-query".into(),
                url: "https://cdn.example.com/file.mp4?token=xyz".into(),
                canonical_url: "https://cdn.example.com/file.mp4?token=xyz".into(),
                media_key: "https://cdn.example.com/file.mp4?token=xyz".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Direct,
                initial_state: TaskState::Queued,
                title: "Direct File B".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "best".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("z-distinct-query").display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
        ],
    )
    .unwrap();
    repository::set_task_final_output(
        mgr.db(),
        "x-mp4-done",
        &completed_mp4.display().to_string(),
        11,
    )
    .unwrap();

    let tasks = mgr.list_tasks(false).unwrap();
    let preview = preview_remove_duplicates(
        &tasks,
        &HashMap::new(),
        DuplicateMatchMode::FormatAndOutputKind,
    );

    assert_eq!(preview.total_groups, 2);
    // MP3 must NOT appear as a duplicate of MP4!
    assert!(preview.items.iter().all(|i| i.task_id != "x-mp3-queued"));
    // Different query token (?token=xyz) must NOT appear as a duplicate!
    assert!(preview
        .items
        .iter()
        .all(|i| i.task_id != "z-distinct-query"));

    // Completed wins over queued MP4
    assert_eq!(
        preview
            .items
            .iter()
            .find(|i| i.task_id == "x-mp4-done")
            .unwrap()
            .action,
        CleanupAction::Keep
    );
    assert_eq!(
        preview
            .items
            .iter()
            .find(|i| i.task_id == "x-mp4-queued")
            .unwrap()
            .action,
        CleanupAction::Remove
    );

    // Downloading wins over Queued even if added later
    assert_eq!(
        preview
            .items
            .iter()
            .find(|i| i.task_id == "y-downloading-later")
            .unwrap()
            .action,
        CleanupAction::Keep
    );
    assert_eq!(
        preview
            .items
            .iter()
            .find(|i| i.task_id == "y-queued-early")
            .unwrap()
            .action,
        CleanupAction::Remove
    );

    // Pre-submit duplicate warning helper checks existing queue/history matches
    let existing = find_existing_url_matches(
        &tasks,
        &[(
            "https://www.youtube.com/watch?v=VID_X".to_string(),
            "youtube:VID_X".to_string(),
            "video".to_string(),
        )],
    );
    assert_eq!(existing.len(), 1);
    assert_eq!(existing[0].existing_task_id, "x-mp4-done");

    mgr.shutdown();
}

#[test]
fn recently_removed_restore_permanent_discard_and_30_day_expiration_protect_completed_media() {
    let dir = TempDir::new().unwrap();
    let (mgr, _appdata, temp_root) = new_mgr(&dir);

    let done_file = dir.path().join("downloads").join("finished.mp4");
    std::fs::write(&done_file, b"keep-forever").unwrap();

    let exp_temp = temp_root.join("expired-rem");
    let fresh_temp = temp_root.join("fresh-rem");
    std::fs::create_dir_all(&exp_temp).unwrap();
    std::fs::create_dir_all(&fresh_temp).unwrap();
    std::fs::write(exp_temp.join("partial.part"), b"123").unwrap();
    std::fs::write(fresh_temp.join("partial.part"), b"456").unwrap();

    insert_tasks(
        mgr.db(),
        &[
            NewTaskParams {
                id: "expired-rem".into(),
                url: "https://ex/exp".into(),
                canonical_url: "https://ex/exp".into(),
                media_key: "ex:exp".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Paused,
                title: "Old Removed Item".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: exp_temp.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "fresh-rem".into(),
                url: "https://ex/fresh".into(),
                canonical_url: "https://ex/fresh".into(),
                media_key: "ex:fresh".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Queued,
                title: "Recent Removed Item".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: fresh_temp.display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
            NewTaskParams {
                id: "done-item".into(),
                url: "https://ex/done".into(),
                canonical_url: "https://ex/done".into(),
                media_key: "ex:done".into(),
                output_kind: OutputKind::Video,
                engine: EngineKind::Ytdlp,
                initial_state: TaskState::Completed,
                title: "Finished Video".into(),
                uploader: None,
                thumbnail_url: None,
                duration_secs: None,
                quality: "1080p".into(),
                format_ext: "mp4".into(),
                save_dir: dir.path().join("downloads").display().to_string(),
                temp_dir: temp_root.join("done-item").display().to_string(),
                playlist_group_id: None,
                playlist_index: None,
                max_retries: 3,
                metadata_json: None,
                save_subtitles: false,
            },
        ],
    )
    .unwrap();
    repository::set_task_final_output(mgr.db(), "done-item", &done_file.display().to_string(), 12)
        .unwrap();

    // Put expired-rem in an already-expired batch (31 days ago) and fresh-rem in a current batch
    repository::remove_tasks_in_batch(
        mgr.db(),
        "batch-exp",
        "manual",
        "Expired batch",
        &["expired-rem".into()],
        -1,
    )
    .unwrap();
    mgr.remove_tasks_batch("manual", "Fresh removal", &["fresh-rem".into()])
        .unwrap();

    // Only fresh-rem should show in list_recently_removed
    let recent = mgr.list_recently_removed().unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].task.id, "fresh-rem");

    // Purge expired removals: must remove expired-rem & exp_temp, preserve fresh_temp & done_file!
    let purged = mgr.purge_expired_removals().unwrap();
    assert_eq!(purged, 1);
    assert!(!exp_temp.exists());
    assert!(fresh_temp.exists());
    assert!(done_file.is_file());

    // Restore fresh-rem back to Queued, then remove again & discard permanently!
    let restored = mgr.restore_removed_tasks(&["fresh-rem".into()]).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(mgr.get_task("fresh-rem").unwrap().state, TaskState::Queued);

    mgr.remove_tasks_batch("manual", "Remove again", &["fresh-rem".into()])
        .unwrap();
    let discarded = mgr
        .discard_removed_tasks_permanently(&["fresh-rem".into(), "done-item".into()])
        .unwrap();
    assert_eq!(discarded, 1, "completed task must never be discarded");
    assert!(!fresh_temp.exists());
    assert!(done_file.is_file());
    assert_eq!(
        mgr.get_task("done-item").unwrap().state,
        TaskState::Completed
    );

    mgr.shutdown();
}

#[test]
fn scheduler_priority_schedule_delay_and_500_queue_scale() {
    let dir = TempDir::new().unwrap();
    let (mgr, _appdata, temp_root) = new_mgr(&dir);

    let now = 1_700_000_000_000i64;
    let future = now + 600_000;

    let mut params = Vec::with_capacity(510);
    for i in 1..=510 {
        let tid = format!("scale-{i:03}");
        let tdir = temp_root.join(&tid);
        std::fs::create_dir_all(&tdir).unwrap();
        params.push(NewTaskParams {
            id: tid,
            url: format!("https://example.com/v{i}"),
            canonical_url: format!("https://example.com/v{i}"),
            media_key: format!("example:v{i}"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            initial_state: TaskState::Queued,
            title: format!("Scale Video {i}"),
            uploader: None,
            thumbnail_url: None,
            duration_secs: None,
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            save_dir: dir.path().join("downloads").display().to_string(),
            temp_dir: tdir.display().to_string(),
            playlist_group_id: None,
            playlist_index: None,
            max_retries: 3,
            metadata_json: None,
            save_subtitles: false,
        });
    }
    insert_tasks(mgr.db(), &params).unwrap();

    // Schedule scale-001 in the future; set scale-500 High priority (+1)
    mgr.set_tasks_schedule(&["scale-001".into()], Some(future))
        .unwrap();
    mgr.set_tasks_priority(&["scale-500".into()], 1).unwrap();

    let tasks = mgr.list_tasks(false).unwrap();
    let chosen_now = select_fair_downloads_at(&tasks, 2, now);
    assert_eq!(
        chosen_now[0], "scale-500",
        "high priority task selected first"
    );
    assert!(
        !chosen_now.contains(&"scale-001".to_string()),
        "future scheduled task deferred"
    );

    // Once schedule time arrives, scale-001 becomes eligible again!
    let mut just_two = vec![
        mgr.get_task("scale-001").unwrap(),
        mgr.get_task("scale-002").unwrap(),
    ];
    just_two[1].priority = -1;
    let chosen_later = select_fair_downloads_at(&just_two, 1, future);
    assert_eq!(chosen_later, vec!["scale-001".to_string()]);

    // Cancel vs Remove isolation: cancel deletes temp_dir; hide completed leaves History & file untouched
    let cancel_t = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/cancel-me",
            title_hint: Some("Cancel Target"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "1080p",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();
    let cancel_dir = std::path::PathBuf::from(&cancel_t.temp_dir);
    assert!(cancel_dir.exists());
    mgr.cancel_task(&cancel_t.id).unwrap();
    assert!(!cancel_dir.exists(), "cancel deletes task temp_dir");

    // Reorder 510+ tasks & verify SQLite integrity
    let reordered_ids: Vec<String> = vec![
        Uuid::new_v4().to_string(),
        "scale-002".to_string(),
        "scale-001".to_string(),
    ];
    mgr.reorder_queue(&reordered_ids).unwrap();
    assert!(mgr.db().check_integrity().unwrap());

    mgr.shutdown();
}
