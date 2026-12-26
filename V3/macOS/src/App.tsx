import * as Dialog from "@radix-ui/react-dialog";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "./api/commands";
import {
  subscribeAutoExitCancelled,
  subscribeAutoExitCountdown,
  subscribeConfirmExit,
  subscribeCoreEvents,
  subscribeToolsEvents,
} from "./api/events";
import { CleanupPreviewDialog } from "./components/CleanupPreviewDialog";
import { NavRail, type NavTab } from "./components/NavRail";
import { ShortcutsDialog } from "./components/ShortcutsDialog";
import { UndoBar } from "./components/UndoBar";
import { DownloadsPage } from "./pages/DownloadsPage";
import { HistoryPage } from "./pages/HistoryPage";
import { HomePage } from "./pages/HomePage";
import { SettingsPage } from "./pages/SettingsPage";
import type {
  CleanupPreview,
  DbRecoveryStatus,
  DuplicateMatchMode,
  PlaylistGroupRecord,
  RemovedBatchSummary,
  SimpleSettings,
  TaskRecord,
  ToolsEventPayload,
} from "./types/domain";
import { isMacOs } from "./utils/platform";

const DEFAULT_SETTINGS: SimpleSettings = {
  default_save_dir: "",
  default_output_kind: "video",
  default_quality: "best",
  ask_quality_each_time: true,
  offer_clipboard_links: false,
  notify_on_complete: true,
  close_behavior: "tray",
  theme: "system",
  accent_color: "blue",
  list_density: "comfortable",
  reduce_motion: "system",
  ui_mode: "simple",
};

function collectCandidateDropText(dt: DataTransfer): string {
  const parts: string[] = [];
  const uriList = dt.getData("text/uri-list");
  if (uriList) parts.push(uriList);
  const plain = dt.getData("text/plain");
  if (plain) parts.push(plain);
  const mozUrl = dt.getData("text/x-moz-url");
  if (mozUrl) parts.push(mozUrl);
  const html = dt.getData("text/html");
  if (html) {
    try {
      const doc = new DOMParser().parseFromString(html, "text/html");
      for (const anchor of Array.from(doc.querySelectorAll("a[href]"))) {
        const href = anchor.getAttribute("href");
        if (href && /^https?:\/\//i.test(href.trim())) {
          parts.push(href.trim());
        }
      }
    } catch {
      const matches = html.matchAll(/href\s*=\s*["'](https?:\/\/[^"']+)["']/gi);
      for (const m of matches) {
        if (m[1]) parts.push(m[1]);
      }
    }
  }
  return parts.join("\n");
}

