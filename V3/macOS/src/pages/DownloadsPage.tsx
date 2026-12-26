import * as Dialog from "@radix-ui/react-dialog";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowDownToLine,
  ArrowUpToLine,
  CheckSquare,
  ChevronDown,
  ChevronRight,
  Clock,
  CopyMinus,
  Download,
  FileAudio,
  FileVideo,
  FolderOpen,
  GripVertical,
  Info,
  ListFilter,
  Pause,
  Play,
  Plus,
  RotateCcw,
  Search,
  Sparkles,
  Square,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api/commands";
import { DetailsDialog } from "../components/DetailsDialog";
import { EmptyState } from "../components/EmptyState";
import { ProgressBar } from "../components/ProgressBar";
import type { PlaylistGroupRecord, TaskRecord } from "../types/domain";
import {
  formatBytes,
  formatEta,
  formatSpeed,
  friendlyQualityLabel,
  simpleStateLabel,
} from "../utils/format";

type FilterTab = "all" | "active" | "waiting" | "scheduled" | "completed" | "problems";

interface DownloadsPageProps {
  tasks: TaskRecord[];
  playlistGroups: Record<string, PlaylistGroupRecord>;
  slowTaskWarnings: Record<string, { elapsed_secs: number; message: string }>;
  onNavigateHome: () => void;
  onOpenKeepFirst: () => Promise<void>;
  onOpenRemoveDuplicates: () => Promise<void>;
  onRefresh: () => Promise<void>;
}

type VirtualRow =
  | { kind: "playlist_header"; groupId: string; title: string; items: TaskRecord[] }
  | { kind: "task"; task: TaskRecord; grouped: boolean };

