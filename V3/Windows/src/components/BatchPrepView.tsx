import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ArrowLeft,
  CheckSquare,
  ChevronDown,
  ChevronRight,
  CopyMinus,
  Download,
  FileAudio,
  FileVideo,
  Folder,
  Loader2,
  Plus,
  RotateCcw,
  Sparkles,
  Square,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import {
  type OutputKind,
  type PlaylistGroupRecord,
  type StartReadyItem,
  type TaskRecord,
  parseLinkMetadata,
} from "../types/domain";
import {
  folderBaseName,
  formatBytes,
  formatDuration,
  heightToHumanLabel,
  parseInputUrls,
  resolvePreferredQualityForMeta,
} from "../utils/format";
import { Banner } from "./Banner";
import { ProgressBar } from "./ProgressBar";

const VIDEO_FORMATS = ["mp4", "mkv", "webm"] as const;
const AUDIO_FORMATS = ["m4a", "mp3", "opus", "flac", "wav"] as const;
const QUALITY_LADDER = [
  { id: "best", label: "Best available" },
  { id: "4320p", label: "4320p (8K)" },
  { id: "2160p", label: "2160p (4K)" },
  { id: "1440p", label: "1440p (2K)" },
  { id: "1080p", label: "1080p (Full HD)" },
  { id: "720p", label: "720p (HD)" },
  { id: "480p", label: "480p" },
  { id: "360p", label: "360p" },
  { id: "240p", label: "240p" },
  { id: "144p", label: "144p" },
] as const;

interface PrepItemDraft {
  selected: boolean;
  outputKind: OutputKind;
  preferredQuality: string;
  formatExt: string;
  saveDir: string;
  saveSubtitles: boolean;
  manuallyOverridden: boolean;
}

interface BatchPrepViewProps {
  batchTasks: TaskRecord[];
  playlistGroups: Record<string, PlaylistGroupRecord>;
  defaultOutputKind: OutputKind;
  defaultPreferredQuality: string;
  defaultFormatExt: string;
  defaultSaveDir: string;
  slowTaskWarnings: Record<string, { elapsed_secs: number; message: string }>;
  checkStartTime: number | null;
  nowMs: number;
  submitBusy: boolean;
  submitError: string | null;
  onStartItems: (items: StartReadyItem[], goToDownloads: boolean) => Promise<void>;
  onRetryTask: (taskId: string) => Promise<void>;
  onCancelTask: (taskId: string) => Promise<void>;
  onCancelMany: (taskIds: string[]) => Promise<void>;
  onStopChecking: () => Promise<void>;
  onBack: () => Promise<void>;
  onInspectDetails: (task: TaskRecord) => void;
  onAddMoreUrls: (urls: string[]) => Promise<void>;
  onOpenKeepFirst?: () => Promise<void>;
  onOpenRemoveDuplicates?: () => Promise<void>;
}

