use crate::core::state_machine::TaskState;
use crate::db::repository::{OutputKind, PlaylistGroupRecord, TaskRecord};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupKind {
    KeepFirstOnly,
    RemoveDuplicates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupAction {
    Keep,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateMatchMode {
    #[default]
    FormatAndOutputKind,
    FormatQualityAndKind,
    OutputKindOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupPreviewItem {
    pub task_id: String,
    pub title: String,
    pub state: TaskState,
    pub playlist_group_id: Option<String>,
    pub playlist_title: Option<String>,
    pub playlist_index: Option<i64>,
    pub output_kind: OutputKind,
    pub format_ext: String,
    pub quality: String,
    pub action: CleanupAction,
    pub default_checked_for_removal: bool,
    pub locked_keep: bool,
    pub is_active_or_paused: bool,
    pub reason: String,
    pub duplicate_group_key: Option<String>,
    pub retained_task_id: Option<String>,
    pub retained_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupPreview {
    pub kind: CleanupKind,
    pub total_groups: usize,
    pub keep_count: usize,
    pub remove_count: usize,
    pub untouched_individual_count: usize,
    pub warnings: Vec<String>,
    pub items: Vec<CleanupPreviewItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExistingUrlMatch {
    pub url: String,
    pub existing_task_id: String,
    pub existing_title: String,
    pub existing_state: TaskState,
    pub output_kind: OutputKind,
    pub format_ext: String,
}

fn is_unavailable_entry(task: &TaskRecord) -> bool {
    task.state == TaskState::Failed && task.error_code.as_deref() == Some("unavailable")
}

fn is_active_or_paused(state: TaskState) -> bool {
    matches!(
        state,
        TaskState::Downloading | TaskState::Processing | TaskState::Retrying | TaskState::Paused
    )
}

/// Generates a preview for **Keep First Video Only**:
/// - Operates strictly on playlist-associated entries (never standalone videos).
/// - Uses original `playlist_index` regardless of manual `queue_order` reordering.
/// - Preserves completed media unconditionally.
/// - Flags unavailable first entries and falls back to the next available playlist entry.
/// - Shows active/paused non-first entries as unchecked by default so they are only stopped if selected.
pub fn preview_keep_first_only(
    tasks: &[TaskRecord],
    groups: &HashMap<String, PlaylistGroupRecord>,
) -> CleanupPreview {
    let mut playlist_buckets: BTreeMap<String, Vec<&TaskRecord>> = BTreeMap::new();
    let mut untouched_individual_count = 0usize;

    for t in tasks {
        if t.state == TaskState::Removed {
            continue;
        }
        if let Some(gid) = &t.playlist_group_id {
            playlist_buckets.entry(gid.clone()).or_default().push(t);
        } else if t.state != TaskState::Completed || !t.hidden_from_queue {
            untouched_individual_count += 1;
        }
    }

    let mut items = Vec::new();
    let mut warnings = Vec::new();
    let mut keep_count = 0usize;
    let mut remove_count = 0usize;

    // Sort groups deterministically by earliest creation/first entry
    let mut ordered_groups: Vec<(String, Vec<&TaskRecord>)> =
        playlist_buckets.into_iter().collect();
    ordered_groups.sort_by_key(|(_gid, list)| {
        list.iter()
            .map(|t| (t.created_at, t.queue_order))
            .min()
            .unwrap_or((i64::MAX, i64::MAX))
    });

    for (gid, mut entries) in ordered_groups {
        // Strictly sort by original playlist_index, NEVER manual queue_order!
        entries.sort_by_key(|t| {
            (
                t.playlist_index.unwrap_or(i64::MAX),
                t.created_at,
                t.id.clone(),
            )
        });

        let playlist_title = groups
            .get(&gid)
            .map(|g| g.title.clone())
            .or_else(|| Some("Playlist".to_string()));

        // Pick the lowest original playlist_index entry that isn't permanently unavailable.
        let keeper_idx = entries
            .iter()
            .position(|t| !is_unavailable_entry(t))
            .unwrap_or(0);

        if keeper_idx > 0 {
            let first_unavailable = entries[0];
            let next_kept = entries[keeper_idx];
            warnings.push(format!(
                "{}: first entry (#{} '{}') is unavailable; keeping next available entry (#{} '{}').",
                playlist_title.as_deref().unwrap_or("Playlist"),
                first_unavailable.playlist_index.unwrap_or(1),
                first_unavailable.title,
                next_kept.playlist_index.unwrap_or((keeper_idx + 1) as i64),
                next_kept.title
            ));
        }

        let retained_task = entries[keeper_idx];

        for (pos, t) in entries.iter().enumerate() {
            let is_keeper = pos == keeper_idx;
            let active_or_paused = is_active_or_paused(t.state);

            if is_keeper || t.state == TaskState::Completed {
                keep_count += 1;
                let reason = if t.state == TaskState::Completed && !is_keeper {
                    "Completed download — completed files are never removed".to_string()
                } else if keeper_idx > 0 && is_keeper {
                    format!(
                        "Lowest available original entry (#{} after #1 unavailable)",
                        t.playlist_index.unwrap_or((pos + 1) as i64)
                    )
                } else {
                    format!(
                        "First original entry (#{}) in playlist",
                        t.playlist_index.unwrap_or((pos + 1) as i64)
                    )
                };
                items.push(CleanupPreviewItem {
                    task_id: t.id.clone(),
                    title: t.title.clone(),
                    state: t.state,
                    playlist_group_id: t.playlist_group_id.clone(),
                    playlist_title: playlist_title.clone(),
                    playlist_index: t.playlist_index,
                    output_kind: t.output_kind,
                    format_ext: t.format_ext.clone(),
                    quality: t.quality.clone(),
                    action: CleanupAction::Keep,
                    default_checked_for_removal: false,
                    locked_keep: true,
                    is_active_or_paused: active_or_paused,
                    reason,
                    duplicate_group_key: None,
                    retained_task_id: Some(retained_task.id.clone()),
                    retained_title: Some(retained_task.title.clone()),
                });
            } else {
                let default_checked = !active_or_paused;
                if default_checked {
                    remove_count += 1;
                } else {
                    keep_count += 1;
                }
                let reason = if active_or_paused {
                    format!(
                        "Subsequent playlist entry (#{}) is active or paused — unchecked by default so it isn't stopped unexpectedly",
                        t.playlist_index.unwrap_or((pos + 1) as i64)
                    )
                } else {
                    format!(
                        "Subsequent playlist entry (#{}; keeping #{})",
                        t.playlist_index.unwrap_or((pos + 1) as i64),
                        retained_task
                            .playlist_index
                            .unwrap_or((keeper_idx + 1) as i64)
                    )
                };
                items.push(CleanupPreviewItem {
                    task_id: t.id.clone(),
                    title: t.title.clone(),
                    state: t.state,
                    playlist_group_id: t.playlist_group_id.clone(),
                    playlist_title: playlist_title.clone(),
                    playlist_index: t.playlist_index,
                    output_kind: t.output_kind,
                    format_ext: t.format_ext.clone(),
                    quality: t.quality.clone(),
                    action: CleanupAction::Remove,
                    default_checked_for_removal: default_checked,
                    locked_keep: false,
                    is_active_or_paused: active_or_paused,
                    reason,
                    duplicate_group_key: None,
                    retained_task_id: Some(retained_task.id.clone()),
                    retained_title: Some(retained_task.title.clone()),
                });
            }
        }
    }

    CleanupPreview {
        kind: CleanupKind::KeepFirstOnly,
        total_groups: ordered_groups_len_from_items(&items),
        keep_count,
        remove_count,
        untouched_individual_count,
        warnings,
        items,
    }
}

fn ordered_groups_len_from_items(items: &[CleanupPreviewItem]) -> usize {
    let mut set = std::collections::HashSet::new();
    for i in items {
        if let Some(g) = &i.playlist_group_id {
            set.insert(g.as_str());
        }
    }
    set.len()
}

pub fn build_duplicate_key(task: &TaskRecord, mode: DuplicateMatchMode) -> String {
    let base_media = if !task.media_key.trim().is_empty() {
        task.media_key.trim().to_ascii_lowercase()
    } else {
        task.canonical_url.trim().to_string()
    };
    let kind = task.output_kind.as_str();
    match mode {
        DuplicateMatchMode::OutputKindOnly => format!("{base_media}|{kind}"),
        DuplicateMatchMode::FormatAndOutputKind => {
            format!(
                "{base_media}|{kind}|{}",
                task.format_ext.trim().to_ascii_lowercase()
            )
        }
        DuplicateMatchMode::FormatQualityAndKind => {
            format!(
                "{base_media}|{kind}|{}|{}",
                task.format_ext.trim().to_ascii_lowercase(),
                task.quality.trim().to_ascii_lowercase()
            )
        }
    }
}

fn duplicate_retention_rank(task: &TaskRecord) -> (u8, i64, i64, String) {
    let tier = match task.state {
        TaskState::Completed => 0,
        TaskState::Downloading | TaskState::Processing | TaskState::Retrying => 1,
        TaskState::Paused => 2,
        _ => 3,
    };
    (tier, task.created_at, task.queue_order, task.id.clone())
}

/// Generates a preview for **Remove Duplicates**:
/// - Groups by media identity + output kind (+ format/quality per mode) so MP3 and MP4 stay distinct.
/// - Prefers keeping: (1) Completed copy, (2) Actively downloading copy, (3) Earliest-added copy.
/// - Never proposes removing Completed copies.
pub fn preview_remove_duplicates(
    tasks: &[TaskRecord],
    groups: &HashMap<String, PlaylistGroupRecord>,
    mode: DuplicateMatchMode,
) -> CleanupPreview {
    let mut buckets: BTreeMap<String, Vec<&TaskRecord>> = BTreeMap::new();
    for t in tasks {
        if t.state == TaskState::Removed || t.state == TaskState::Cancelled {
            continue;
        }
        let key = build_duplicate_key(t, mode);
        buckets.entry(key).or_default().push(t);
    }

    let mut items = Vec::new();
    let mut warnings = Vec::new();
    let mut dup_groups = 0usize;
    let mut keep_count = 0usize;
    let mut remove_count = 0usize;

    for (key, mut list) in buckets {
        if list.len() < 2 {
            continue;
        }
        // Only treat as a cleanup candidate group if at least one non-completed entry exists,
        // or show completed duplicates cleanly as protected if desired? Wait: if ALL copies
        // are Completed history items, nothing in the queue can be removed, so skip!
        if list.iter().all(|t| t.state == TaskState::Completed) {
            continue;
        }

        dup_groups += 1;
        list.sort_by_key(|t| duplicate_retention_rank(t));
        let winner = list[0];

        let mut active_siblings = 0usize;
        for (idx, t) in list.iter().enumerate() {
            let playlist_title = t
                .playlist_group_id
                .as_ref()
                .and_then(|gid| groups.get(gid))
                .map(|g| g.title.clone());
            let active_running = matches!(
                t.state,
                TaskState::Downloading | TaskState::Processing | TaskState::Retrying
            );
            let active_or_paused = is_active_or_paused(t.state);

            if idx == 0 || t.state == TaskState::Completed {
                keep_count += 1;
                let reason = if t.state == TaskState::Completed {
                    "Completed copy — protected and kept".to_string()
                } else if active_running {
                    "Actively downloading — preferred copy to keep".to_string()
                } else if t.state == TaskState::Paused {
                    "Paused copy (partial download) — kept by default".to_string()
                } else {
                    "Earliest added matching copy — kept".to_string()
                };
                items.push(CleanupPreviewItem {
                    task_id: t.id.clone(),
                    title: t.title.clone(),
                    state: t.state,
                    playlist_group_id: t.playlist_group_id.clone(),
                    playlist_title,
                    playlist_index: t.playlist_index,
                    output_kind: t.output_kind,
                    format_ext: t.format_ext.clone(),
                    quality: t.quality.clone(),
                    action: CleanupAction::Keep,
                    default_checked_for_removal: false,
                    locked_keep: t.state == TaskState::Completed,
                    is_active_or_paused: active_or_paused,
                    reason,
                    duplicate_group_key: Some(key.clone()),
                    retained_task_id: Some(winner.id.clone()),
                    retained_title: Some(winner.title.clone()),
                });
            } else {
                if active_or_paused {
                    active_siblings += 1;
                }
                let default_checked = !active_or_paused;
                if default_checked {
                    remove_count += 1;
                } else {
                    keep_count += 1;
                }
                let reason = if active_running {
                    format!(
                        "Duplicate of '{}' — currently downloading so unchecked by default",
                        winner.title
                    )
                } else if t.state == TaskState::Paused {
                    format!(
                        "Duplicate of '{}' — paused (may hold partial download) so unchecked by default",
                        winner.title
                    )
                } else if winner.state == TaskState::Completed {
                    format!(
                        "Already completed as '{}' ({} {})",
                        winner.title,
                        winner.output_kind.as_str(),
                        winner.format_ext.to_ascii_uppercase()
                    )
                } else {
                    format!(
                        "Duplicate of '{}' ({} {})",
                        winner.title,
                        winner.output_kind.as_str(),
                        winner.format_ext.to_ascii_uppercase()
                    )
                };
                items.push(CleanupPreviewItem {
                    task_id: t.id.clone(),
                    title: t.title.clone(),
                    state: t.state,
                    playlist_group_id: t.playlist_group_id.clone(),
                    playlist_title,
                    playlist_index: t.playlist_index,
                    output_kind: t.output_kind,
                    format_ext: t.format_ext.clone(),
                    quality: t.quality.clone(),
                    action: CleanupAction::Remove,
                    default_checked_for_removal: default_checked,
                    locked_keep: false,
                    is_active_or_paused: is_active_or_paused(t.state),
                    reason,
                    duplicate_group_key: Some(key.clone()),
                    retained_task_id: Some(winner.id.clone()),
                    retained_title: Some(winner.title.clone()),
                });
            }
        }
        if active_siblings > 0 {
            warnings.push(format!(
                "One or more duplicates for '{}' are active or paused and unchecked by default.",
                winner.title
            ));
        }
    }

    CleanupPreview {
        kind: CleanupKind::RemoveDuplicates,
        total_groups: dup_groups,
        keep_count,
        remove_count,
        untouched_individual_count: 0,
        warnings,
        items,
    }
}

/// Checks whether candidate URLs/media keys already exist in the active queue or completed history.
pub fn find_existing_url_matches(
    tasks: &[TaskRecord],
    candidates: &[(String, String, String)], // (raw_url, media_key, output_kind_str)
) -> Vec<ExistingUrlMatch> {
    let mut matches = Vec::new();
    for (raw_url, media_key, out_kind) in candidates {
        let mk_lower = media_key.trim().to_ascii_lowercase();
        let url_trim = raw_url.trim();
        if let Some(found) = tasks.iter().find(|t| {
            t.state != TaskState::Removed
                && t.state != TaskState::Cancelled
                && t.output_kind.as_str() == out_kind
                && ((!mk_lower.is_empty() && t.media_key.to_ascii_lowercase() == mk_lower)
                    || t.canonical_url == url_trim
                    || t.url == url_trim)
        }) {
            matches.push(ExistingUrlMatch {
                url: raw_url.clone(),
                existing_task_id: found.id.clone(),
                existing_title: found.title.clone(),
                existing_state: found.state,
                output_kind: found.output_kind,
                format_ext: found.format_ext.clone(),
            });
        }
    }
    matches
}
