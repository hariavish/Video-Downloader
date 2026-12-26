import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ArrowLeft,
  ClipboardPaste,
  Download,
  FileAudio,
  FileVideo,
  Folder,
  FolderOpen,
  HardDrive,
  Link2,
  Loader2,
  RotateCcw,
  Trash2,
  Wrench,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api/commands";
import { Banner } from "../components/Banner";
import { BatchPrepView } from "../components/BatchPrepView";
import { DetailsDialog } from "../components/DetailsDialog";
import {
  type DbRecoveryStatus,
  type DiskSpaceInfo,
  type ExistingUrlMatch,
  type OutputKind,
  type PlaylistGroupRecord,
  type SimpleSettings,
  type StartReadyItem,
  type TaskRecord,
  type ToolsEventPayload,
  parseLinkMetadata,
} from "../types/domain";
import {
  folderBaseName,
  formatBytes,
  formatDuration,
  friendlyQualityLabel,
  parseInputUrls,
} from "../utils/format";
import { modKeyLabel } from "../utils/platform";

const VIDEO_FORMATS = ["mp4", "mkv", "webm"] as const;
const AUDIO_FORMATS = ["m4a", "mp3", "opus", "flac", "wav"] as const;

interface HomePageProps {
  tasks: TaskRecord[];
  playlistGroups: Record<string, PlaylistGroupRecord>;
  lastExpansion: { sourceTaskId: string; entryIds: string[] } | null;
  onClearExpansion: () => void;
  settings: SimpleSettings;
  toolsState: ToolsEventPayload | null;
  dbRecoveryStatus: DbRecoveryStatus | null;
  slowTaskWarnings: Record<string, { elapsed_secs: number; message: string }>;
  pendingDropUrls: string[] | null;
  pendingDropError: string | null;
  onClearPendingDrop: () => void;
  onNavigateDownloads: () => void;
  onNavigateHistory: () => void;
  onOpenKeepFirst: () => Promise<void>;
  onOpenRemoveDuplicates: () => Promise<void>;
  onRefresh: () => Promise<void>;
  onUpdateSettings: (next: SimpleSettings) => Promise<void>;
}