export function BatchPrepView({
  batchTasks,
  playlistGroups,
  defaultOutputKind,
  defaultPreferredQuality,
  defaultFormatExt,
  defaultSaveDir,
  slowTaskWarnings,
  checkStartTime,
  nowMs,
  submitBusy,
  submitError,
  onStartItems,
  onRetryTask,
  onCancelTask,
  onCancelMany,
  onStopChecking,
  onBack,
  onInspectDetails,
  onAddMoreUrls,
  onOpenKeepFirst,
  onOpenRemoveDuplicates,
}: BatchPrepViewProps) {
  const [globalPrefQuality, setGlobalPrefQuality] = useState<string>(
    defaultPreferredQuality || "best",
  );
  const [drafts, setDrafts] = useState<Record<string, PrepItemDraft>>({});
  const [expandedPlaylists, setExpandedPlaylists] = useState<Record<string, boolean>>({});
  const [addMoreText, setAddMoreText] = useState("");
  const [showAddMore, setShowAddMore] = useState(false);

  // Sync draft configs progressively whenever new tasks arrive (preserve existing drafts & manual overrides)
  useEffect(() => {
    setDrafts((prev) => {
      let changed = false;
      const next = { ...prev };
      for (const t of batchTasks) {
        if (!next[t.id]) {
          changed = true;
          next[t.id] = {
            selected: t.state !== "failed" && t.state !== "cancelled",
            outputKind: defaultOutputKind,
            preferredQuality: globalPrefQuality,
            formatExt: defaultFormatExt,
            saveDir: t.save_dir || defaultSaveDir,
            saveSubtitles: false,
            manuallyOverridden: false,
          };
        }
      }
      return changed ? next : prev;
    });
  }, [batchTasks, defaultOutputKind, defaultFormatExt, defaultSaveDir, globalPrefQuality]);

  const orderedTasks = useMemo(
    () =>
      [...batchTasks].sort((a, b) =>
        a.queue_order !== b.queue_order
          ? a.queue_order - b.queue_order
          : a.created_at - b.created_at,
      ),
    [batchTasks],
  );

  const getDraft = (t: TaskRecord): PrepItemDraft =>
    drafts[t.id] ?? {
      selected: t.state !== "failed" && t.state !== "cancelled",
      outputKind: defaultOutputKind,
      preferredQuality: globalPrefQuality,
      formatExt: defaultFormatExt,
      saveDir: t.save_dir || defaultSaveDir,
      saveSubtitles: false,
      manuallyOverridden: false,
    };

  const readyTasks = orderedTasks.filter((t) => t.state === "ready");
  const checkingTasks = orderedTasks.filter(
    (t) => t.state === "checking" || t.state === "waiting_to_check",
  );
  const failedTasks = orderedTasks.filter((t) => t.state === "failed");

  const resolvedById = useMemo(() => {
    const map: Record<string, ReturnType<typeof resolvePreferredQualityForMeta>> = {};
    for (const t of orderedTasks) {
      const draft = drafts[t.id] ?? {
        selected: t.state !== "failed" && t.state !== "cancelled",
        outputKind: defaultOutputKind,
        preferredQuality: globalPrefQuality,
        formatExt: defaultFormatExt,
        saveDir: t.save_dir || defaultSaveDir,
        saveSubtitles: false,
        manuallyOverridden: false,
      };
      const meta = parseLinkMetadata(t.metadata_json);
      map[t.id] = resolvePreferredQualityForMeta(
        draft.preferredQuality,
        meta,
        draft.outputKind,
        draft.formatExt,
        true,
      );
    }
    return map;
  }, [orderedTasks, drafts, defaultOutputKind, defaultFormatExt, defaultSaveDir, globalPrefQuality]);

  const selectedIds = useMemo(
    () => orderedTasks.filter((t) => getDraft(t).selected).map((t) => t.id),
    [orderedTasks, drafts],
  );
  const selectedReadyTasks = useMemo(
    () =>
      readyTasks.filter((t) => {
        const d = getDraft(t);
        const res = resolvedById[t.id];
        return d.selected && !res?.unavailableError;
      }),
    [readyTasks, drafts, resolvedById],
  );

  // Combined approximate size of selected ready videos
  const selectionStats = useMemo(() => {
    let knownBytes = 0;
    let unknownCount = 0;
    let videoItemCount = 0;
    let fallbackCount = 0;

    for (const t of selectedReadyTasks) {
      const meta = parseLinkMetadata(t.metadata_json);
      const res = resolvedById[t.id];
      if (meta?.is_playlist && meta.entries.length > 0) {
        const avail = meta.entries.filter((e) => !e.unavailable).length;
        videoItemCount += avail;
        unknownCount += avail;
      } else {
        videoItemCount += 1;
        if (res?.estimatedBytes !== null && res?.estimatedBytes !== undefined) {
          knownBytes += res.estimatedBytes;
        } else {
          unknownCount += 1;
        }
        if (res?.fallbackWarning) {
          fallbackCount += 1;
        }
      }
    }
    return { knownBytes, unknownCount, videoItemCount, fallbackCount };
  }, [selectedReadyTasks, resolvedById]);

  const totalChecked = readyTasks.length + failedTasks.length;
  const progressPct =
    orderedTasks.length > 0 ? Math.round((totalChecked / orderedTasks.length) * 100) : 0;
  const elapsedSec = checkStartTime
    ? Math.max(0, Math.floor((nowMs - checkStartTime) / 1000))
    : 0;

  // Global preferred quality applies automatically to items that haven't been manually overridden
  const handleGlobalQualityChange = (newPref: string) => {
    setGlobalPrefQuality(newPref);
    setDrafts((prev) => {
      const next = { ...prev };
      for (const t of orderedTasks) {
        const cur = next[t.id];
        if (cur && !cur.manuallyOverridden) {
          next[t.id] = { ...cur, preferredQuality: newPref };
        }
      }
      return next;
    });
  };

  const updateSingleDraft = (taskId: string, patch: Partial<PrepItemDraft>) => {
    setDrafts((prev) => {
      const cur = prev[taskId] ?? {
        selected: true,
        outputKind: defaultOutputKind,
        preferredQuality: globalPrefQuality,
        formatExt: defaultFormatExt,
        saveDir: defaultSaveDir,
        saveSubtitles: false,
        manuallyOverridden: false,
      };
      return {
        ...prev,
        [taskId]: { ...cur, ...patch },
      };
    });
  };

  const applyBulkToSelected = (updater: (cur: PrepItemDraft) => PrepItemDraft) => {
    if (selectedIds.length === 0) return;
    const selectedSet = new Set(selectedIds);
    setDrafts((prev) => {
      const next = { ...prev };
      for (const t of orderedTasks) {
        if (!selectedSet.has(t.id)) continue;
        const cur = next[t.id] ?? getDraft(t);
        next[t.id] = updater(cur);
      }
      return next;
    });
  };

  const handleBulkPickFolder = async () => {
    if (selectedIds.length === 0) return;
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        defaultPath: defaultSaveDir,
        title: "Choose save location for selected videos",
      });
      if (typeof picked === "string" && picked.trim()) {
        applyBulkToSelected((cur) => ({
          ...cur,
          saveDir: picked,
          manuallyOverridden: true,
        }));
      }
    } catch {
      // Cancelled
    }
  };

  const buildStartPayload = (): StartReadyItem[] =>
    selectedReadyTasks.map((t) => {
      const d = getDraft(t);
      const res = resolvedById[t.id];
      return {
        task_id: t.id,
        output_kind: d.outputKind,
        quality: res?.resolvedQualityId ?? d.preferredQuality,
        format_ext: d.formatExt,
        save_dir: d.saveDir || defaultSaveDir,
        save_subtitles: d.outputKind === "video" ? d.saveSubtitles : false,
        allow_fallback: true,
      };
    });

  return (
    <div className="page-scroll">
      <div className="page-container-wide" style={{ height: "auto" }}>
        {/* Header */}
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 12,
            flexWrap: "wrap",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
            <button type="button" className="btn btn-ghost" onClick={() => void onBack()}>
              <ArrowLeft size={18} strokeWidth={1.8} />
              Back
            </button>
            <div>
              <h1 className="h-title">Prepare downloads ({orderedTasks.length})</h1>
              <div className="text-caption tabular-nums">
                {readyTasks.length} ready · {checkingTasks.length} checking ·{" "}
                {failedTasks.length} failed · 0:{String(elapsedSec).padStart(2, "0")} elapsed
              </div>
            </div>
          </div>

          <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
            {onOpenKeepFirst && orderedTasks.some((t) => t.playlist_group_id !== null) && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => void onOpenKeepFirst()}
                title="Keep only the first original video from each playlist"
              >
                <Sparkles size={14} />
                Keep First Video Only
              </button>
            )}
            {onOpenRemoveDuplicates && orderedTasks.length > 1 && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => void onOpenRemoveDuplicates()}
                title="Preview and remove duplicate links"
              >
                <CopyMinus size={14} />
                Remove Duplicates
              </button>
            )}
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => setShowAddMore((v) => !v)}
            >
              <Plus size={15} />
              Add links
            </button>
            {checkingTasks.length > 0 && (
              <button type="button" className="btn btn-sm" onClick={() => void onStopChecking()}>
                Stop checking
              </button>
            )}
          </div>
        </div>

        {showAddMore && (
          <div className="card" style={{ display: "flex", gap: 8, alignItems: "center" }}>
            <textarea
              className="textarea-paste"
              style={{ minHeight: 42, padding: "8px 12px" }}
              placeholder="Paste more URLs on separate lines or drag links anywhere..."
              value={addMoreText}
              onChange={(e) => setAddMoreText(e.target.value)}
            />
            <button
              type="button"
              className="btn btn-primary"
              disabled={!addMoreText.trim()}
              onClick={async () => {
                const urls = parseInputUrls(addMoreText);
                if (urls.length > 0) {
                  setAddMoreText("");
                  setShowAddMore(false);
                  await onAddMoreUrls(urls);
                }
              }}
            >
              Check
            </button>
          </div>
        )}

        {submitError && (
          <Banner
            tone="error"
            icon={<AlertTriangle size={18} />}
            title="Could not start selected downloads"
            description={submitError}
          />
        )}

        {/* Analysis progress + Global Preferred Max Quality */}
        <div
          className="card"
          style={{
            display: "flex",
            flexDirection: "column",
            gap: 12,
          }}
        >
          <ProgressBar
            value={progressPct}
            variant={checkingTasks.length === 0 ? "done" : "active"}
            label="Link analysis progress"
          />

          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 12,
              flexWrap: "wrap",
            }}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 10, flexWrap: "wrap" }}>
              <label htmlFor="global-pref-quality" style={{ fontWeight: 500 }}>
                Preferred max quality:
              </label>
              <select
                id="global-pref-quality"
                className="select-control"
                value={globalPrefQuality}
                onChange={(e) => handleGlobalQualityChange(e.target.value)}
              >
                {QUALITY_LADDER.map((q) => (
                  <option key={q.id} value={q.id}>
                    {q.label}
                  </option>
                ))}
              </select>
              <span className="text-caption">
                Each video automatically uses the highest resolution up to this limit.
              </span>
            </div>

            {selectionStats.fallbackCount > 0 && (
              <span className="pill pill-warning tabular-nums">
                {selectionStats.fallbackCount} using lower available resolution
              </span>
            )}
          </div>
        </div>

        {/* Selection & Bulk Toolbar */}
        <div
          className="card"
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 10,
            flexWrap: "wrap",
            padding: "10px 14px",
            background: "var(--bg-sunken)",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() =>
                setDrafts((prev) => {
                  const next = { ...prev };
                  for (const t of orderedTasks) {
                    const cur = next[t.id] ?? getDraft(t);
                    next[t.id] = { ...cur, selected: true };
                  }
                  return next;
                })
              }
            >
              <CheckSquare size={14} />
              Select all
            </button>
            <button
              type="button"
              className="btn btn-sm"
              disabled={selectedIds.length === 0}
              onClick={() =>
                setDrafts((prev) => {
                  const next = { ...prev };
                  for (const t of orderedTasks) {
                    const cur = next[t.id] ?? getDraft(t);
                    next[t.id] = { ...cur, selected: false };
                  }
                  return next;
                })
              }
            >
              <Square size={14} />
              Deselect all
            </button>
            <button
              type="button"
              className="btn btn-sm"
              disabled={failedTasks.length === 0}
              onClick={() =>
                setDrafts((prev) => {
                  const next = { ...prev };
                  for (const t of orderedTasks) {
                    const cur = next[t.id] ?? getDraft(t);
                    next[t.id] = { ...cur, selected: t.state === "failed" };
                  }
                  return next;
                })
              }
            >
              Select failed ({failedTasks.length})
            </button>
            <button
              type="button"
              className="btn btn-sm btn-danger"
              disabled={selectedIds.length === 0}
              onClick={() => void onCancelMany(selectedIds)}
            >
              <Trash2 size={14} />
              Remove selected ({selectedIds.length})
            </button>
          </div>

          <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
            <span className="text-caption" style={{ fontWeight: 500 }}>
              Bulk ({selectedIds.length} selected):
            </span>
            <select
              className="select-control"
              style={{ height: 30, fontSize: 13 }}
              aria-label="Bulk type for selected videos"
              disabled={selectedIds.length === 0}
              value=""
              onChange={(e) => {
                const kind = e.target.value as OutputKind | "";
                if (!kind) return;
                applyBulkToSelected((cur) => ({
                  ...cur,
                  outputKind: kind,
                  formatExt:
                    kind === "audio"
                      ? (AUDIO_FORMATS as readonly string[]).includes(cur.formatExt)
                        ? cur.formatExt
                        : "m4a"
                      : (VIDEO_FORMATS as readonly string[]).includes(cur.formatExt)
                        ? cur.formatExt
                        : "mp4",
                  manuallyOverridden: true,
                }));
              }}
            >
              <option value="" disabled>
                Type…
              </option>
              <option value="video">Set Video</option>
              <option value="audio">Set Audio only</option>
            </select>

            <select
              className="select-control"
              style={{ height: 30, fontSize: 13 }}
              aria-label="Bulk quality for selected videos"
              disabled={selectedIds.length === 0}
              value=""
              onChange={(e) => {
                const val = e.target.value;
                if (!val) return;
                applyBulkToSelected((cur) => ({
                  ...cur,
                  outputKind: "video",
                  preferredQuality: val,
                  formatExt: (VIDEO_FORMATS as readonly string[]).includes(cur.formatExt)
                    ? cur.formatExt
                    : "mp4",
                  manuallyOverridden: true,
                }));
              }}
            >
              <option value="" disabled>
                Quality…
              </option>
              {QUALITY_LADDER.map((q) => (
                <option key={q.id} value={q.id}>
                  {q.label}
                </option>
              ))}
            </select>

            <select
              className="select-control"
              style={{ height: 30, fontSize: 13 }}
              aria-label="Bulk format for selected videos"
              disabled={selectedIds.length === 0}
              value=""
              onChange={(e) => {
                const ext = e.target.value;
                if (!ext) return;
                const isAudioExt = (AUDIO_FORMATS as readonly string[]).includes(ext);
                applyBulkToSelected((cur) => ({
                  ...cur,
                  outputKind: isAudioExt ? "audio" : "video",
                  formatExt: ext,
                  manuallyOverridden: true,
                }));
              }}
            >
              <option value="" disabled>
                Format…
              </option>
              <optgroup label="Video formats">
                {VIDEO_FORMATS.map((ext) => (
                  <option key={ext} value={ext}>
                    {ext.toUpperCase()}
                  </option>
                ))}
              </optgroup>
              <optgroup label="Audio formats">
                {AUDIO_FORMATS.map((ext) => (
                  <option key={ext} value={ext}>
                    {ext.toUpperCase()}
                  </option>
                ))}
              </optgroup>
            </select>

            <button
              type="button"
              className="btn btn-sm"
              disabled={selectedIds.length === 0}
              onClick={() => void handleBulkPickFolder()}
            >
              <Folder size={14} />
              Save folder…
            </button>
          </div>
        </div>

        {/* Independent Video Preparation Cards (preserving input order) */}
        <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
          {orderedTasks.map((t, idx) => {
            const draft = getDraft(t);
            const meta = parseLinkMetadata(t.metadata_json);
            const resolved = resolvedById[t.id];
            const isExpanded = !!expandedPlaylists[t.id];
            const isSlow =
              !!slowTaskWarnings[t.id] ||
              (t.state === "checking" && elapsedSec >= 15);
            const availEntries = meta?.entries.filter((e) => !e.unavailable).length ?? 0;

            const availableVideoOpts =
              meta?.quality_options.filter((q) => q.output_kind === "video") ?? [];

            return (
              <div
                key={t.id}
                className="card"
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: 10,
                  borderColor:
                    t.state === "failed"
                      ? "var(--error)"
                      : draft.selected
                        ? "var(--border-line)"
                        : undefined,
                  opacity: draft.selected || t.state === "failed" ? 1 : 0.72,
                }}
              >
                <div
                  style={{
                    display: "flex",
                    alignItems: "flex-start",
                    gap: 12,
                  }}
                >
                  {/* Selection Checkbox */}
                  <input
                    type="checkbox"
                    style={{ marginTop: 6, width: 16, height: 16, cursor: "pointer" }}
                    aria-label={`Select ${t.state === "ready" ? t.title : t.url}`}
                    checked={draft.selected}
                    onChange={(e) =>
                      updateSingleDraft(t.id, { selected: e.target.checked })
                    }
                  />

                  {/* Thumbnail */}
                  <div
                    className="media-thumb"
                    style={{ width: 112, height: 64, borderRadius: 8 }}
                  >
                    {t.thumbnail_url ? (
                      <img src={t.thumbnail_url} alt="" />
                    ) : draft.outputKind === "audio" ? (
                      <FileAudio size={22} strokeWidth={1.6} />
                    ) : (
                      <FileVideo size={22} strokeWidth={1.6} />
                    )}
                  </div>

                  {/* Metadata & Status */}
                  <div style={{ minWidth: 0, flex: 1 }}>
                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: 8,
                        flexWrap: "wrap",
                      }}
                    >
                      <span className="text-caption tabular-nums">#{idx + 1}</span>
                      {t.playlist_group_id && (
                        <span className="pill">
                          {playlistGroups[t.playlist_group_id]?.title
                            ? `${playlistGroups[t.playlist_group_id].title} · #${t.playlist_index ?? idx + 1}`
                            : `Playlist #${t.playlist_index ?? idx + 1}`}
                        </span>
                      )}
                      <span style={{ fontWeight: 600, wordBreak: "break-word" }}>
                        {t.state === "ready" || t.state === "waiting_to_check" || t.state === "checking" || (t.state === "failed" && !!t.playlist_group_id)
                          ? t.title
                          : t.url}
                      </span>

                      {t.state === "ready" && (
                        <span className="pill pill-success">
                          {meta?.is_playlist ? `Playlist · ${availEntries} videos` : "Ready"}
                        </span>
                      )}
                      {(t.state === "waiting_to_check" || t.state === "checking") && (
                        <span className={`pill ${isSlow ? "pill-warning" : "pill-accent"}`}>
                          <Loader2 size={12} className="spin" />
                          {t.state === "waiting_to_check"
                            ? "Waiting to check"
                            : isSlow
                              ? "Taking longer than usual"
                              : "Checking link"}
                        </span>
                      )}
                      {t.state === "failed" && (
                        <span className="pill pill-error">Failed</span>
                      )}
                    </div>

                    <div
                      className="text-caption"
                      style={{
                        marginTop: 4,
                        wordBreak: "break-all",
                      }}
                    >
                      {t.state === "ready" && (
                        <span className="tabular-nums">
                          {[
                            t.uploader,
                            t.duration_secs ? formatDuration(t.duration_secs) : null,
                            resolved?.maxAvailableLabel
                              ? `Max: ${resolved.maxAvailableLabel}`
                              : null,
                            draft.outputKind === "video"
                              ? `Selected: ${resolved?.resolvedQualityLabel ?? draft.preferredQuality}`
                              : `Selected: Audio`,
                            `Format: ${draft.formatExt.toUpperCase()}`,
                            resolved?.estimatedBytes !== null &&
                            resolved?.estimatedBytes !== undefined
                              ? `~${formatBytes(resolved.estimatedBytes)} (approx.)`
                              : meta?.is_playlist
                                ? `${availEntries} videos`
                                : "Estimate unavailable",
                            `Folder: ${folderBaseName(draft.saveDir || defaultSaveDir)}`,
                          ]
                            .filter(Boolean)
                            .join(" · ")}
                        </span>
                      )}
                      {t.state === "failed" && (
                        <span style={{ color: "var(--error)" }}>
                          {t.error_message ?? "Could not analyze this link."}
                        </span>
                      )}
                      {(t.state === "waiting_to_check" || t.state === "checking") && (
                        <span>Analysing metadata independently…</span>
                      )}
                    </div>

                    {/* Fallback warning or quality unavailable error */}
                    {t.state === "ready" && resolved?.fallbackWarning && (
                      <div
                        className="text-caption"
                        style={{
                          marginTop: 6,
                          color: "var(--warning)",
                          fontWeight: 500,
                          display: "flex",
                          alignItems: "center",
                          gap: 6,
                        }}
                      >
                        <AlertTriangle size={14} />
                        {resolved.fallbackWarning}
                      </div>
                    )}
                    {t.state === "ready" && resolved?.unavailableError && (
                      <div
                        className="text-caption"
                        style={{
                          marginTop: 6,
                          color: "var(--error)",
                          fontWeight: 500,
                          display: "flex",
                          alignItems: "center",
                          gap: 6,
                        }}
                      >
                        <AlertTriangle size={14} />
                        {resolved.unavailableError}
                      </div>
                    )}
                  </div>

                  {/* Per-Item Action Buttons */}
                  <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                    {t.state === "ready" && meta?.is_playlist && meta.entries.length > 0 && (
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() =>
                          setExpandedPlaylists((prev) => ({
                            ...prev,
                            [t.id]: !prev[t.id],
                          }))
                        }
                      >
                        {isExpanded ? <ChevronDown size={15} /> : <ChevronRight size={15} />}
                        {isExpanded ? "Hide" : "Show"}
                      </button>
                    )}

                    {t.state === "failed" && (
                      <>
                        {!(t.error_code === "unavailable" && !t.is_retryable) && (
                          <button
                            type="button"
                            className="btn btn-sm"
                            onClick={() => void onRetryTask(t.id)}
                          >
                            <RotateCcw size={14} />
                            Retry
                          </button>
                        )}
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => onInspectDetails(t)}
                        >
                          Details
                        </button>
                      </>
                    )}

                    <button
                      type="button"
                      className="btn btn-sm btn-ghost"
                      aria-label={`Remove ${t.title}`}
                      title="Remove from preparation list"
                      onClick={() => void onCancelTask(t.id)}
                    >
                      <X size={15} />
                    </button>
                  </div>
                </div>

                {/* Per-Video Quality / Format / Folder / Subtitle Controls when Ready */}
                {t.state === "ready" && (
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      gap: 10,
                      flexWrap: "wrap",
                      paddingTop: 8,
                      borderTop: "1px solid var(--border-line)",
                      marginLeft: 28,
                    }}
                  >
                    <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                      <select
                        className="select-control"
                        style={{ height: 30, fontSize: 13 }}
                        aria-label={`Type for ${t.title}`}
                        value={draft.outputKind}
                        onChange={(e) => {
                          const nextKind = e.target.value as OutputKind;
                          updateSingleDraft(t.id, {
                            outputKind: nextKind,
                            formatExt:
                              nextKind === "audio"
                                ? (AUDIO_FORMATS as readonly string[]).includes(draft.formatExt)
                                  ? draft.formatExt
                                  : "m4a"
                                : (VIDEO_FORMATS as readonly string[]).includes(draft.formatExt)
                                  ? draft.formatExt
                                  : "mp4",
                            manuallyOverridden: true,
                          });
                        }}
                      >
                        <option value="video">Video</option>
                        <option value="audio">Audio only</option>
                      </select>

                      {draft.outputKind === "video" && (
                        <select
                          className="select-control"
                          style={{ height: 30, fontSize: 13 }}
                          aria-label={`Quality for ${t.title}`}
                          value={
                            availableVideoOpts.some((o) => o.id === draft.preferredQuality) ||
                            draft.preferredQuality === "best"
                              ? draft.preferredQuality
                              : resolved?.resolvedQualityId ?? "best"
                          }
                          onChange={(e) =>
                            updateSingleDraft(t.id, {
                              preferredQuality: e.target.value,
                              manuallyOverridden: true,
                            })
                          }
                        >
                          {availableVideoOpts.length > 0 ? (
                            availableVideoOpts.map((opt) => {
                              const est =
                                opt.estimates_by_ext?.[draft.formatExt.toLowerCase()] ??
                                opt.estimate_bytes;
                              return (
                                <option key={opt.id} value={opt.id}>
                                  {opt.label}
                                  {est ? ` (~${formatBytes(est)})` : ""}
                                </option>
                              );
                            })
                          ) : (
                            <option value={draft.preferredQuality}>
                              {draft.preferredQuality === "best"
                                ? "Best available"
                                : heightToHumanLabel(
                                    Number.parseInt(draft.preferredQuality, 10) || 1080,
                                  )}
                            </option>
                          )}
                        </select>
                      )}

                      <select
                        className="select-control"
                        style={{ height: 30, fontSize: 13 }}
                        aria-label={`Format for ${t.title}`}
                        value={draft.formatExt}
                        onChange={(e) =>
                          updateSingleDraft(t.id, {
                            formatExt: e.target.value,
                            manuallyOverridden: true,
                          })
                        }
                      >
                        {(draft.outputKind === "audio" ? AUDIO_FORMATS : VIDEO_FORMATS).map(
                          (ext) => (
                            <option key={ext} value={ext}>
                              {ext.toUpperCase()}
                            </option>
                          ),
                        )}
                      </select>

                      {draft.outputKind === "video" && meta?.subtitles_available && (
                        <label
                          style={{
                            display: "inline-flex",
                            alignItems: "center",
                            gap: 5,
                            fontSize: 12,
                            cursor: "pointer",
                          }}
                        >
                          <input
                            type="checkbox"
                            checked={draft.saveSubtitles}
                            onChange={(e) =>
                              updateSingleDraft(t.id, {
                                saveSubtitles: e.target.checked,
                                manuallyOverridden: true,
                              })
                            }
                          />
                          Subtitles
                        </label>
                      )}
                    </div>

                    <button
                      type="button"
                      className="btn btn-sm btn-ghost"
                      onClick={async () => {
                        try {
                          const picked = await open({
                            directory: true,
                            multiple: false,
                            defaultPath: draft.saveDir || defaultSaveDir,
                            title: `Save folder for ${t.title}`,
                          });
                          if (typeof picked === "string" && picked.trim()) {
                            updateSingleDraft(t.id, {
                              saveDir: picked,
                              manuallyOverridden: true,
                            });
                          }
                        } catch {
                          // Cancelled
                        }
                      }}
                    >
                      <Folder size={13} />
                      {folderBaseName(draft.saveDir || defaultSaveDir)}
                    </button>
                  </div>
                )}

                {isExpanded && meta?.is_playlist && (
                  <div
                    style={{
                      borderTop: "1px solid var(--border-line)",
                      paddingTop: 8,
                      marginLeft: 28,
                      display: "flex",
                      flexDirection: "column",
                      gap: 6,
                      maxHeight: 200,
                      overflowY: "auto",
                    }}
                  >
                    {meta.entries.map((entry) => (
                      <div
                        key={`${t.id}-${entry.index}`}
                        style={{
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          gap: 10,
                          fontSize: 13,
                          opacity: entry.unavailable ? 0.55 : 1,
                        }}
                      >
                        <span
                          style={{
                            overflow: "hidden",
                            textOverflow: "ellipsis",
                            whiteSpace: "nowrap",
                          }}
                        >
                          {entry.index}. {entry.title}
                        </span>
                        <span className="text-caption tabular-nums" style={{ flexShrink: 0 }}>
                          {entry.unavailable
                            ? "Unavailable"
                            : entry.duration_secs
                              ? formatDuration(entry.duration_secs)
                              : ""}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            );
          })}
        </div>

        {/* Bottom Action Bar with Selected Count & Combined Approximate Size */}
        <div
          className="card"
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 14,
            flexWrap: "wrap",
          }}
        >
          <div>
            <div style={{ fontWeight: 600 }} className="tabular-nums">
              {selectedReadyTasks.length} {selectedReadyTasks.length === 1 ? "item" : "items"} selected
              {selectionStats.videoItemCount !== selectedReadyTasks.length
                ? ` (${selectionStats.videoItemCount} videos)`
                : ""}
            </div>
            <div className="text-caption tabular-nums">
              Combined approximate size:{" "}
              {selectedReadyTasks.length === 0
                ? "0 B"
                : selectionStats.knownBytes > 0
                  ? `~${formatBytes(selectionStats.knownBytes)}${
                      selectionStats.unknownCount > 0
                        ? ` (${selectionStats.unknownCount} size unknown)`
                        : ""
                    }`
                  : "Estimate unavailable"}
            </div>
          </div>

          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <button
              type="button"
              className="btn"
              disabled={selectedReadyTasks.length === 0 || submitBusy}
              onClick={() => void onStartItems(buildStartPayload(), false)}
            >
              Add {selectedReadyTasks.length} to queue
            </button>
            <button
              type="button"
              className="btn btn-primary"
              disabled={selectedReadyTasks.length === 0 || submitBusy}
              onClick={() => void onStartItems(buildStartPayload(), true)}
            >
              <Download size={16} strokeWidth={1.8} />
              Download {selectedReadyTasks.length} selected
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
