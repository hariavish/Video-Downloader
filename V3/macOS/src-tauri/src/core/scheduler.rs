use crate::core::state_machine::TaskState;
use crate::db::repository::TaskRecord;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, VecDeque};

#[derive(Debug, Clone, Copy)]
pub struct SchedulerLimits {
    pub max_concurrent_checks: usize,
    pub max_concurrent_downloads: usize,
}

impl Default for SchedulerLimits {
    fn default() -> Self {
        Self {
            max_concurrent_checks: 2,
            max_concurrent_downloads: 2,
        }
    }
}

/// Selects up to `available_slots` queued tasks using priority tiers (`priority DESC`) and
/// fair round-robin across playlist groups and standalone videos, ignoring tasks whose
/// `scheduled_start_at` timestamp is in the future relative to `chrono::Utc::now()`.
pub fn select_fair_downloads(tasks: &[TaskRecord], max_slots: usize) -> Vec<String> {
    select_fair_downloads_at(tasks, max_slots, chrono::Utc::now().timestamp_millis())
}

/// Deterministic timestamp variant of `select_fair_downloads` for unit testing scheduling.
pub fn select_fair_downloads_at(
    tasks: &[TaskRecord],
    max_slots: usize,
    now_ms: i64,
) -> Vec<String> {
    select_fair_downloads_with_retries(tasks, max_slots, now_ms, None)
}

/// Deterministic timestamp and retry-backoff-aware fair download selector.
/// Considers both `Queued` tasks and `Retrying` tasks whose retry backoff timestamp
/// (`retry_ready_at`) has elapsed and whose `scheduled_start_at` is due.
pub fn select_fair_downloads_with_retries(
    tasks: &[TaskRecord],
    max_slots: usize,
    now_ms: i64,
    retry_ready_at: Option<&HashMap<String, i64>>,
) -> Vec<String> {
    let active_count = tasks
        .iter()
        .filter(|t| matches!(t.state, TaskState::Downloading | TaskState::Processing))
        .count();
    let slots = max_slots.saturating_sub(active_count);
    if slots == 0 {
        return Vec::new();
    }

    let mut queued: Vec<&TaskRecord> = tasks
        .iter()
        .filter(|t| {
            let due_by_schedule = t.scheduled_start_at.is_none_or(|ts| ts <= now_ms);
            if !due_by_schedule {
                return false;
            }
            match t.state {
                TaskState::Queued => true,
                TaskState::Retrying => retry_ready_at
                    .and_then(|map| map.get(&t.id).copied())
                    .is_none_or(|ready_ms| ready_ms <= now_ms),
                _ => false,
            }
        })
        .collect();
    queued.sort_by_key(|t| (Reverse(t.priority), t.queue_order, t.created_at));

    type TierBuckets<'a> =
        BTreeMap<Reverse<i64>, BTreeMap<(i64, String), VecDeque<&'a TaskRecord>>>;

    // Group queued tasks by (Reverse(priority), bucket_order, bucket_key) so higher-priority
    // items always run before lower-priority ones while keeping fair round-robin inside each tier.
    let mut tier_buckets: TierBuckets<'_> = BTreeMap::new();
    let mut group_first_order: BTreeMap<(i64, String), i64> = BTreeMap::new();

    for task in queued {
        let bucket_key = match &task.playlist_group_id {
            Some(gid) => format!("pl:{gid}"),
            None => format!("single:{}", task.id),
        };
        let first_order = *group_first_order
            .entry((task.priority, bucket_key.clone()))
            .or_insert(task.queue_order);
        tier_buckets
            .entry(Reverse(task.priority))
            .or_default()
            .entry((first_order, bucket_key))
            .or_default()
            .push_back(task);
    }

    let mut selected = Vec::with_capacity(slots);

    for (_prio, buckets) in tier_buckets {
        let mut ring: VecDeque<VecDeque<&TaskRecord>> = buckets.into_values().collect();
        while selected.len() < slots {
            let Some(mut bucket) = ring.pop_front() else {
                break;
            };
            if let Some(next_task) = bucket.pop_front() {
                selected.push(next_task.id.clone());
                if !bucket.is_empty() {
                    ring.push_back(bucket);
                }
            }
        }
        if selected.len() >= slots {
            break;
        }
    }

    selected
}

/// Selects up to `available_slots` tasks waiting to be analyzed (`WaitingToCheck`).
pub fn select_pending_checks(tasks: &[TaskRecord], max_slots: usize) -> Vec<String> {
    let active_checks = tasks
        .iter()
        .filter(|t| t.state == TaskState::Checking)
        .count();
    let slots = max_slots.saturating_sub(active_checks);
    if slots == 0 {
        return Vec::new();
    }

    let mut waiting: Vec<&TaskRecord> = tasks
        .iter()
        .filter(|t| t.state == TaskState::WaitingToCheck)
        .collect();
    waiting.sort_by_key(|t| (t.queue_order, t.created_at));

    waiting
        .into_iter()
        .take(slots)
        .map(|t| t.id.clone())
        .collect()
}

pub fn parse_hhmm_minutes(hhmm: &str) -> Option<u32> {
    let (h_str, m_str) = hhmm.trim().split_once(':')?;
    let h: u32 = h_str.parse().ok()?;
    let m: u32 = m_str.parse().ok()?;
    if h < 24 && m < 60 {
        Some(h * 60 + m)
    } else {
        None
    }
}

/// Evaluates whether local time `(weekday_0_sun, minutes_since_midnight)` falls inside a
/// recurring daily/weekly schedule window (where `weekday_0_sun` is `0=Sun .. 6=Sat`).
///
/// Overnight windows (`start > end`, e.g. `23:00` -> `06:00`) split cleanly across midnight:
/// - `[start, 24:00)` belongs to `weekday_0_sun` (today must be allowed).
/// - `[00:00, end)` belongs to `(weekday_0_sun + 6) % 7` (yesterday's started window).
///
/// Invalid time strings (`HH:MM` failing bounds `00..=23` / `00..=59`) fail open (`true`) so a
/// malformed user edit never silently starves all queued tasks; valid UI inputs are validated on save.
pub fn is_within_schedule_window(
    enabled: bool,
    start_hhmm: &str,
    end_hhmm: &str,
    allowed_days: &[u8],
    weekday_0_sun: u8,
    minutes_since_midnight: u32,
) -> bool {
    if !enabled {
        return true;
    }
    let Some(start) = parse_hhmm_minutes(start_hhmm) else {
        return true;
    };
    let Some(end) = parse_hhmm_minutes(end_hhmm) else {
        return true;
    };

    let day_allowed = |day: u8| -> bool { allowed_days.is_empty() || allowed_days.contains(&day) };

    if start == end {
        return day_allowed(weekday_0_sun);
    }
    if start < end {
        return day_allowed(weekday_0_sun)
            && minutes_since_midnight >= start
            && minutes_since_midnight < end;
    }

    // Overnight window (`start > end`, e.g. 23:00..06:00)
    if minutes_since_midnight >= start {
        day_allowed(weekday_0_sun)
    } else if minutes_since_midnight < end {
        let prev_day = (weekday_0_sun + 6) % 7;
        day_allowed(prev_day)
    } else {
        false
    }
}