export function HomePage({
  tasks,
  playlistGroups,
  lastExpansion,
  onClearExpansion,
  settings,
  toolsState,
  dbRecoveryStatus,
  slowTaskWarnings,
  pendingDropUrls,
  pendingDropError,
  onClearPendingDrop,
  onNavigateDownloads,
  onNavigateHistory,
  onOpenKeepFirst,
  onOpenRemoveDuplicates,
  onRefresh,
  onUpdateSettings,
}: HomePageProps) {
  const [rawInput, setRawInput] = useState("");
  const [outputKind, setOutputKind] = useState<OutputKind>(settings.default_output_kind);
  const [quality, setQuality] = useState<string>(settings.default_quality);
  const [formatExt, setFormatExt] = useState<string>(
    settings.default_output_kind === "audio" ? "m4a" : "mp4",
  );
  const [saveDir, setSaveDir] = useState<string>(settings.default_save_dir);
  const [saveSubtitles, setSaveSubtitles] = useState(false);
  const [singleVideoOnly, setSingleVideoOnly] = useState<boolean>(false);

  const [submitBusy, setSubmitBusy] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [duplicateWarning, setDuplicateWarning] = useState<{
    urls: string[];
    matches: ExistingUrlMatch[];
  } | null>(null);
  const [repairBusy, setRepairBusy] = useState(false);
  const [clipboardOffer, setClipboardOffer] = useState<string | null>(null);
  const [dismissedClip, setDismissedClip] = useState<string | null>(null);
  const [diskSpace, setDiskSpace] = useState<DiskSpaceInfo | null>(null);
  const [detailsTask, setDetailsTask] = useState<TaskRecord | null>(null);
  const [activeBatchIds, setActiveBatchIds] = useState<string[]>([]);
  const [isMultiBatch, setIsMultiBatch] = useState(false);
  const [checkStartTime, setCheckStartTime] = useState<number | null>(null);
  const [nowMs, setNowMs] = useState<number>(Date.now());

  const tasksRef = useRef(tasks);
  tasksRef.current = tasks;

  useEffect(() => {
    setSaveDir((prev) => prev || settings.default_save_dir);
  }, [settings.default_save_dir]);

  // Swap expanded playlist container ID in place with its individual entry IDs
  useEffect(() => {
    if (!lastExpansion) return;
    setActiveBatchIds((prev) => {
      const idx = prev.indexOf(lastExpansion.sourceTaskId);
      let next: string[];
      if (idx !== -1) {
        next = [
          ...prev.slice(0, idx),
          ...lastExpansion.entryIds,
          ...prev.slice(idx + 1),
        ];
      } else {
        const merged = new Set([...prev, ...lastExpansion.entryIds]);
        next = Array.from(merged);
      }
      if (next.length > 0) {
        setIsMultiBatch(true);
      }
      return next;
    });
    onClearExpansion();
  }, [lastExpansion, onClearExpansion]);

  useEffect(() => {
    api
      .getDiskSpace(saveDir || settings.default_save_dir)
      .then(setDiskSpace)
      .catch(() => {});
  }, [saveDir, settings.default_save_dir]);

  const handleSubmit = useCallback(
    async (explicitInput?: string | string[], bypassDuplicatePrompt = false) => {
      const urls = Array.isArray(explicitInput)
        ? explicitInput.map((u) => u.trim()).filter(Boolean)
        : parseInputUrls(explicitInput !== undefined ? explicitInput : rawInput);

      if (urls.length === 0) {
        setSubmitError("Paste a video or playlist link first.");
        return;
      }

      if (!bypassDuplicatePrompt) {
        const matches = await api
          .checkExistingUrlDuplicates(urls, outputKind)
          .catch(() => []);
        if (matches.length > 0) {
          setDuplicateWarning({ urls, matches });
          return;
        }
      }

      setDuplicateWarning(null);
      setSubmitBusy(true);
      setSubmitError(null);
      try {
        const autoStart = urls.length === 1 && !settings.ask_quality_each_time;
        const inserted = await api.submitLinks({
          urls,
          output_kind: outputKind,
          quality,
          format_ext: formatExt,
          save_dir: saveDir || settings.default_save_dir,
          save_subtitles: saveSubtitles,
          auto_start: autoStart,
        });
        setRawInput("");
        setClipboardOffer(null);
        setSingleVideoOnly(false);
        setCheckStartTime(Date.now());
        setActiveBatchIds((prev) => {
          const activePrev = prev.filter((id) =>
            tasksRef.current.some(
              (t) =>
                t.id === id &&
                ["waiting_to_check", "checking", "ready", "failed"].includes(t.state),
            ),
          );
          const merged = [...activePrev, ...inserted.map((t) => t.id)];
          if (merged.length > 1 || urls.length > 1) {
            setIsMultiBatch(true);
          }
          return merged;
        });
        await onRefresh();
      } catch (err) {
        setSubmitError(String(err));
      } finally {
        setSubmitBusy(false);
      }
    },
    [
      rawInput,
      settings.ask_quality_each_time,
      settings.default_save_dir,
      outputKind,
      quality,
      formatExt,
      saveDir,
      saveSubtitles,
      onRefresh,
    ],
  );

  // Process URLs dropped onto the Grabber window immediately
  useEffect(() => {
    if (pendingDropUrls && pendingDropUrls.length > 0) {
      const urls = pendingDropUrls;
      onClearPendingDrop();
      void handleSubmit(urls);
    } else if (pendingDropError) {
      setSubmitError(pendingDropError);
      onClearPendingDrop();
    }
  }, [pendingDropUrls, pendingDropError, onClearPendingDrop, handleSubmit]);

  // Offer clipboard link when enabled and window gains focus
  useEffect(() => {
    if (!settings.offer_clipboard_links) {
      setClipboardOffer(null);
      return;
    }
    const checkClip = () => {
      api
        .readClipboardLink()
        .then((url) => {
          if (url && url !== dismissedClip && !rawInput.includes(url)) {
            setClipboardOffer(url);
          } else {
            setClipboardOffer(null);
          }
        })
        .catch(() => {});
    };
    checkClip();
    window.addEventListener("focus", checkClip);
    return () => window.removeEventListener("focus", checkClip);
  }, [settings.offer_clipboard_links, dismissedClip, rawInput]);

  // Global Ctrl+V anywhere on Home automatically pastes & analyzes valid URLs
  useEffect(() => {
    const onPaste = (e: ClipboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "TEXTAREA" ||
          target.tagName === "INPUT" ||
          target.tagName === "SELECT")
      ) {
        return;
      }
      const text = e.clipboardData?.getData("text")?.trim();
      if (!text) return;
      const urls = parseInputUrls(text);
      if (urls.length > 0 && urls.every((u) => /^https?:\/\//i.test(u))) {
        e.preventDefault();
        void handleSubmit(urls);
      } else {
        setRawInput((prev) => (prev ? `${prev}\n${text}` : text));
      }
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [handleSubmit]);

  const batchTasks = useMemo(() => {
    const prepStates = ["waiting_to_check", "checking", "ready", "failed"];
    if (activeBatchIds.length > 0) {
      return tasks.filter(
        (t) => activeBatchIds.includes(t.id) && prepStates.includes(t.state),
      );
    }
    return tasks.filter(
      (t) =>
        t.state === "waiting_to_check" ||
        t.state === "checking" ||
        t.state === "ready",
    );
  }, [tasks, activeBatchIds]);

  const anyChecking = batchTasks.some(
    (t) => t.state === "waiting_to_check" || t.state === "checking",
  );

  useEffect(() => {
    if (!anyChecking) return;
    if (!checkStartTime) {
      setCheckStartTime(Date.now());
    }
    const timer = window.setInterval(() => setNowMs(Date.now()), 500);
    return () => window.clearInterval(timer);
  }, [anyChecking, checkStartTime]);

  const interruptedTasks = useMemo(
    () =>
      tasks.filter(
        (t) => t.state === "paused" && t.error_code === "interrupted",
      ),
    [tasks],
  );

  const activeBackgroundDownloads = useMemo(
    () =>
      tasks.filter((t) =>
        ["queued", "downloading", "processing", "retrying"].includes(t.state),
      ),
    [tasks],
  );

  const recentCompleted = useMemo(
    () =>
      [...tasks]
        .filter((t) => t.state === "completed")
        .sort((a, b) => (b.completed_at ?? b.updated_at) - (a.completed_at ?? a.updated_at))
        .slice(0, 3),
    [tasks],
  );

  const ts = toolsState?.status ?? null;
  const toolsInstalling = !!toolsState?.installing || repairBusy;
  const missingTools =
    ts !== null && (!ts.ytdlp_present || !ts.ffmpeg_present || !ts.ffprobe_present);

  // Automatic paste button: reads clipboard (1 or multiple URLs) and starts link analysis immediately
  const handlePasteClick = async () => {
    setSubmitError(null);
    try {
      const nativeUrls = await api.readClipboardLinks();
      if (nativeUrls.length > 0) {
        setClipboardOffer(null);
        await handleSubmit(nativeUrls);
        return;
      }
      const clipText = (await navigator.clipboard.readText()).trim();
      if (!clipText) {
        setSubmitError("Your clipboard does not contain any text.");
        return;
      }
      const urls = parseInputUrls(clipText);
      if (urls.length > 0 && urls.every((u) => /^https?:\/\//i.test(u))) {
        await handleSubmit(urls);
      } else {
        setRawInput(clipText);
        setSubmitError("Only http:// and https:// links are allowed.");
      }
    } catch {
      setSubmitError(`Could not read the clipboard. Press ${modKeyLabel}+V inside the box.`);
    }
  };

  const handlePickFolder = async () => {
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        defaultPath: saveDir || settings.default_save_dir,
        title: "Choose download folder",
      });
      if (typeof picked === "string" && picked.trim()) {
        setSaveDir(picked);
        await onUpdateSettings({ ...settings, default_save_dir: picked });
      }
    } catch {
      // Dialog cancelled
    }
  };

  const handleRepairTools = async () => {
    setRepairBusy(true);
    setSubmitError(null);
    try {
      await api.installOrRepairTools();
      await onRefresh();
    } catch (err) {
      setSubmitError(`Could not install download tools: ${String(err)}`);
    } finally {
      setRepairBusy(false);
    }
  };

  const singleTask = batchTasks.length === 1 && !isMultiBatch ? batchTasks[0] : null;
  const singleMeta = singleTask ? parseLinkMetadata(singleTask.metadata_json) : null;
  const showSingleDetails =
    singleTask !== null &&
    (!singleMeta?.is_playlist || singleVideoOnly) &&
    ["waiting_to_check", "checking", "ready", "failed"].includes(singleTask.state);
  const showBatchChecking =
    batchTasks.length > 1 ||
    (isMultiBatch && batchTasks.length > 0) ||
    (singleTask !== null && !!singleMeta?.is_playlist && !singleVideoOnly);

  if (showSingleDetails && singleTask) {
    const rawOptions =
      singleMeta?.quality_options.filter((q) => q.output_kind === outputKind) ?? [];
    const fallbackOptions =
      outputKind === "audio"
        ? [
            {
              id: "best",
              label: "Best audio quality",
              height: null,
              output_kind: "audio" as OutputKind,
              estimate_bytes: null,
              format_ext: formatExt,
              estimates_by_ext: {} as Record<string, number>,
            },
          ]
        : [
            {
              id: "best",
              label: "Best available",
              height: null,
              output_kind: "video" as OutputKind,
              estimate_bytes: null,
              format_ext: formatExt,
              estimates_by_ext: {} as Record<string, number>,
            },
          ];

    const displayedOptions = rawOptions.length > 0 ? rawOptions : fallbackOptions;

    // Resolve whether user's preferred quality is available; never silently downgrade in selection UI
    const requestedHeight =
      outputKind === "video" && quality !== "best"
        ? Number.parseInt(quality.replace(/\D/g, ""), 10) || null
        : null;
    const availHeights = singleMeta?.available_heights ?? [];
    const requestedQualityUnavailable =
      outputKind === "video" &&
      requestedHeight !== null &&
      availHeights.length > 0 &&
      !availHeights.includes(requestedHeight);

    const selectedOption =
      outputKind === "audio"
        ? displayedOptions[0]
        : displayedOptions.find((o) => o.id === quality) ??
          (requestedQualityUnavailable ? undefined : displayedOptions[0]);

    const estBytesForFormat = (opt: (typeof displayedOptions)[number] | undefined): number | null => {
      if (!opt) return null;
      const mapped = opt.estimates_by_ext?.[formatExt.toLowerCase()];
      return mapped ?? opt.estimate_bytes ?? null;
    };

    const estBytes = estBytesForFormat(selectedOption);
    const lowDiskSpace =
      diskSpace?.supported && estBytes !== null && estBytes > diskSpace.free_bytes;

    const elapsedSec = checkStartTime
      ? Math.max(0, Math.floor((nowMs - checkStartTime) / 1000))
      : 0;
    const slowWarn = slowTaskWarnings[singleTask.id];

    const startSingle = async (goToDownloads: boolean) => {
      if (!selectedOption) {
        setSubmitError(
          `${quality} is not available for this video. Select an available quality below or Best available.`,
        );
        return;
      }
      setSubmitBusy(true);
      setSubmitError(null);
      try {
        await api.startReadyTasks([
          {
            task_id: singleTask.id,
            output_kind: outputKind,
            quality: selectedOption.id,
            format_ext: formatExt,
            save_dir: saveDir || settings.default_save_dir,
            save_subtitles: outputKind === "video" ? saveSubtitles : false,
            single_video_only: singleVideoOnly,
          },
        ]);
        setActiveBatchIds([]);
        await onRefresh();
        if (goToDownloads) {
          onNavigateDownloads();
        }
      } catch (err) {
        setSubmitError(String(err));
      } finally {
        setSubmitBusy(false);
      }
    };

    const cancelSingle = async () => {
      if (["checking", "waiting_to_check", "ready"].includes(singleTask.state)) {
        await api.cancelTask(singleTask.id).catch(() => {});
      }
      setActiveBatchIds([]);
      await onRefresh();
    };

    const unavailableList = singleMeta?.unavailable_qualities ?? [];

    return (
      <div className="page-scroll">
        <div className="page-container">
          <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
            <button type="button" className="btn btn-ghost" onClick={cancelSingle}>
              <ArrowLeft size={18} strokeWidth={1.8} />
              Back
            </button>
            <h1 className="h-title">Choose how to save it</h1>
          </div>

          {toolsInstalling && (
            <Banner
              tone="info"
              icon={<Loader2 size={18} className="spin" />}
              title="Setting up download tools..."
              description="Grabber is installing verified yt-dlp and FFmpeg tools in the background."
            />
          )}

          {submitError && (
            <Banner
              tone="error"
              icon={<AlertTriangle size={18} />}
              title="Could not start download"
              description={submitError}
            />
          )}

          {requestedQualityUnavailable && (
            <Banner
              tone="warning"
              icon={<AlertTriangle size={18} />}
              title={`${quality} is not available for this video`}
              description="Grabber will not silently downgrade your choice. Pick one of the available qualities below or choose Best available."
            />
          )}

          {lowDiskSpace && diskSpace && (
            <Banner
              tone="warning"
              icon={<HardDrive size={18} />}
              title="Not enough space on this drive"
              description={`Estimated size is ${formatBytes(estBytes)}, while ${formatBytes(diskSpace.free_bytes)} is free.`}
              actions={
                <button type="button" className="btn btn-sm" onClick={handlePickFolder}>
                  Change folder
                </button>
              }
            />
          )}

          {(singleTask.state === "waiting_to_check" || singleTask.state === "checking") && (
            <div className="card-lg" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                <div style={{ display: "flex", alignItems: "center", gap: 10, fontWeight: 600 }}>
                  <Loader2 size={18} className="spin" />
                  {slowWarn || elapsedSec >= 15
                    ? "Taking longer than usual to get video information..."
                    : "Getting video information..."}
                </div>
                <span className="text-caption tabular-nums">
                  0:{String(elapsedSec).padStart(2, "0")} elapsed
                </span>
              </div>
              <div className="text-caption" style={{ wordBreak: "break-all" }}>
                {singleTask.url}
              </div>
              <div>
                <button type="button" className="btn" onClick={cancelSingle}>
                  Cancel check
                </button>
              </div>
            </div>
          )}

          {singleTask.state === "failed" && (
            <Banner
              tone="error"
              icon={<AlertTriangle size={18} />}
              title="Could not get video details"
              description={singleTask.error_message ?? "This link could not be checked."}
              actions={
                <>
                  {(singleTask.error_code === "missing_ytdlp" ||
                    singleTask.error_code === "missing_ffmpeg") && (
                    <button
                      type="button"
                      className="btn btn-sm btn-primary"
                      disabled={toolsInstalling}
                      onClick={() => void handleRepairTools()}
                    >
                      Repair tools
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => api.retryTask(singleTask.id).then(onRefresh)}
                  >
                    Try again
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm btn-ghost"
                    onClick={() => setDetailsTask(singleTask)}
                  >
                    Details
                  </button>
                  <button type="button" className="btn btn-sm" onClick={cancelSingle}>
                    Back
                  </button>
                </>
              }
            />
          )}

          {singleTask.state === "ready" && (
            <div className="card-lg" style={{ display: "flex", flexDirection: "column", gap: 20 }}>
              <div style={{ display: "flex", gap: 16, alignItems: "center" }}>
                <div
                  className="media-thumb"
                  style={{ width: 132, height: 74, borderRadius: 8 }}
                >
                  {singleTask.thumbnail_url ? (
                    <img src={singleTask.thumbnail_url} alt="" />
                  ) : (
                    <FileVideo size={26} strokeWidth={1.6} />
                  )}
                </div>
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div style={{ fontSize: 17, fontWeight: 600, wordBreak: "break-word" }}>
                    {singleTask.title}
                  </div>
                  <div className="text-caption" style={{ marginTop: 4 }}>
                    {[
                      singleTask.uploader,
                      singleTask.duration_secs ? formatDuration(singleTask.duration_secs) : null,
                    ]
                      .filter(Boolean)
                      .join(" · ") || singleTask.canonical_url}
                  </div>
                  <div style={{ display: "flex", gap: 8, marginTop: 8, flexWrap: "wrap" }}>
                    <span className="pill pill-accent">
                      {outputKind === "audio" ? "Audio" : "Video"}
                    </span>
                    <span className="pill">{formatExt.toUpperCase()}</span>
                    {singleMeta?.subtitles_available && (
                      <span className="pill pill-success">Subtitles available</span>
                    )}
                  </div>
                </div>
              </div>

              {singleMeta?.is_combined_video_playlist && (
                <div
                  className="card"
                  style={{
                    padding: "10px 14px",
                    background: "var(--bg-sunken)",
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 12,
                    flexWrap: "wrap",
                  }}
                >
                  <span style={{ fontSize: 13 }}>
                    This link points to a video inside a playlist.
                  </span>
                  <div style={{ display: "flex", gap: 8 }}>
                    <button
                      type="button"
                      className={`btn btn-sm ${singleVideoOnly ? "btn-primary" : ""}`}
                      onClick={() => setSingleVideoOnly(true)}
                    >
                      Save just this video
                    </button>
                    <button
                      type="button"
                      className={`btn btn-sm ${!singleVideoOnly ? "btn-primary" : ""}`}
                      onClick={() => setSingleVideoOnly(false)}
                    >
                      Show whole playlist
                    </button>
                  </div>
                </div>
              )}

              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  flexWrap: "wrap",
                  gap: 12,
                }}
              >
                <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
                  <span style={{ fontWeight: 500 }}>What to save</span>
                  <div className="segmented" role="group" aria-label="Output kind">
                    <button
                      type="button"
                      className={`segmented-btn ${outputKind === "video" ? "active" : ""}`}
                      onClick={() => {
                        setOutputKind("video");
                        setQuality("best");
                        setFormatExt("mp4");
                      }}
                    >
                      Video
                    </button>
                    <button
                      type="button"
                      className={`segmented-btn ${outputKind === "audio" ? "active" : ""}`}
                      onClick={() => {
                        setOutputKind("audio");
                        setQuality("best");
                        setFormatExt("m4a");
                      }}
                    >
                      Audio only
                    </button>
                  </div>
                </div>

                <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <label htmlFor="detail-format-select" style={{ fontWeight: 500 }}>
                    Format
                  </label>
                  <select
                    id="detail-format-select"
                    className="select-control"
                    value={formatExt}
                    onChange={(e) => setFormatExt(e.target.value)}
                  >
                    {(outputKind === "audio" ? AUDIO_FORMATS : VIDEO_FORMATS).map((ext) => (
                      <option key={ext} value={ext}>
                        {ext.toUpperCase()}
                      </option>
                    ))}
                  </select>
                </div>
              </div>

              <div>
                <div style={{ fontWeight: 500, marginBottom: 8 }}>
                  {outputKind === "audio" ? "Audio quality & estimated size" : "Available video qualities"}
                </div>
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: 8,
                    maxHeight: 280,
                    overflowY: "auto",
                  }}
                >
                  {displayedOptions.map((opt) => {
                    const checked = selectedOption?.id === opt.id;
                    const optEst = estBytesForFormat(opt);
                    return (
                      <label
                        key={`${opt.output_kind}-${opt.id}`}
                        style={{
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          padding: "10px 14px",
                          borderRadius: 8,
                          border: `1px solid ${checked ? "var(--accent)" : "var(--border-line)"}`,
                          background: checked ? "var(--accent-tint)" : "var(--bg-surface)",
                          cursor: "pointer",
                        }}
                      >
                        <span style={{ display: "flex", alignItems: "center", gap: 10 }}>
                          <input
                            type="radio"
                            name="quality-opt"
                            checked={checked}
                            onChange={() => setQuality(opt.id)}
                          />
                          <span style={{ fontWeight: 500 }}>{opt.label}</span>
                        </span>
                        <span className="text-caption tabular-nums">
                          {formatBytes(optEst)}
                        </span>
                      </label>
                    );
                  })}
                </div>

                {outputKind === "video" && unavailableList.length > 0 && (
                  <div className="text-caption" style={{ marginTop: 8 }}>
                    Unavailable for this video: {unavailableList.join(", ")}
                  </div>
                )}

                {settings.ui_mode === "advanced" &&
                  singleMeta?.detailed_formats &&
                  singleMeta.detailed_formats.length > 0 && (
                    <details style={{ marginTop: 12 }}>
                      <summary style={{ cursor: "pointer", fontSize: 13, fontWeight: 500 }}>
                        Technical format details ({singleMeta.detailed_formats.length} streams)
                      </summary>
                      <div
                        style={{
                          marginTop: 8,
                          maxHeight: 200,
                          overflowY: "auto",
                          border: "1px solid var(--border-line)",
                          borderRadius: 8,
                          fontSize: 12,
                        }}
                      >
                        <table style={{ width: "100%", borderCollapse: "collapse" }}>
                          <thead>
                            <tr style={{ background: "var(--bg-sunken)", textAlign: "left" }}>
                              <th style={{ padding: "6px 8px" }}>ID</th>
                              <th style={{ padding: "6px 8px" }}>Container</th>
                              <th style={{ padding: "6px 8px" }}>Resolution</th>
                              <th style={{ padding: "6px 8px" }}>FPS</th>
                              <th style={{ padding: "6px 8px" }}>Video</th>
                              <th style={{ padding: "6px 8px" }}>Audio</th>
                              <th style={{ padding: "6px 8px" }}>HDR</th>
                              <th style={{ padding: "6px 8px" }}>Bitrate</th>
                              <th style={{ padding: "6px 8px" }}>Est. Size</th>
                            </tr>
                          </thead>
                          <tbody>
                            {singleMeta.detailed_formats.map((f) => (
                              <tr key={f.format_id} style={{ borderTop: "1px solid var(--border-line)" }}>
                                <td style={{ padding: "5px 8px", fontFamily: "var(--font-mono)" }}>{f.format_id}</td>
                                <td style={{ padding: "5px 8px" }}>{f.ext.toUpperCase()}</td>
                                <td style={{ padding: "5px 8px" }}>{f.resolution}</td>
                                <td style={{ padding: "5px 8px" }}>{f.fps ? Math.round(f.fps) : "—"}</td>
                                <td style={{ padding: "5px 8px" }}>{f.vcodec}</td>
                                <td style={{ padding: "5px 8px" }}>{f.acodec}</td>
                                <td style={{ padding: "5px 8px" }}>{f.hdr ?? "SDR"}</td>
                                <td style={{ padding: "5px 8px" }}>{f.tbr_kbps ? `${Math.round(f.tbr_kbps)} kbps` : "—"}</td>
                                <td style={{ padding: "5px 8px" }}>{formatBytes(f.filesize_bytes)}</td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    </details>
                  )}
              </div>

              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 12,
                  flexWrap: "wrap",
                  paddingTop: 8,
                  borderTop: "1px solid var(--border-line)",
                }}
              >
                <div>
                  <div style={{ fontWeight: 500 }}>
                    Save to: {folderBaseName(saveDir || settings.default_save_dir)}
                  </div>
                  <div className="text-caption tabular-nums">
                    {saveDir || settings.default_save_dir}
                    {diskSpace?.supported
                      ? ` · Free space: ${formatBytes(diskSpace.free_bytes)}`
                      : ""}
                  </div>
                </div>
                <button type="button" className="btn" onClick={handlePickFolder}>
                  <Folder size={16} strokeWidth={1.8} />
                  Change folder
                </button>
              </div>

              {outputKind === "video" && (
                <label style={{ display: "flex", alignItems: "center", gap: 10, cursor: "pointer" }}>
                  <input
                    type="checkbox"
                    checked={saveSubtitles}
                    disabled={!singleMeta?.subtitles_available}
                    onChange={(e) => setSaveSubtitles(e.target.checked)}
                  />
                  <span>
                    {singleMeta?.subtitles_available
                      ? "Save subtitles (available for this video)"
                      : "Subtitles (not listed for this video)"}
                  </span>
                </label>
              )}

              <div style={{ display: "flex", justifyContent: "flex-end", gap: 10 }}>
                <button
                  type="button"
                  className="btn"
                  disabled={submitBusy || !!lowDiskSpace || !selectedOption}
                  onClick={() => void startSingle(false)}
                >
                  Add to queue
                </button>
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={submitBusy || !!lowDiskSpace || !selectedOption}
                  onClick={() => void startSingle(true)}
                >
                  <Download size={16} strokeWidth={1.8} />
                  Download
                </button>
              </div>
            </div>
          )}
        </div>

        <DetailsDialog
          task={detailsTask}
          onClose={() => setDetailsTask(null)}
          onRetry={(id) => api.retryTask(id).then(onRefresh)}
          onRepairTools={() => void handleRepairTools()}
        />
      </div>
    );
  }

  if (showBatchChecking) {
    const checkingTasks = batchTasks.filter(
      (t) => t.state === "checking" || t.state === "waiting_to_check",
    );

    const handleStopChecking = async () => {
      for (const t of checkingTasks) {
        await api.cancelTask(t.id).catch(() => {});
      }
      await onRefresh();
    };

    const handleStartItems = async (items: StartReadyItem[], goToDownloads: boolean) => {
      if (items.length === 0) return;
      setSubmitBusy(true);
      setSubmitError(null);
      try {
        await api.startReadyTasks(items);
        const startedSet = new Set(items.map((i) => i.task_id));
        setActiveBatchIds((prev) => {
          const remaining = prev.filter((id) => !startedSet.has(id));
          if (remaining.length === 0) {
            setIsMultiBatch(false);
          }
          return remaining;
        });
        await onRefresh();
        if (goToDownloads) {
          onNavigateDownloads();
        }
      } catch (err) {
        setSubmitError(String(err));
      } finally {
        setSubmitBusy(false);
      }
    };

    const handleCancelSingle = async (taskId: string) => {
      await api.cancelTask(taskId).catch(() => {});
      setActiveBatchIds((prev) => {
        const remaining = prev.filter((id) => id !== taskId);
        if (remaining.length === 0) setIsMultiBatch(false);
        return remaining;
      });
      await onRefresh();
    };

    const handleCancelMany = async (taskIds: string[]) => {
      for (const id of taskIds) {
        await api.cancelTask(id).catch(() => {});
      }
      const removedSet = new Set(taskIds);
      setActiveBatchIds((prev) => {
        const remaining = prev.filter((id) => !removedSet.has(id));
        if (remaining.length === 0) setIsMultiBatch(false);
        return remaining;
      });
      await onRefresh();
    };

    return (
      <>
        <BatchPrepView
          batchTasks={batchTasks}
          playlistGroups={playlistGroups}
          defaultOutputKind={outputKind}
          defaultPreferredQuality={quality}
          defaultFormatExt={formatExt}
          defaultSaveDir={saveDir || settings.default_save_dir}
          slowTaskWarnings={slowTaskWarnings}
          checkStartTime={checkStartTime}
          nowMs={nowMs}
          submitBusy={submitBusy}
          submitError={submitError}
          onStartItems={handleStartItems}
          onRetryTask={async (id) => {
            await api.retryTask(id);
            await onRefresh();
          }}
          onCancelTask={handleCancelSingle}
          onCancelMany={handleCancelMany}
          onStopChecking={handleStopChecking}
          onBack={async () => {
            setActiveBatchIds([]);
            setIsMultiBatch(false);
            await onRefresh();
          }}
          onInspectDetails={setDetailsTask}
          onAddMoreUrls={(urls) => handleSubmit(urls)}
          onOpenKeepFirst={onOpenKeepFirst}
          onOpenRemoveDuplicates={onOpenRemoveDuplicates}
        />

        {duplicateWarning && (
          <div style={{ padding: "0 32px 16px", maxWidth: 1000, margin: "0 auto", width: "100%" }}>
            <Banner
              tone="warning"
              icon={<AlertTriangle size={18} />}
              title={`${duplicateWarning.matches.length} ${
                duplicateWarning.matches.length === 1 ? "link already exists" : "links already exist"
              } in queue or history`}
              description={`Example: '${duplicateWarning.matches[0].existing_title}' (${duplicateWarning.matches[0].output_kind} ${duplicateWarning.matches[0].format_ext.toUpperCase()})`}
              actions={
                <>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => {
                      const existingUrls = new Set(duplicateWarning.matches.map((m) => m.url));
                      const remaining = duplicateWarning.urls.filter((u) => !existingUrls.has(u));
                      setDuplicateWarning(null);
                      if (remaining.length > 0) {
                        void handleSubmit(remaining, true);
                      }
                    }}
                  >
                    Skip existing
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm btn-primary"
                    onClick={() => void handleSubmit(duplicateWarning.urls, true)}
                  >
                    Download again
                  </button>
                </>
              }
            />
          </div>
        )}

        <DetailsDialog
          task={detailsTask}
          onClose={() => setDetailsTask(null)}
          onRetry={(id) => api.retryTask(id).then(onRefresh)}
          onRepairTools={() => void handleRepairTools()}
        />
      </>
    );
  }

  return (
    <div className="page-scroll">
      <div className="page-container">
        {dbRecoveryStatus && dbRecoveryStatus.kind !== "healthy" && (
          <Banner
            tone="warning"
            icon={<AlertTriangle size={18} />}
            title="Saved queue was recovered safely"
            description="A previous database issue was repaired from backup before opening."
          />
        )}

        {interruptedTasks.length > 0 && (
          <Banner
            tone="info"
            icon={<RotateCcw size={18} />}
            title={`${interruptedTasks.length} ${
              interruptedTasks.length === 1 ? "download was" : "downloads were"
            } interrupted`}
            description="Partial download data was kept safely and can be resumed."
            actions={
              <>
                <button type="button" className="btn btn-sm" onClick={onNavigateDownloads}>
                  Review
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  onClick={() => api.removeInterruptedTasks().then(onRefresh)}
                >
                  <Trash2 size={14} />
                  Remove
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  onClick={async () => {
                    await api.resumeAllTasks();
                    await onRefresh();
                    onNavigateDownloads();
                  }}
                >
                  Resume all
                </button>
              </>
            }
          />
        )}

        {toolsInstalling && (
          <Banner
            tone="info"
            icon={<Loader2 size={18} className="spin" />}
            title="Setting up download tools..."
            description="Installing verified yt-dlp and FFmpeg components so YouTube and media links work automatically."
          />
        )}

        {!toolsInstalling && missingTools && (
          <Banner
            tone="warning"
            icon={<Wrench size={18} />}
            title="A required download tool is missing"
            description={
              toolsState?.error ??
              "Website video links need Grabber's verified yt-dlp and FFmpeg tools."
            }
            actions={
              <button
                type="button"
                className="btn btn-sm btn-primary"
                disabled={toolsInstalling}
                onClick={() => void handleRepairTools()}
              >
                Repair tools
              </button>
            }
          />
        )}

        {duplicateWarning && (
          <Banner
            tone="warning"
            icon={<AlertTriangle size={18} />}
            title={`${duplicateWarning.matches.length} ${
              duplicateWarning.matches.length === 1 ? "link already exists" : "links already exist"
            } in queue or history`}
            description={`Matching entry: '${duplicateWarning.matches[0].existing_title}' (${duplicateWarning.matches[0].output_kind} ${duplicateWarning.matches[0].format_ext.toUpperCase()})`}
            actions={
              <>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => setDuplicateWarning(null)}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    const existingUrls = new Set(duplicateWarning.matches.map((m) => m.url));
                    const remaining = duplicateWarning.urls.filter((u) => !existingUrls.has(u));
                    setDuplicateWarning(null);
                    if (remaining.length > 0) {
                      void handleSubmit(remaining, true);
                    }
                  }}
                >
                  Skip duplicates
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  onClick={() => void handleSubmit(duplicateWarning.urls, true)}
                >
                  Download again
                </button>
              </>
            }
          />
        )}

        {clipboardOffer && (
          <Banner
            tone="info"
            icon={<Link2 size={18} />}
            title="Link found in your clipboard"
            description={clipboardOffer}
            actions={
              <>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    setDismissedClip(clipboardOffer);
                    setClipboardOffer(null);
                  }}
                >
                  Ignore
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  onClick={() => {
                    const url = clipboardOffer;
                    setClipboardOffer(null);
                    void handleSubmit([url]);
                  }}
                >
                  Use this link
                </button>
              </>
            }
          />
        )}

        {activeBackgroundDownloads.length > 0 && (
          <Banner
            tone="info"
            icon={<Download size={18} />}
            title={`${activeBackgroundDownloads.length} active ${
              activeBackgroundDownloads.length === 1 ? "download" : "downloads"
            } in queue`}
            actions={
              <button type="button" className="btn btn-sm" onClick={onNavigateDownloads}>
                View Downloads
              </button>
            }
          />
        )}

        <div style={{ marginTop: 4 }}>
          <h1 className="h-display">Paste a link to save it</h1>
          <p className="text-quiet" style={{ marginTop: 8, marginBottom: 0 }}>
            Paste, press {modKeyLabel}+V, or drag a link from your browser to check it right away.
          </p>
        </div>

        <div className="card-lg" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
          <div className="paste-box-wrap">
            <textarea
              className="textarea-paste"
              aria-label="Paste video or playlist links"
              placeholder={`Paste links here (${modKeyLabel}+V) or drag from browser...`}
              value={rawInput}
              onChange={(e) => {
                setRawInput(e.target.value);
                if (submitError) setSubmitError(null);
              }}
              onPaste={(e) => {
                const text = e.clipboardData?.getData("text")?.trim();
                if (!text) return;
                const urls = parseInputUrls(text);
                if (urls.length > 0 && urls.every((u) => /^https?:\/\//i.test(u))) {
                  e.preventDefault();
                  void handleSubmit(urls);
                }
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void handleSubmit();
                }
              }}
            />
            <button
              type="button"
              className="btn btn-lg"
              disabled={submitBusy}
              onClick={() => void handlePasteClick()}
              title="Paste from clipboard and analyze immediately"
            >
              <ClipboardPaste size={18} strokeWidth={1.8} />
              Paste
            </button>
            <button
              type="button"
              className="btn btn-primary btn-lg"
              disabled={submitBusy || !rawInput.trim()}
              onClick={() => void handleSubmit()}
            >
              {settings.ask_quality_each_time ? "Continue" : "Download"}
            </button>
          </div>

          {submitError && (
            <div style={{ color: "var(--error)", fontSize: 13 }} role="alert">
              {submitError}
            </div>
          )}

          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              flexWrap: "wrap",
              gap: 12,
            }}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 10, flexWrap: "wrap" }}>
              <div className="segmented" role="group" aria-label="Download type">
                <button
                  type="button"
                  className={`segmented-btn ${outputKind === "video" ? "active" : ""}`}
                  onClick={() => {
                    setOutputKind("video");
                    setQuality(settings.default_quality || "best");
                    setFormatExt("mp4");
                  }}
                >
                  Video
                </button>
                <button
                  type="button"
                  className={`segmented-btn ${outputKind === "audio" ? "active" : ""}`}
                  onClick={() => {
                    setOutputKind("audio");
                    setQuality("best");
                    setFormatExt("m4a");
                  }}
                >
                  Audio only
                </button>
              </div>

              {outputKind === "video" && (
                <select
                  className="select-control"
                  aria-label="Quality"
                  value={quality}
                  onChange={(e) => setQuality(e.target.value)}
                >
                  <option value="best">Quality: Best available</option>
                  <option value="4320p">Quality: 4320p (8K)</option>
                  <option value="2160p">Quality: 2160p (4K)</option>
                  <option value="1440p">Quality: 1440p (2K)</option>
                  <option value="1080p">Quality: 1080p</option>
                  <option value="720p">Quality: 720p</option>
                  <option value="480p">Quality: 480p</option>
                  <option value="360p">Quality: 360p</option>
                  <option value="240p">Quality: 240p</option>
                  <option value="144p">Quality: 144p</option>
                </select>
              )}

              <select
                className="select-control"
                aria-label="File format"
                value={formatExt}
                onChange={(e) => setFormatExt(e.target.value)}
              >
                {(outputKind === "audio" ? AUDIO_FORMATS : VIDEO_FORMATS).map((ext) => (
                  <option key={ext} value={ext}>
                    Format: {ext.toUpperCase()}
                  </option>
                ))}
              </select>
            </div>

            <button type="button" className="btn btn-subtle" onClick={handlePickFolder}>
              <Folder size={16} strokeWidth={1.8} />
              Save to: {folderBaseName(saveDir || settings.default_save_dir)}
            </button>
          </div>
        </div>

        <section>
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              marginBottom: 12,
            }}
          >
            <h2 style={{ margin: 0, fontSize: 16, fontWeight: 600 }}>Recent</h2>
            {recentCompleted.length > 0 && (
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                onClick={onNavigateHistory}
              >
                See all
              </button>
            )}
          </div>

          {recentCompleted.length === 0 ? (
            <div className="card text-quiet" style={{ fontSize: 14 }}>
              Your finished downloads will appear here for quick access.
            </div>
          ) : (
            <div style={{ display: "flex", flexDirection: "column", gap: "var(--row-gap)" }}>
              {recentCompleted.map((item) => (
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
                    <div
                      style={{
                        fontWeight: 500,
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      }}
                    >
                      {item.title}
                    </div>
                    <div className="text-caption tabular-nums">
                      {friendlyQualityLabel(item.quality, item.output_kind, item.format_ext)} ·{" "}
                      {formatBytes(item.total_bytes)}
                      {item.file_missing ? " · File moved or deleted" : ""}
                    </div>
                  </div>
                  <div style={{ display: "flex", gap: 8, flexShrink: 0 }}>
                    {!item.file_missing && (
                      <>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => api.openTaskFile(item.id).catch((e) => setSubmitError(String(e)))}
                        >
                          Open
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() =>
                            api.showTaskInFolder(item.id).catch((e) => setSubmitError(String(e)))
                          }
                        >
                          <FolderOpen size={14} />
                          {navigator.userAgent.includes("Mac") ? "Show in Finder" : "Show in folder"}
                        </button>
                      </>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
