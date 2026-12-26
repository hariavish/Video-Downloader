import * as Dialog from "@radix-ui/react-dialog";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ArchiveRestore,
  FileAudio,
  FileVideo,
  FolderOpen,
  History,
  Info,
  RotateCcw,
  Search,
  Trash2,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api } from "../api/commands";
import { DetailsDialog } from "../components/DetailsDialog";
import { EmptyState } from "../components/EmptyState";
import type { RecentlyRemovedItem, TaskRecord } from "../types/domain";
import {
  dateGroupLabel,
  formatBytes,
  friendlyQualityLabel,
  simpleStateLabel,
} from "../utils/format";

type HistoryFilter = "all" | "video" | "audio" | "missing" | "problems";
type HistorySection = "history" | "removed";

function formatExpiryRemaining(expiresAtMs: number): string {
  const diffMs = Math.max(0, expiresAtMs - Date.now());
  const days = Math.floor(diffMs / 86_400_000);
  if (days >= 1) return `${days} ${days === 1 ? "day" : "days"} left`;
  const hours = Math.max(1, Math.floor(diffMs / 3_600_000));
  return `${hours} ${hours === 1 ? "hour" : "hours"} left`;
}

interface HistoryPageProps {
  tasks: TaskRecord[];
  onNavigateHome: () => void;
  onNavigateDownloads: () => void;
  onRefresh: () => Promise<void>;
}