function toLocalDateTimeInput(tsMs: number): string {
  const d = new Date(tsMs);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function DownloadsPage({
  tasks,
  playlistGroups,
  slowTaskWarnings,
  onNavigateHome,
  onOpenKeepFirst,
  onOpenRemoveDuplicates,
  onRefresh,
}: DownloadsPageProps) {
  const [filter, setFilter] = useState<FilterTab>("all");
  const [search, setSearch] = useState("");
  const [groupByPlaylist, setGroupByPlaylist] = useState(true);
  const [collapsedGroups, setCollapsedGroups] = useState<Record<string, boolean>>({});
  const [selectedIds, setSelectedIds] = useState<Record<string, boolean>>({});
  const [detailsTask, setDetailsTask] = useState<TaskRecord | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [dragTaskId, setDragTaskId] = useState<string | null>(null);

  const [scheduleDialogIds, setScheduleDialogIds] = useState<string[] | null>(null);
  const [scheduleValue, setScheduleValue] = useState<string>(() =>
    toLocalDateTimeInput(Date.now() + 10 * 60_000),
  );

  const nowMs = Date.now();

  const queueTasks = useMemo(
    () =>
      tasks.filter(
        (t) =>
          [
            "queued",
            "downloading",
            "processing",
            "retrying",
            "paused",
            "completed",
            "failed",
            "cancelled",
          ].includes(t.state) && !(t.state === "completed" && t.hidden_from_queue),
      ),
    [tasks],
  );

  const activeTasks = useMemo(
    () =>
      queueTasks.filter(
        (t) =>
          t.state === "downloading" ||
          t.state === "processing" ||
          t.state === "retrying",
      ),
    [queueTasks],
  );
  const waitingTasks = useMemo(
    () =>
      queueTasks.filter(
        (t) =>
          (t.state === "queued" && !(t.scheduled_start_at && t.scheduled_start_at > nowMs)) ||
          t.state === "paused",
      ),
    [queueTasks, nowMs],
  );
  const scheduledTasks = useMemo(
    () =>
      queueTasks.filter(
        (t) =>
          t.state === "queued" &&
          t.scheduled_start_at !== null &&
          t.scheduled_start_at > nowMs,
      ),
    [queueTasks, nowMs],
  );
  const completedTasks = useMemo(
    () => queueTasks.filter((t) => t.state === "completed"),
    [queueTasks],
  );
  const problemTasks = useMemo(
    () => queueTasks.filter((t) => t.state === "failed" || t.state === "cancelled"),
    [queueTasks],
  );

  const filteredTasks = useMemo(() => {
    const q = search.trim().toLowerCase();
    let list: TaskRecord[];
    switch (filter) {
      case "active":
        list = activeTasks;
        break;
      case "waiting":
        list = waitingTasks;
        break;
      case "scheduled":
        list = scheduledTasks;
        break;
      case "completed":
        list = completedTasks;
        break;
      case "problems":
        list = problemTasks;
        break;
      case "all":
      default:
        list = queueTasks;
    }
    if (!q) return list;
    return list.filter(
      (t) =>
        t.title.toLowerCase().includes(q) ||
        t.url.toLowerCase().includes(q) ||
        (t.playlist_group_id &&
          (playlistGroups[t.playlist_group_id]?.title.toLowerCase().includes(q) ?? false)),
    );
  }, [
    filter,
    search,
    activeTasks,
    waitingTasks,
    scheduledTasks,
    completedTasks,
    problemTasks,
    queueTasks,
    playlistGroups,
  ]);

  const rows: VirtualRow[] = useMemo(() => {
    const out: VirtualRow[] = [];
    if (!groupByPlaylist) {
      for (const t of filteredTasks) {
        out.push({ kind: "task", task: t, grouped: false });
      }
      return out;
    }

    const groupedSeen = new Set<string>();
    const groupMap = new Map<string, TaskRecord[]>();

    for (const t of filteredTasks) {
      if (t.playlist_group_id) {
        const list = groupMap.get(t.playlist_group_id) ?? [];
        list.push(t);
        groupMap.set(t.playlist_group_id, list);
      }
    }

    for (const t of filteredTasks) {
      if (t.playlist_group_id) {
        if (groupedSeen.has(t.playlist_group_id)) continue;
        groupedSeen.add(t.playlist_group_id);
        const items = groupMap.get(t.playlist_group_id) ?? [t];
        const groupTitle = playlistGroups[t.playlist_group_id]?.title ?? "Playlist";
        out.push({
          kind: "playlist_header",
          groupId: t.playlist_group_id,
          title: `${groupTitle} · ${items.length} ${items.length === 1 ? "video" : "videos"}`,
          items,
        });
        if (!collapsedGroups[t.playlist_group_id]) {
          for (const child of items) {
            out.push({ kind: "task", task: child, grouped: true });
          }
        }
      } else {
        out.push({ kind: "task", task: t, grouped: false });
      }
    }
    return out;
  }, [filteredTasks, collapsedGroups, groupByPlaylist, playlistGroups]);

  const parentRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    estimateSize: (index) => (rows[index]?.kind === "playlist_header" ? 54 : 96),
    overscan: 8,
  });

  const selectedVisibleIds = useMemo(
    () => filteredTasks.filter((t) => selectedIds[t.id]).map((t) => t.id),
    [filteredTasks, selectedIds],
  );
  const selectedRemovableIds = useMemo(
    () =>
      filteredTasks
        .filter((t) => selectedIds[t.id] && t.state !== "completed")
        .map((t) => t.id),
    [filteredTasks, selectedIds],
  );

  const totalSpeed = activeTasks.reduce((sum, t) => sum + t.speed_bps, 0);
  const pausedCount = queueTasks.filter((t) => t.state === "paused").length;
  const pausableCount = queueTasks.filter(
    (t) =>
      t.state === "queued" ||
      t.state === "retrying" ||
      (t.state === "downloading" && t.engine !== "hls"),
  ).length;

  const overallPct = useMemo(() => {
    const running = queueTasks.filter((t) =>
      ["queued", "downloading", "processing", "retrying", "paused"].includes(t.state),
    );
    if (running.length === 0) return 0;
    const sum = running.reduce((acc, t) => acc + t.progress, 0);
    return Math.round(sum / running.length);
  }, [queueTasks]);

  const runAction = async (fn: () => Promise<unknown>) => {
    setActionError(null);
    try {
      await fn();
      await onRefresh();
    } catch (err) {
      setActionError(String(err));
    }
  };

  // Contextual keyboard shortcuts inside Downloads (`Ctrl+A`, `Delete`, `Space`, `Escape`)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (document.querySelector('[role="dialog"]')) {
        return;
      }
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }

      if (e.key === "Escape") {
        setSelectedIds({});
        return;
      }

      if ((e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "a") {
        if (filteredTasks.length > 0) {
          e.preventDefault();
          const next: Record<string, boolean> = {};
          for (const t of filteredTasks) next[t.id] = true;
          setSelectedIds(next);
        }
        return;
      }

      if (e.key === "Delete" && selectedRemovableIds.length > 0) {
        e.preventDefault();
        const expectedStates: Record<string, string> = {};
        for (const t of filteredTasks) {
          if (selectedRemovableIds.includes(t.id)) {
            expectedStates[t.id] = t.state;
          }
        }
        void api
          .removeTasksBatch(
            "keyboard_remove",
            `Removed ${selectedRemovableIds.length} queue items`,
            selectedRemovableIds,
            expectedStates,
          )
          .then(() => {
            setSelectedIds({});
            return onRefresh();
          })
          .catch((err) => setActionError(String(err)));
        return;
      }

      if (e.key === " " && selectedVisibleIds.length > 0) {
        e.preventDefault();
        const selectedTasks = filteredTasks.filter((t) => selectedIds[t.id]);
        const anyPaused = selectedTasks.some((t) => t.state === "paused");
        const fn = anyPaused
          ? api.bulkResumeTasks(selectedVisibleIds)
          : api.bulkPauseTasks(selectedVisibleIds);
        void fn
          .then(() => onRefresh())
          .catch((err) => setActionError(String(err)));
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [filteredTasks, selectedIds, selectedVisibleIds, selectedRemovableIds, onRefresh]);

  const handleDropReorder = async (targetTaskId: string) => {
    if (!dragTaskId || dragTaskId === targetTaskId) {
      setDragTaskId(null);
      return;
    }
    const ids = queueTasks.map((t) => t.id);
    const fromIdx = ids.indexOf(dragTaskId);
    const toIdx = ids.indexOf(targetTaskId);
    if (fromIdx === -1 || toIdx === -1) {
      setDragTaskId(null);
      return;
    }
    const reordered = [...ids];
    const [moved] = reordered.splice(fromIdx, 1);
    reordered.splice(toIdx, 0, moved);
    setDragTaskId(null);
    await runAction(() => api.reorderQueueTasks(reordered));
  };

  const handleApplySchedule = async () => {
    if (!scheduleDialogIds || scheduleDialogIds.length === 0) return;
    const parsed = Date.parse(scheduleValue);
    if (Number.isNaN(parsed)) {
      setActionError("Please enter a valid date and time.");
      return;
    }
    await runAction(() => api.setTasksSchedule(scheduleDialogIds, parsed));
    setScheduleDialogIds(null);
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", height: "100%", overflow: "hidden" }}>
      <div
        style={{
          padding: "20px 32px 12px",
          borderBottom: "1px solid var(--border-line)",
          background: "var(--bg-ground)",
        }}
      >
        <div
          style={{
            maxWidth: 1000,
            margin: "0 auto",
            display: "flex",
            flexDirection: "column",
            gap: 12,
          }}
        >
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 12,
              flexWrap: "wrap",
            }}
          >
            <h1 className="h-title">Downloads</h1>
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => void onOpenKeepFirst()}
                title="Keep only the lowest original video index from each playlist"
              >
                <Sparkles size={14} />
                Keep First Video Only
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => void onOpenRemoveDuplicates()}
                title="Detect and preview duplicate links while preserving completed files"
              >
                <CopyMinus size={14} />
                Remove Duplicates
              </button>
              {pausableCount > 0 && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => void runAction(() => api.pauseAllTasks())}
                >
                  <Pause size={14} />
                  Pause all
                </button>
              )}
              {pausedCount > 0 && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => void runAction(() => api.resumeAllTasks())}
                >
                  <Play size={14} />
                  Resume all
                </button>
              )}
              {completedTasks.length > 0 && (
                <button
                  type="button"
                  className="btn btn-sm"
                  title="Clear finished items from this queue list without deleting files on disk"
                  onClick={() =>
                    void runAction(() => api.hideCompletedFromQueue(undefined))
                  }
                >
                  Clear completed
                </button>
              )}
              {problemTasks.length > 0 && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() =>
                    void runAction(() =>
                      api.removeTasksBatch(
                        "clear_failed",
                        "Cleared failed and cancelled queue entries",
                        problemTasks.map((t) => t.id),
                      ),
                    )
                  }
                >
                  Clear problems
                </button>
              )}
              <button type="button" className="btn btn-sm btn-primary" onClick={onNavigateHome}>
                <Plus size={14} />
                Add links
              </button>
            </div>
          </div>

          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 10,
              flexWrap: "wrap",
            }}
          >
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }} role="tablist" aria-label="Filter downloads">
              {(
                [
                  ["all", `All (${queueTasks.length})`],
                  ["active", `Active (${activeTasks.length})`],
                  ["waiting", `Waiting (${waitingTasks.length})`],
                  ["scheduled", `Scheduled (${scheduledTasks.length})`],
                  ["completed", `Done (${completedTasks.length})`],
                  ["problems", `Problems (${problemTasks.length})`],
                ] as Array<[FilterTab, string]>
              ).map(([key, label]) => (
                <button
                  key={key}
                  type="button"
                  role="tab"
                  aria-selected={filter === key}
                  className={`btn btn-sm ${filter === key ? "btn-primary" : ""}`}
                  onClick={() => setFilter(key)}
                >
                  {label}
                </button>
              ))}
            </div>

            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <div style={{ position: "relative" }}>
                <Search
                  size={14}
                  style={{
                    position: "absolute",
                    left: 10,
                    top: "50%",
                    transform: "translateY(-50%)",
                    color: "var(--text-quiet)",
                    pointerEvents: "none",
                  }}
                />
                <input
                  type="search"
                  className="input-text"
                  style={{ height: 32, paddingLeft: 30, width: 210, fontSize: 13 }}
                  placeholder="Filter queue..."
                  aria-label="Filter queue"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                />
              </div>

              <button
                type="button"
                className={`btn btn-sm ${groupByPlaylist ? "btn-primary" : ""}`}
                onClick={() => setGroupByPlaylist((g) => !g)}
                title="Toggle grouping items by playlist"
              >
                <ListFilter size={14} />
                {groupByPlaylist ? "Grouped" : "Flat list"}
              </button>
            </div>
          </div>

          {filteredTasks.length > 0 && (
            <div
              className="card"
              style={{
                padding: "8px 12px",
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 8,
                flexWrap: "wrap",
                background: "var(--bg-sunken)",
              }}
            >
              <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    if (selectedVisibleIds.length === filteredTasks.length) {
                      setSelectedIds({});
                    } else {
                      const next: Record<string, boolean> = {};
                      for (const t of filteredTasks) next[t.id] = true;
                      setSelectedIds(next);
                    }
                  }}
                >
                  {selectedVisibleIds.length === filteredTasks.length ? (
                    <CheckSquare size={14} />
                  ) : (
                    <Square size={14} />
                  )}
                  {selectedVisibleIds.length === filteredTasks.length
                    ? "Deselect all"
                    : `Select all (${filteredTasks.length})`}
                </button>
                {selectedVisibleIds.length > 0 && (
                  <span className="pill pill-accent tabular-nums">
                    {selectedVisibleIds.length} selected
                  </span>
                )}
              </div>

              {selectedVisibleIds.length > 0 && (
                <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      void runAction(() => api.moveTasksToEdge(selectedVisibleIds, true))
                    }
                  >
                    <ArrowUpToLine size={13} />
                    Top
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      void runAction(() => api.moveTasksToEdge(selectedVisibleIds, false))
                    }
                  >
                    <ArrowDownToLine size={13} />
                    Bottom
                  </button>
                  <select
                    className="select-control"
                    aria-label="Bulk queue priority"
                    defaultValue=""
                    onChange={(e) => {
                      const val = e.target.value;
                      if (!val) return;
                      void runAction(() =>
                        api.setTasksPriority(selectedVisibleIds, Number(val)),
                      );
                      e.target.value = "";
                    }}
                  >
                    <option value="">Priority...</option>
                    <option value="1">High priority</option>
                    <option value="0">Normal priority</option>
                    <option value="-1">Low priority</option>
                  </select>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => {
                      setScheduleValue(toLocalDateTimeInput(Date.now() + 10 * 60_000));
                      setScheduleDialogIds(selectedVisibleIds);
                    }}
                  >
                    <Clock size={13} />
                    Schedule
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      void runAction(() => api.bulkPauseTasks(selectedVisibleIds))
                    }
                  >
                    Pause
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      void runAction(() => api.bulkResumeTasks(selectedVisibleIds))
                    }
                  >
                    Resume
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      void runAction(() => api.bulkRetryTasks(selectedVisibleIds))
                    }
                  >
                    Retry
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      void runAction(() => api.bulkCancelTasks(selectedVisibleIds))
                    }
                  >
                    Cancel
                  </button>
                  {selectedRemovableIds.length > 0 && (
                    <button
                      type="button"
                      className="btn btn-sm btn-danger"
                      onClick={() =>
                        void runAction(() =>
                          api.removeTasksBatch(
                            "bulk_remove",
                            `Removed ${selectedRemovableIds.length} selected queue items`,
                            selectedRemovableIds,
                          ),
                        ).then(() => setSelectedIds({}))
                      }
                    >
                      <Trash2 size={13} />
                      Remove ({selectedRemovableIds.length})
                    </button>
                  )}
                </div>
              )}
            </div>
          )}

          {actionError && (
            <div style={{ color: "var(--error)", fontSize: 13 }} role="alert">
              {actionError}
            </div>
          )}
        </div>
      </div>

      <div ref={parentRef} style={{ flex: 1, overflowY: "auto", padding: "16px 32px" }}>
        <div style={{ maxWidth: 1000, margin: "0 auto" }}>
          {rows.length === 0 ? (
            <EmptyState
              icon={<Download size={22} />}
              title={
                filter === "all"
                  ? "Nothing downloading right now"
                  : "No downloads in this view"
              }
              description={
                filter === "all"
                  ? "Paste a video or playlist link on Home to start downloading."
                  : "Switch filters, clear the search box, or add another link from Home."
              }
              action={
                <button type="button" className="btn btn-primary" onClick={onNavigateHome}>
                  Paste a link
                </button>
              }
            />
          ) : (
            <div
              style={{
                height: `${virtualizer.getTotalSize()}px`,
                width: "100%",
                position: "relative",
              }}
            >
              {virtualizer.getVirtualItems().map((vRow) => {
                const row = rows[vRow.index];
                if (!row) return null;

                if (row.kind === "playlist_header") {
                  const collapsed = !!collapsedGroups[row.groupId];
                  const activeInGroup = row.items.filter((i) =>
                    ["downloading", "processing", "queued", "retrying"].includes(i.state),
                  ).length;
                  const pausedInGroup = row.items.filter((i) => i.state === "paused").length;
                  const removableIds = row.items
                    .filter((i) => i.state !== "completed")
                    .map((i) => i.id);

                  return (
                    <div
                      key={row.groupId}
                      data-index={vRow.index}
                      ref={virtualizer.measureElement}
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        transform: `translateY(${vRow.start}px)`,
                        paddingBottom: 8,
                      }}
                    >
                      <div
                        className="card"
                        style={{
                          padding: "10px 14px",
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          gap: 12,
                          background: "var(--bg-sunken)",
                        }}
                      >
                        <button
                          type="button"
                          className="btn btn-ghost btn-sm"
                          onClick={() =>
                            setCollapsedGroups((p) => ({
                              ...p,
                              [row.groupId]: !p[row.groupId],
                            }))
                          }
                        >
                          {collapsed ? <ChevronRight size={16} /> : <ChevronDown size={16} />}
                          <span style={{ fontWeight: 600 }}>{row.title}</span>
                        </button>

                        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                          {activeInGroup > 0 && (
                            <button
                              type="button"
                              className="btn btn-sm"
                              onClick={() =>
                                void runAction(() =>
                                  api.bulkPauseTasks(row.items.map((t) => t.id)),
                                )
                              }
                            >
                              Pause
                            </button>
                          )}
                          {pausedInGroup > 0 && (
                            <button
                              type="button"
                              className="btn btn-sm"
                              onClick={() =>
                                void runAction(() =>
                                  api.bulkResumeTasks(row.items.map((t) => t.id)),
                                )
                              }
                            >
                              Resume
                            </button>
                          )}
                          {removableIds.length > 0 && (
                            <button
                              type="button"
                              className="btn btn-sm btn-ghost"
                              onClick={() =>
                                void runAction(() =>
                                  api.removeTasksBatch(
                                    "playlist_remove",
                                    `Removed ${removableIds.length} playlist items`,
                                    removableIds,
                                  ),
                                )
                              }
                            >
                              Remove
                            </button>
                          )}
                        </div>
                      </div>
                    </div>
                  );
                }

                const t = row.task;
                const isSelected = !!selectedIds[t.id];
                const slow = slowTaskWarnings[t.id];
                const isHlsActive = t.engine === "hls" && t.state === "downloading";
                const isScheduledFuture =
                  t.state === "queued" &&
                  t.scheduled_start_at !== null &&
                  t.scheduled_start_at > nowMs;
                const canPause =
                  t.state === "queued" ||
                  t.state === "downloading" ||
                  t.state === "retrying";
                const canCancel = [
                  "queued",
                  "downloading",
                  "processing",
                  "retrying",
                  "paused",
                ].includes(t.state);

                const barVariant =
                  t.state === "completed"
                    ? "done"
                    : t.state === "paused"
                      ? "paused"
                      : t.state === "failed" || t.state === "cancelled"
                        ? "error"
                        : "active";

                const statusText = slow
                  ? slow.message
                  : isScheduledFuture && t.scheduled_start_at
                    ? `Scheduled for ${new Date(t.scheduled_start_at).toLocaleString()}`
                    : t.state === "failed" && t.error_message
                      ? t.error_message
                      : simpleStateLabel(t.state);

                return (
                  <div
                    key={t.id}
                    data-index={vRow.index}
                    ref={virtualizer.measureElement}
                    draggable
                    onDragStart={() => setDragTaskId(t.id)}
                    onDragOver={(e) => e.preventDefault()}
                    onDrop={() => void handleDropReorder(t.id)}
                    style={{
                      position: "absolute",
                      top: 0,
                      left: 0,
                      width: "100%",
                      transform: `translateY(${vRow.start}px)`,
                      paddingBottom: "var(--row-gap)",
                      paddingLeft: row.grouped ? 20 : 0,
                    }}
                  >
                    <div
                      className="media-row"
                      style={{
                        borderColor: isSelected ? "var(--accent)" : undefined,
                      }}
                    >
                      <span
                        title="Drag to reorder queue"
                        style={{ color: "var(--text-quiet)", cursor: "grab", display: "flex" }}
                      >
                        <GripVertical size={15} />
                      </span>

                      <input
                        type="checkbox"
                        checked={isSelected}
                        aria-label={`Select ${t.title}`}
                        onChange={(e) =>
                          setSelectedIds((prev) => ({
                            ...prev,
                            [t.id]: e.target.checked,
                          }))
                        }
                      />

                      <div className="media-thumb">
                        {t.thumbnail_url ? (
                          <img src={t.thumbnail_url} alt="" />
                        ) : t.output_kind === "audio" ? (
                          <FileAudio size={20} strokeWidth={1.8} />
                        ) : (
                          <FileVideo size={20} strokeWidth={1.8} />
                        )}
                      </div>

                      <div style={{ minWidth: 0, flex: 1, display: "flex", flexDirection: "column", gap: 6 }}>
                        <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                          {t.playlist_index !== null && (
                            <span className="pill tabular-nums">#{t.playlist_index}</span>
                          )}
                          {t.priority > 0 && (
                            <span className="pill pill-accent">High priority</span>
                          )}
                          {t.priority < 0 && <span className="pill">Low priority</span>}
                          {isScheduledFuture && (
                            <span className="pill pill-warning">
                              <Clock size={11} />
                              Scheduled
                            </span>
                          )}
                          <span
                            style={{
                              fontWeight: 500,
                              overflow: "hidden",
                              textOverflow: "ellipsis",
                              whiteSpace: "nowrap",
                            }}
                          >
                            {t.title}
                          </span>
                        </div>

                        <ProgressBar
                          value={t.state === "processing" ? 100 : t.progress}
                          variant={barVariant}
                          label={t.title}
                        />

                        <div
                          className="text-caption tabular-nums"
                          style={{
                            display: "flex",
                            justifyContent: "space-between",
                            gap: 12,
                            color:
                              t.state === "failed"
                                ? "var(--error)"
                                : slow
                                  ? "var(--warning)"
                                  : "var(--text-quiet)",
                          }}
                        >
                          <span
                            style={{
                              overflow: "hidden",
                              textOverflow: "ellipsis",
                              whiteSpace: "nowrap",
                            }}
                          >
                            {statusText}
                            {t.state === "downloading" &&
                              ` · ${Math.round(t.progress)}% (${formatBytes(t.downloaded_bytes)}${
                                t.total_bytes ? ` / ${formatBytes(t.total_bytes)}` : ""
                              })`}
                            {t.state === "paused" &&
                              t.downloaded_bytes > 0 &&
                              ` · ${formatBytes(t.downloaded_bytes)} saved`}
                          </span>
                          <span style={{ flexShrink: 0 }}>
                            {t.state === "downloading"
                              ? [formatSpeed(t.speed_bps), formatEta(t.eta_secs)]
                                  .filter(Boolean)
                                  .join(" · ")
                              : friendlyQualityLabel(t.quality, t.output_kind, t.format_ext)}
                          </span>
                        </div>
                      </div>

                      <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                        {canPause && (
                          <button
                            type="button"
                            className="btn btn-sm"
                            disabled={isHlsActive}
                            title={
                              isHlsActive
                                ? "HLS stream downloads cannot be paused while running"
                                : "Pause"
                            }
                            onClick={() => void runAction(() => api.pauseTask(t.id))}
                          >
                            <Pause size={14} />
                            Pause
                          </button>
                        )}
                        {t.state === "paused" && (
                          <button
                            type="button"
                            className="btn btn-sm btn-primary"
                            onClick={() => void runAction(() => api.resumeTask(t.id))}
                          >
                            <Play size={14} />
                            Resume
                          </button>
                        )}
                        {(t.state === "failed" || t.state === "cancelled") && (
                          <button
                            type="button"
                            className="btn btn-sm btn-primary"
                            onClick={() => void runAction(() => api.retryTask(t.id))}
                          >
                            <RotateCcw size={14} />
                            Retry
                          </button>
                        )}
                        {t.state !== "completed" && (
                          <button
                            type="button"
                            className="btn btn-sm btn-ghost"
                            aria-label="Remove from queue"
                            title="Remove from queue (recoverable 30 days)"
                            onClick={() =>
                              void runAction(() =>
                                api.removeTasksBatch(
                                  "single_remove",
                                  `Removed '${t.title}'`,
                                  [t.id],
                                ),
                              )
                            }
                          >
                            <Trash2 size={14} />
                          </button>
                        )}
                        {t.state === "completed" && (
                          <>
                            <button
                              type="button"
                              className="btn btn-sm"
                              onClick={() => void runAction(() => api.showTaskInFolder(t.id))}
                            >
                              <FolderOpen size={14} />
                              Show
                            </button>
                            <button
                              type="button"
                              className="btn btn-sm btn-ghost"
                              aria-label="Clear from queue view"
                              title="Hide from Downloads view (keeps file and History)"
                              onClick={() =>
                                void runAction(() => api.hideCompletedFromQueue([t.id]))
                              }
                            >
                              <X size={14} />
                            </button>
                          </>
                        )}
                        {canCancel && (
                          <button
                            type="button"
                            className="btn btn-sm btn-ghost"
                            aria-label="Cancel download"
                            title="Cancel and discard partial download"
                            onClick={() => void runAction(() => api.cancelTask(t.id))}
                          >
                            <X size={15} />
                          </button>
                        )}
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          aria-label="Details"
                          title="Details"
                          onClick={() => setDetailsTask(t)}
                        >
                          <Info size={15} />
                        </button>
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>

      {queueTasks.length > 0 && (
        <div
          style={{
            borderTop: "1px solid var(--border-line)",
            background: "var(--bg-surface)",
            padding: "10px 32px",
          }}
        >
          <div
            style={{
              maxWidth: 1000,
              margin: "0 auto",
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 16,
              flexWrap: "wrap",
            }}
          >
            <span className="text-caption tabular-nums" style={{ fontWeight: 500 }}>
              {activeTasks.length > 0 || waitingTasks.length > 0
                ? `Overall ${overallPct}% · `
                : ""}
              {activeTasks.length} active · {waitingTasks.length} waiting
              {scheduledTasks.length > 0 ? ` · ${scheduledTasks.length} scheduled` : ""}
              {` · ${completedTasks.length} done · ${problemTasks.length} problems`}
            </span>
            <span className="text-caption tabular-nums">
              {totalSpeed > 0 ? formatSpeed(totalSpeed) : ""}
            </span>
          </div>
        </div>
      )}

      <Dialog.Root
        open={scheduleDialogIds !== null}
        onOpenChange={(open) => !open && setScheduleDialogIds(null)}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content">
            <Dialog.Title className="h-title" style={{ fontSize: 18 }}>
              Schedule queue start
            </Dialog.Title>
            <div className="text-caption">
              Choose when these {scheduleDialogIds?.length ?? 0} tasks should begin downloading.
              Note: Queue scheduling starts tasks automatically at the chosen time while Grabber
              stays open or minimized to tray.
            </div>
            <input
              type="datetime-local"
              className="input-text"
              value={scheduleValue}
              onChange={(e) => setScheduleValue(e.target.value)}
            />
            <div style={{ display: "flex", justifyContent: "space-between", gap: 8 }}>
              <button
                type="button"
                className="btn"
                onClick={() => {
                  if (!scheduleDialogIds) return;
                  void runAction(() => api.setTasksSchedule(scheduleDialogIds, null)).then(
                    () => setScheduleDialogIds(null),
                  );
                }}
              >
                Clear schedule (start now)
              </button>
              <div style={{ display: "flex", gap: 8 }}>
                <button
                  type="button"
                  className="btn"
                  onClick={() => setScheduleDialogIds(null)}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => void handleApplySchedule()}
                >
                  Save schedule
                </button>
              </div>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <DetailsDialog
        task={detailsTask}
        onClose={() => setDetailsTask(null)}
        onRetry={(id) => void runAction(() => api.retryTask(id))}
        onRepairTools={() => void runAction(() => api.installOrRepairTools())}
      />
    </div>
  );
}