export function App() {
  const [activeTab, setActiveTab] = useState<NavTab>("home");
  const [tasks, setTasks] = useState<TaskRecord[]>([]);
  const [playlistGroups, setPlaylistGroups] = useState<Record<string, PlaylistGroupRecord>>({});
  const [lastExpansion, setLastExpansion] = useState<{
    sourceTaskId: string;
    entryIds: string[];
  } | null>(null);
  const [settings, setSettings] = useState<SimpleSettings>(DEFAULT_SETTINGS);
  const [toolsState, setToolsState] = useState<ToolsEventPayload | null>(null);
  const [dbRecoveryStatus, setDbRecoveryStatus] = useState<DbRecoveryStatus | null>(null);
  const [slowWarnings, setSlowWarnings] = useState<
    Record<string, { elapsed_secs: number; message: string }>
  >({});
  const [startupError, setStartupError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);

  const [dragActive, setDragActive] = useState(false);
  const [pendingDropUrls, setPendingDropUrls] = useState<string[] | null>(null);
  const [pendingDropError, setPendingDropError] = useState<string | null>(null);
  const [latestUndoBatch, setLatestUndoBatch] = useState<RemovedBatchSummary | null>(null);
  const [dismissedUndoId, setDismissedUndoId] = useState<string | null>(null);
  const [undoBusy, setUndoBusy] = useState(false);
  const [cleanupPreview, setCleanupPreview] = useState<CleanupPreview | null>(null);
  const [duplicateMode, setDuplicateMode] = useState<DuplicateMatchMode>("format_and_output_kind");
  const [cleanupBusy, setCleanupBusy] = useState(false);
  const [confirmExitActiveCount, setConfirmExitActiveCount] = useState<number | null>(null);
  const [autoExitState, setAutoExitState] = useState<{
    seconds: number;
    completedCount: number;
    failedCount: number;
  } | null>(null);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const dragCounter = useRef(0);

  const refreshAll = useCallback(async () => {
    const [nextTasks, nextTools, nextGroups, nextUndo] = await Promise.all([
      api.listTasks(false),
      api.getToolsStatus(),
      api.getPlaylistGroups(),
      api.getLatestUndoableBatch().catch(() => null),
    ]);
    setTasks(nextTasks);
    setToolsState(nextTools);
    setPlaylistGroups(Object.fromEntries(nextGroups.map((g) => [g.id, g])));
    setLatestUndoBatch(nextUndo);
  }, []);

  useEffect(() => {
    let active = true;

    Promise.all([
      api.getCoreStatus(),
      api.listTasks(false),
      api.getSettings(),
      api.getToolsStatus(),
      api.getPlaylistGroups(),
      api.getLatestUndoableBatch().catch(() => null),
    ])
      .then(([status, initialTasks, initialSettings, initialTools, initialGroups, initialUndo]) => {
        if (!active) return;
        setDbRecoveryStatus(status.recovery_status);
        setTasks(initialTasks);
        setSettings(initialSettings);
        setToolsState(initialTools);
        setPlaylistGroups(Object.fromEntries(initialGroups.map((g) => [g.id, g])));
        setLatestUndoBatch(initialUndo);
        setLoaded(true);
      })
      .catch((err) => {
        if (!active) return;
        setStartupError(String(err));
        setLoaded(true);
      });

    const unlistenCore = subscribeCoreEvents((ev) => {
      if (!active) return;
      switch (ev.event) {
        case "task_state_changed": {
          const updated = ev.payload.task;
          setSlowWarnings((prev) => {
            if (!prev[updated.id]) return prev;
            const next = { ...prev };
            delete next[updated.id];
            return next;
          });
          setTasks((prev) => {
            if (updated.state === "removed") {
              return prev.filter((t) => t.id !== updated.id);
            }
            const idx = prev.findIndex((t) => t.id === updated.id);
            if (idx === -1) return [...prev, updated];
            const copy = [...prev];
            copy[idx] = updated;
            return copy;
          });
          break;
        }
        case "task_progress": {
          const p = ev.payload;
          setSlowWarnings((prev) => {
            if (!prev[p.task_id]) return prev;
            const next = { ...prev };
            delete next[p.task_id];
            return next;
          });
          setTasks((prev) => {
            const idx = prev.findIndex((t) => t.id === p.task_id);
            if (idx === -1) return prev;
            const copy = [...prev];
            copy[idx] = {
              ...copy[idx],
              progress: p.progress,
              downloaded_bytes: p.downloaded_bytes,
              total_bytes: p.total_bytes ?? copy[idx].total_bytes,
              speed_bps: p.speed_bps,
              eta_secs: p.eta_secs,
            };
            return copy;
          });
          break;
        }
        case "task_slow_warning": {
          const w = ev.payload;
          setSlowWarnings((prev) => ({
            ...prev,
            [w.task_id]: { elapsed_secs: w.elapsed_secs, message: w.message },
          }));
          break;
        }
        case "queue_batch_changed": {
          void Promise.all([
            api.listTasks(false),
            api.getLatestUndoableBatch().catch(() => null),
          ])
            .then(([next, undo]) => {
              if (!active) return;
              setTasks(next);
              setLatestUndoBatch(undo);
              if (undo) setDismissedUndoId((prev) => (prev === undo.id ? prev : null));
            })
            .catch(() => {});
          break;
        }
        case "playlist_expanded": {
          const { source_task_id, group_id, playlist_title, entries } = ev.payload;
          setPlaylistGroups((prev) => ({
            ...prev,
            [group_id]: {
              id: group_id,
              source_url: entries[0]?.url ?? "",
              title: playlist_title,
              created_at: Date.now(),
            },
          }));
          setTasks((prev) => {
            const withoutSource = prev.filter((t) => t.id !== source_task_id);
            const existingIds = new Set(withoutSource.map((t) => t.id));
            const merged = [
              ...withoutSource,
              ...entries.filter((e) => !existingIds.has(e.id)),
            ];
            return merged.sort((a, b) =>
              a.queue_order !== b.queue_order
                ? a.queue_order - b.queue_order
                : a.created_at - b.created_at,
            );
          });
          setLastExpansion({
            sourceTaskId: source_task_id,
            entryIds: entries.map((e) => e.id),
          });
          break;
        }
        case "db_recovery_notice": {
          setDbRecoveryStatus(ev.payload.status);
          break;
        }
        case "queue_finished": {
          if (!ev.payload.shutdown_when_done) {
            setAutoExitState(null);
          }
          break;
        }
      }
    });

    const unlistenTools = subscribeToolsEvents((payload) => {
      if (active) setToolsState(payload);
    });

    const unlistenConfirmExit = subscribeConfirmExit((count) => {
      if (active) setConfirmExitActiveCount(count);
    });

    const unlistenAutoExitCountdown = subscribeAutoExitCountdown((payload) => {
      if (active) {
        setAutoExitState({
          seconds: payload.seconds,
          completedCount: payload.completed_count,
          failedCount: payload.failed_count,
        });
      }
    });

    const unlistenAutoExitCancelled = subscribeAutoExitCancelled(() => {
      if (active) setAutoExitState(null);
    });

    return () => {
      active = false;
      unlistenCore.then((u) => u()).catch(() => {});
      unlistenTools.then((u) => u()).catch(() => {});
      unlistenConfirmExit.then((u) => u()).catch(() => {});
      unlistenAutoExitCountdown.then((u) => u()).catch(() => {});
      unlistenAutoExitCancelled.then((u) => u()).catch(() => {});
    };
  }, []);

  // Global window-level browser URL drag-and-drop (with dragDropEnabled: false in tauri.conf.json)
  useEffect(() => {
    const onDragEnter = (e: DragEvent) => {
      e.preventDefault();
      if (e.dataTransfer) {
        e.dataTransfer.dropEffect = "copy";
      }
      dragCounter.current += 1;
      setDragActive(true);
    };

    const onDragOver = (e: DragEvent) => {
      e.preventDefault();
      if (e.dataTransfer) {
        e.dataTransfer.dropEffect = "copy";
      }
    };

    const onDragLeave = (e: DragEvent) => {
      e.preventDefault();
      dragCounter.current = Math.max(0, dragCounter.current - 1);
      if (dragCounter.current === 0) {
        setDragActive(false);
      }
    };

    const onDrop = async (e: DragEvent) => {
      e.preventDefault();
      dragCounter.current = 0;
      setDragActive(false);

      const dt = e.dataTransfer;
      if (!dt) return;

      let combined = collectCandidateDropText(dt);
      if (dt.files && dt.files.length > 0) {
        for (const f of Array.from(dt.files)) {
          if (f.name.toLowerCase().endsWith(".url") || f.type.startsWith("text/")) {
            try {
              const txt = await f.text();
              combined += `\n${txt}`;
            } catch {
              // Ignore unreadable binary drop
            }
          }
        }
      }

      const urls = await api.extractUrlsFromDrop(combined).catch(() => []);
      setActiveTab("home");
      if (urls.length > 0) {
        setPendingDropError(null);
        setPendingDropUrls(urls);
      } else {
        setPendingDropUrls(null);
        setPendingDropError("Only valid http:// and https:// links can be dropped into Grabber.");
      }
    };

    window.addEventListener("dragenter", onDragEnter);
    window.addEventListener("dragover", onDragOver);
    window.addEventListener("dragleave", onDragLeave);
    window.addEventListener("drop", onDrop);
    return () => {
      window.removeEventListener("dragenter", onDragEnter);
      window.removeEventListener("dragover", onDragOver);
      window.removeEventListener("dragleave", onDragLeave);
      window.removeEventListener("drop", onDrop);
    };
  }, []);

  // Apply theme, accent, density, and motion preferences on document root
  useEffect(() => {
    const root = document.documentElement;
    const mq = window.matchMedia("(prefers-color-scheme: dark)");

    const applyTheme = () => {
      const resolved =
        settings.theme === "system"
          ? mq.matches
            ? "dark"
            : "light"
          : settings.theme;
      root.setAttribute("data-theme", resolved);
    };

    applyTheme();
    root.setAttribute("data-accent", settings.accent_color);
    root.setAttribute("data-density", settings.list_density);
    root.setAttribute("data-motion-pref", settings.reduce_motion);
    root.setAttribute("data-high-contrast", settings.high_contrast ? "true" : "false");
    root.setAttribute("data-font-scale", settings.font_scale === "large" ? "large" : "normal");
    if (settings.reduce_motion === "on") {
      root.setAttribute("data-reduced-motion", "true");
    } else if (settings.reduce_motion === "off") {
      root.setAttribute("data-reduced-motion", "false");
    } else {
      root.removeAttribute("data-reduced-motion");
    }

    mq.addEventListener("change", applyTheme);
    return () => mq.removeEventListener("change", applyTheme);
  }, [
    settings.theme,
    settings.accent_color,
    settings.list_density,
    settings.reduce_motion,
    settings.high_contrast,
    settings.font_scale,
  ]);

  const handleUpdateSettings = useCallback(async (next: SimpleSettings) => {
    const saved = await api.saveSettings(next);
    setSettings(saved);
  }, []);

  const clearPendingDrop = useCallback(() => {
    setPendingDropUrls(null);
    setPendingDropError(null);
  }, []);

  const handleUndoBatch = useCallback(
    async (batchId: string) => {
      setUndoBusy(true);
      try {
        await api.undoRemovedBatch(batchId);
        setDismissedUndoId(null);
        await refreshAll();
      } finally {
        setUndoBusy(false);
      }
    },
    [refreshAll],
  );

  // Global keyboard shortcuts (respecting standard Windows text-editing inside inputs)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inEditable = !!(
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      );

      if (e.key === "Escape") {
        if (shortcutsOpen) {
          setShortcutsOpen(false);
          return;
        }
        if (confirmExitActiveCount !== null) {
          setConfirmExitActiveCount(null);
          return;
        }
        if (cleanupPreview) {
          setCleanupPreview(null);
          return;
        }
      }

      const mod = e.metaKey || e.ctrlKey;
      if (mod && !e.shiftKey && !e.altKey) {
        const k = e.key.toLowerCase();
        if (k === "n") {
          e.preventDefault();
          setActiveTab("home");
          window.setTimeout(() => {
            const box = document.querySelector<HTMLTextAreaElement>("textarea.textarea-paste");
            box?.focus();
          }, 50);
          return;
        }
        if (k === "f" && (activeTab === "downloads" || activeTab === "history")) {
          e.preventDefault();
          const searchEl = document.querySelector<HTMLInputElement>('input[type="search"]');
          searchEl?.focus();
          searchEl?.select();
          return;
        }
        if (k === "z" && !inEditable && latestUndoBatch && !cleanupPreview) {
          e.preventDefault();
          void handleUndoBatch(latestUndoBatch.id);
        }
      }

      if (!inEditable && e.key === "?" && !e.metaKey && !e.ctrlKey && !e.altKey) {
        setShortcutsOpen(true);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activeTab,
    latestUndoBatch,
    cleanupPreview,
    confirmExitActiveCount,
    shortcutsOpen,
    handleUndoBatch,
  ]);

  const handleOpenKeepFirst = useCallback(async () => {
    try {
      const preview = await api.previewKeepFirstOnly();
      setCleanupPreview(preview);
    } catch (err) {
      setStartupError(`Could not prepare Keep First preview: ${String(err)}`);
    }
  }, []);

  const handleOpenRemoveDuplicates = useCallback(
    async (modeOverride?: DuplicateMatchMode) => {
      try {
        const m = modeOverride ?? duplicateMode;
        if (modeOverride) setDuplicateMode(modeOverride);
        const preview = await api.previewRemoveDuplicates(m);
        setCleanupPreview(preview);
      } catch (err) {
        setStartupError(`Could not prepare Remove Duplicates preview: ${String(err)}`);
      }
    },
    [duplicateMode],
  );

  const handleConfirmCleanupRemove = useCallback(
    async (
      taskIds: string[],
      kind: CleanupPreview["kind"],
      expectedStates?: Record<string, string>,
    ) => {
      if (taskIds.length === 0) {
        setCleanupPreview(null);
        return;
      }
      setCleanupBusy(true);
      try {
        const desc =
          kind === "keep_first_only"
            ? `Keep First Video Only (${taskIds.length} removed)`
            : `Remove Duplicates (${taskIds.length} removed)`;
        await api.removeTasksBatch(kind, desc, taskIds, expectedStates);
        setDismissedUndoId(null);
        setCleanupPreview(null);
        await refreshAll();
      } catch (err) {
        const refreshed =
          kind === "keep_first_only"
            ? await api.previewKeepFirstOnly().catch(() => null)
            : await api.previewRemoveDuplicates(duplicateMode).catch(() => null);
        if (refreshed) {
          setCleanupPreview(refreshed);
        }
        await refreshAll().catch(() => {});
        throw err;
      } finally {
        setCleanupBusy(false);
      }
    },
    [duplicateMode, refreshAll],
  );

  const visibleUndoBatch =
    latestUndoBatch && latestUndoBatch.id !== dismissedUndoId ? latestUndoBatch : null;

  const activeDownloadsCount = useMemo(
    () =>
      tasks.filter((t) =>
        ["queued", "downloading", "processing", "retrying"].includes(t.state),
      ).length,
    [tasks],
  );

  if (!loaded) {
    return (
      <div
        style={{
          height: "100vh",
          display: "flex",
          alignItems: "center",
          justifyContent: "center",
          color: "var(--text-quiet)",
        }}
      >
        Opening Grabber...
      </div>
    );
  }

  return (
    <div className={`app-shell ${dragActive ? "drop-active-ring" : ""}`}>
      <NavRail
        activeTab={activeTab}
        onSelect={setActiveTab}
        activeDownloadsCount={activeDownloadsCount}
        uiMode={settings.ui_mode}
      />

      <main className="main-pane">
        {startupError && (
          <div className="banner banner-error" style={{ margin: "16px 32px 0" }}>
            <div>
              <div style={{ fontWeight: 600 }}>Could not start Grabber cleanly</div>
              <div className="text-caption">{startupError}</div>
            </div>
          </div>
        )}

        {visibleUndoBatch && (
          <div style={{ padding: "10px 32px 0", maxWidth: 1064, width: "100%", margin: "0 auto" }}>
            <UndoBar
              batch={visibleUndoBatch}
              busy={undoBusy}
              onUndo={handleUndoBatch}
              onDismiss={(id) => setDismissedUndoId(id)}
            />
          </div>
        )}

        {activeTab === "home" && (
          <HomePage
            tasks={tasks}
            playlistGroups={playlistGroups}
            lastExpansion={lastExpansion}
            onClearExpansion={() => setLastExpansion(null)}
            settings={settings}
            toolsState={toolsState}
            dbRecoveryStatus={dbRecoveryStatus}
            slowTaskWarnings={slowWarnings}
            pendingDropUrls={pendingDropUrls}
            pendingDropError={pendingDropError}
            onClearPendingDrop={clearPendingDrop}
            onNavigateDownloads={() => setActiveTab("downloads")}
            onNavigateHistory={() => setActiveTab("history")}
            onOpenKeepFirst={handleOpenKeepFirst}
            onOpenRemoveDuplicates={() => handleOpenRemoveDuplicates()}
            onRefresh={refreshAll}
            onUpdateSettings={handleUpdateSettings}
          />
        )}

        {activeTab === "downloads" && (
          <DownloadsPage
            tasks={tasks}
            playlistGroups={playlistGroups}
            slowTaskWarnings={slowWarnings}
            onNavigateHome={() => setActiveTab("home")}
            onOpenKeepFirst={handleOpenKeepFirst}
            onOpenRemoveDuplicates={() => handleOpenRemoveDuplicates()}
            onRefresh={refreshAll}
          />
        )}

        {activeTab === "history" && (
          <HistoryPage
            tasks={tasks}
            onNavigateHome={() => setActiveTab("home")}
            onNavigateDownloads={() => setActiveTab("downloads")}
            onRefresh={refreshAll}
          />
        )}

        {activeTab === "settings" && (
          <SettingsPage
            settings={settings}
            toolsState={toolsState}
            onUpdateSettings={handleUpdateSettings}
            onRefresh={refreshAll}
            onOpenShortcuts={() => setShortcutsOpen(true)}
          />
        )}
      </main>

      <CleanupPreviewDialog
        preview={cleanupPreview}
        duplicateMode={duplicateMode}
        busy={cleanupBusy}
        onChangeDuplicateMode={(m) => void handleOpenRemoveDuplicates(m)}
        onConfirmRemove={handleConfirmCleanupRemove}
        onClose={() => setCleanupPreview(null)}
      />

      <ShortcutsDialog open={shortcutsOpen} onClose={() => setShortcutsOpen(false)} />

      <Dialog.Root
        open={autoExitState !== null}
        onOpenChange={(o) => {
          if (!o) {
            setAutoExitState(null);
            void api.cancelAutoShutdown();
          }
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content" style={{ maxWidth: 460 }}>
            <Dialog.Title className="h-title" style={{ fontSize: 18 }}>
              Queue finished — exiting Grabber in {autoExitState?.seconds ?? 0}s
            </Dialog.Title>
            <div className="text-quiet">
              {autoExitState?.completedCount ?? 0} completed
              {autoExitState && autoExitState.failedCount > 0
                ? ` · ${autoExitState.failedCount} failed`
                : ""}
              . Grabber will close cleanly unless you choose to stay open or start new work.
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, flexWrap: "wrap" }}>
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => {
                  setAutoExitState(null);
                  void api.cancelAutoShutdown();
                }}
              >
                Stay Open (Cancel Exit)
              </button>
              <button
                type="button"
                className="btn"
                onClick={() => {
                  setAutoExitState(null);
                  void api.confirmAutoExitNow().catch(() => {});
                }}
              >
                Exit Grabber Now
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root
        open={confirmExitActiveCount !== null}
        onOpenChange={(o) => !o && setConfirmExitActiveCount(null)}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content" style={{ maxWidth: 460 }}>
            <Dialog.Title className="h-title" style={{ fontSize: 18 }}>
              Downloads are still running
            </Dialog.Title>
            <div className="text-quiet">
              {confirmExitActiveCount} active{" "}
              {confirmExitActiveCount === 1 ? "download is" : "downloads are"} currently in
              progress. Would you like to keep downloading in the{" "}
              {isMacOs ? "menu bar" : "system tray"}, or pause safely and exit?
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, flexWrap: "wrap" }}>
              <button
                type="button"
                className="btn"
                onClick={() => setConfirmExitActiveCount(null)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="btn"
                onClick={() => {
                  setConfirmExitActiveCount(null);
                  void api.hideToTray();
                }}
              >
                {isMacOs ? "Keep in menu bar" : "Keep in tray"}
              </button>
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => {
                  setConfirmExitActiveCount(null);
                  void api.pauseAndQuit();
                }}
              >
                Pause & exit safely
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </div>
  );
}