export function HistoryPage({
  tasks,
  onNavigateHome,
  onNavigateDownloads,
  onRefresh,
}: HistoryPageProps) {
  const [section, setSection] = useState<HistorySection>("history");
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<HistoryFilter>("all");
  const [confirmClearOpen, setConfirmClearOpen] = useState(false);
  const [confirmDiscardIds, setConfirmDiscardIds] = useState<string[] | null>(null);
  const [detailsTask, setDetailsTask] = useState<TaskRecord | null>(null);
  const [recentlyRemoved, setRecentlyRemoved] = useState<RecentlyRemovedItem[]>([]);
  const [selectedRemovedIds, setSelectedRemovedIds] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadRecentlyRemoved = useCallback(async () => {
    try {
      const items = await api.listRecentlyRemoved();
      setRecentlyRemoved(items);
    } catch {
      // ignore initial read failure
    }
  }, []);

  useEffect(() => {
    api
      .refreshHistoryFiles()
      .then(() => onRefresh())
      .catch(() => {});
    void loadRecentlyRemoved();
  }, [onRefresh, loadRecentlyRemoved]);

  const historyTasks = useMemo(
    () =>
      [...tasks]
        .filter((t) => ["completed", "failed", "cancelled"].includes(t.state))
        .sort(
          (a, b) =>
            (b.completed_at ?? b.updated_at) - (a.completed_at ?? a.updated_at),
        ),
    [tasks],
  );

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return historyTasks.filter((t) => {
      if (q && !t.title.toLowerCase().includes(q)) return false;
      switch (filter) {
        case "video":
          return t.state === "completed" && t.output_kind === "video";
        case "audio":
          return t.state === "completed" && t.output_kind === "audio";
        case "missing":
          return t.state === "completed" && t.file_missing;
        case "problems":
          return t.state === "failed" || t.state === "cancelled";
        case "all":
        default:
          return true;
      }
    });
  }, [historyTasks, search, filter]);

  const grouped = useMemo(() => {
    const groups: Record<"Today" | "Yesterday" | "Earlier", TaskRecord[]> = {
      Today: [],
      Yesterday: [],
      Earlier: [],
    };
    for (const item of filtered) {
      const label = dateGroupLabel(item.completed_at ?? item.updated_at);
      groups[label].push(item);
    }
    return (["Today", "Yesterday", "Earlier"] as const)
      .filter((k) => groups[k].length > 0)
      .map((label) => ({ label, items: groups[label] }));
  }, [filtered]);

  const handleLocateFile = async (task: TaskRecord) => {
    setError(null);
    try {
      const picked = await open({
        multiple: false,
        defaultPath: task.save_dir,
        title: `Locate "${task.title}"`,
      });
      if (typeof picked === "string" && picked.trim()) {
        await api.locateMissingFile(task.id, picked);
        await onRefresh();
      }
    } catch (err) {
      setError(String(err));
    }
  };

  const handleDownloadAgain = async (taskId: string) => {
    setError(null);
    try {
      await api.downloadAgain(taskId);
      await onRefresh();
      onNavigateDownloads();
    } catch (err) {
      setError(String(err));
    }
  };

  const checkedRemovedIds = useMemo(
    () =>
      recentlyRemoved
        .filter((r) => selectedRemovedIds[r.task.id])
        .map((r) => r.task.id),
    [recentlyRemoved, selectedRemovedIds],
  );

  const handleRestoreRemoved = async (ids: string[]) => {
    if (ids.length === 0) return;
    setBusy(true);
    setError(null);
    try {
      await api.restoreRemovedTasks(ids);
      setSelectedRemovedIds({});
      await Promise.all([onRefresh(), loadRecentlyRemoved()]);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDiscardRemoved = async (ids: string[]) => {
    if (ids.length === 0) return;
    setBusy(true);
    setError(null);
    try {
      await api.discardRemovedTasksPermanently(ids);
      setSelectedRemovedIds({});
      setConfirmDiscardIds(null);
      await Promise.all([onRefresh(), loadRecentlyRemoved()]);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="page-scroll">
      <div className="page-container">
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 12,
            flexWrap: "wrap",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 14, flexWrap: "wrap" }}>
            <h1 className="h-title">History</h1>
            <div className="segmented" role="tablist" aria-label="History sections">
              <button
                type="button"
                role="tab"
                aria-selected={section === "history"}
                className={`segmented-btn ${section === "history" ? "active" : ""}`}
                onClick={() => setSection("history")}
              >
                Downloads ({historyTasks.length})
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={section === "removed"}
                className={`segmented-btn ${section === "removed" ? "active" : ""}`}
                onClick={() => {
                  setSection("removed");
                  void loadRecentlyRemoved();
                }}
              >
                Recently removed ({recentlyRemoved.length})
              </button>
            </div>
          </div>

          {section === "history" && historyTasks.length > 0 && (
            <button
              type="button"
              className="btn"
              onClick={() => setConfirmClearOpen(true)}
            >
              <Trash2 size={16} />
              Clear list
            </button>
          )}
        </div>

        {section === "removed" ? (
          <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            {error && (
              <div style={{ color: "var(--error)", fontSize: 13 }} role="alert">
                {error}
              </div>
            )}

            {recentlyRemoved.length > 0 && (
              <div
                className="card"
                style={{
                  padding: "10px 14px",
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 10,
                  flexWrap: "wrap",
                }}
              >
                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => {
                      const next: Record<string, boolean> = {};
                      for (const r of recentlyRemoved) next[r.task.id] = true;
                      setSelectedRemovedIds(next);
                    }}
                  >
                    Select all ({recentlyRemoved.length})
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => setSelectedRemovedIds({})}
                  >
                    Deselect all
                  </button>
                </div>

                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="btn btn-sm btn-primary"
                    disabled={busy || checkedRemovedIds.length === 0}
                    onClick={() => void handleRestoreRemoved(checkedRemovedIds)}
                  >
                    <ArchiveRestore size={14} />
                    Restore selected ({checkedRemovedIds.length})
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busy || recentlyRemoved.length === 0}
                    onClick={() =>
                      void handleRestoreRemoved(recentlyRemoved.map((r) => r.task.id))
                    }
                  >
                    Restore all
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm btn-danger"
                    disabled={busy || checkedRemovedIds.length === 0}
                    onClick={() => setConfirmDiscardIds(checkedRemovedIds)}
                  >
                    <Trash2 size={14} />
                    Discard selected
                  </button>
                </div>
              </div>
            )}

            {recentlyRemoved.length === 0 ? (
              <EmptyState
                icon={<ArchiveRestore size={22} />}
                title="No recently removed items"
                description="Items removed from the queue stay recoverable here (with their partial data) for 30 days."
              />
            ) : (
              <div style={{ display: "flex", flexDirection: "column", gap: "var(--row-gap)" }}>
                {recentlyRemoved.map((entry) => {
                  const t = entry.task;
                  const checked = !!selectedRemovedIds[t.id];
                  const removedDate = new Date(entry.removed_at).toLocaleDateString();
                  const expiryDate = new Date(entry.expires_at).toLocaleDateString();
                  return (
                    <div key={t.id} className="media-row">
                      <input
                        type="checkbox"
                        checked={checked}
                        aria-label={`Select ${t.title}`}
                        onChange={(e) =>
                          setSelectedRemovedIds((prev) => ({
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
                      <div style={{ minWidth: 0, flex: 1 }}>
                        <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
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
                          {entry.playlist_title && (
                            <span className="pill">{entry.playlist_title}</span>
                          )}
                          <span className="pill">
                            Was: {simpleStateLabel(t.prior_state ?? "queued")}
                          </span>
                          <span className="pill pill-warning tabular-nums">
                            {formatExpiryRemaining(entry.expires_at)}
                          </span>
                        </div>
                        <div className="text-caption" style={{ marginTop: 3 }}>
                          Removed {removedDate} · Reason: {entry.batch_description} · Expires {expiryDate}
                        </div>
                      </div>
                      <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                        <button
                          type="button"
                          className="btn btn-sm btn-primary"
                          disabled={busy}
                          onClick={() => void handleRestoreRemoved([t.id])}
                        >
                          <ArchiveRestore size={14} />
                          Restore
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          aria-label="Discard permanently"
                          disabled={busy}
                          onClick={() => setConfirmDiscardIds([t.id])}
                        >
                          <Trash2 size={14} />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        ) : (
          <>
            <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <div style={{ position: "relative" }}>
            <Search
              size={16}
              style={{
                position: "absolute",
                left: 12,
                top: "50%",
                transform: "translateY(-50%)",
                color: "var(--text-quiet)",
                pointerEvents: "none",
              }}
            />
            <input
              type="search"
              className="input-text"
              style={{ width: "100%", paddingLeft: 36 }}
              placeholder="Search downloads by name..."
              aria-label="Search history"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
          </div>

          <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
            {(
              [
                ["all", "All"],
                ["video", "Video"],
                ["audio", "Audio"],
                ["missing", "File missing"],
                ["problems", "Problems"],
              ] as Array<[HistoryFilter, string]>
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                className={`btn btn-sm ${filter === key ? "btn-primary" : ""}`}
                onClick={() => setFilter(key)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        {error && (
          <div style={{ color: "var(--error)", fontSize: 13 }} role="alert">
            {error}
          </div>
        )}

        {grouped.length === 0 ? (
          <EmptyState
            icon={<History size={22} />}
            title={
              historyTasks.length === 0
                ? "No download history yet"
                : "No matching downloads"
            }
            description={
              historyTasks.length === 0
                ? "Completed and failed downloads appear here so you can open or save them again."
                : "Try clearing the search box or choosing a different filter."
            }
            action={
              historyTasks.length === 0 ? (
                <button type="button" className="btn btn-primary" onClick={onNavigateHome}>
                  Paste a link
                </button>
              ) : (
                <button
                  type="button"
                  className="btn"
                  onClick={() => {
                    setSearch("");
                    setFilter("all");
                  }}
                >
                  Show all
                </button>
              )
            }
          />
        ) : (
          <div style={{ display: "flex", flexDirection: "column", gap: 20 }}>
            {grouped.map((group) => (
              <section key={group.label}>
                <h2
                  className="text-caption"
                  style={{ margin: "0 0 10px", fontWeight: 600, textTransform: "uppercase" }}
                >
                  {group.label}
                </h2>
                <div style={{ display: "flex", flexDirection: "column", gap: "var(--row-gap)" }}>
                  {group.items.map((item) => {
                    const isCompleted = item.state === "completed";
                    return (
                      <div key={item.id} className="media-row">
                        <div className="media-thumb">
                          {item.thumbnail_url ? (
                            <img src={item.thumbnail_url} alt="" />
                          ) : item.output_kind === "audio" ? (
                            <FileAudio size={20} strokeWidth={1.8} />
                          ) : (
                            <FileVideo size={20} strokeWidth={1.8} />
                          )}
                        </div>

                        <div style={{ minWidth: 0, flex: 1 }}>
                          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                            <span
                              style={{
                                fontWeight: 500,
                                overflow: "hidden",
                                textOverflow: "ellipsis",
                                whiteSpace: "nowrap",
                              }}
                            >
                              {item.title}
                            </span>
                            {isCompleted && item.file_missing && (
                              <span className="pill pill-warning">File missing</span>
                            )}
                            {!isCompleted && (
                              <span className="pill pill-error">
                                {simpleStateLabel(item.state)}
                              </span>
                            )}
                          </div>
                          <div className="text-caption tabular-nums" style={{ marginTop: 3 }}>
                            {friendlyQualityLabel(item.quality, item.output_kind, item.format_ext)}
                            {isCompleted && item.total_bytes
                              ? ` · ${formatBytes(item.total_bytes)}`
                              : ""}
                            {!isCompleted && item.error_message
                              ? ` · ${item.error_message}`
                              : ""}
                            {isCompleted && item.file_missing
                              ? " · File moved or deleted from folder"
                              : ""}
                          </div>
                        </div>

                        <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                          {isCompleted && !item.file_missing && (
                            <>
                              <button
                                type="button"
                                className="btn btn-sm"
                                onClick={() =>
                                  api.openTaskFile(item.id).catch((e) => setError(String(e)))
                                }
                              >
                                Open
                              </button>
                              <button
                                type="button"
                                className="btn btn-sm"
                                onClick={() =>
                                  api
                                    .showTaskInFolder(item.id)
                                    .catch((e) => setError(String(e)))
                                }
                              >
                                <FolderOpen size={14} />
                                Show
                              </button>
                            </>
                          )}
                          {isCompleted && item.file_missing && (
                            <button
                              type="button"
                              className="btn btn-sm"
                              onClick={() => void handleLocateFile(item)}
                            >
                              Locate file
                            </button>
                          )}
                          <button
                            type="button"
                            className="btn btn-sm"
                            onClick={() => void handleDownloadAgain(item.id)}
                          >
                            <RotateCcw size={14} />
                            Download again
                          </button>
                          <button
                            type="button"
                            className="btn btn-sm btn-ghost"
                            aria-label="Details"
                            onClick={() => setDetailsTask(item)}
                          >
                            <Info size={15} />
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </section>
            ))}
          </div>
        )}
          </>
        )}
      </div>

      <Dialog.Root
        open={confirmDiscardIds !== null}
        onOpenChange={(open) => !open && setConfirmDiscardIds(null)}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content">
            <Dialog.Title className="h-title" style={{ fontSize: 18 }}>
              Discard incomplete recovery data?
            </Dialog.Title>
            <div style={{ display: "flex", alignItems: "flex-start", gap: 10 }}>
              <AlertTriangle size={18} style={{ color: "var(--warning)", flexShrink: 0, marginTop: 2 }} />
              <div className="text-quiet">
                This permanently removes {confirmDiscardIds?.length ?? 0} removed queue
                {" "}
                {(confirmDiscardIds?.length ?? 0) === 1 ? "entry" : "entries"} and deletes only
                their incomplete temporary files. Completed downloaded files are never deleted.
              </div>
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="btn"
                onClick={() => setConfirmDiscardIds(null)}
              >
                Keep recoverable
              </button>
              <button
                type="button"
                className="btn btn-danger"
                disabled={busy}
                onClick={() => void handleDiscardRemoved(confirmDiscardIds ?? [])}
              >
                Discard permanently
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root open={confirmClearOpen} onOpenChange={setConfirmClearOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content">
            <Dialog.Title className="h-title" style={{ fontSize: 18 }}>
              Clear history list?
            </Dialog.Title>
            <div style={{ display: "flex", alignItems: "flex-start", gap: 10 }}>
              <AlertTriangle size={18} style={{ color: "var(--warning)", flexShrink: 0, marginTop: 2 }} />
              <div className="text-quiet">
                "Clear list" removes entries from Grabber only. Your downloaded files stay safely
                on your computer.
              </div>
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="btn"
                onClick={() => setConfirmClearOpen(false)}
              >
                Keep list
              </button>
              <button
                type="button"
                className="btn btn-danger"
                onClick={async () => {
                  await api.clearHistory();
                  setConfirmClearOpen(false);
                  await onRefresh();
                }}
              >
                Clear list
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <DetailsDialog
        task={detailsTask}
        onClose={() => setDetailsTask(null)}
        onRetry={(id) => void handleDownloadAgain(id)}
      />
    </div>
  );
}
