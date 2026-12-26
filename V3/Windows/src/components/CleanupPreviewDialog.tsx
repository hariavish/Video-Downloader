import * as Dialog from "@radix-ui/react-dialog";
import { AlertTriangle, Check, Layers, ShieldCheck, Trash2, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import type {
  CleanupPreview,
  CleanupPreviewItem,
  DuplicateMatchMode,
} from "../types/domain";
import { friendlyQualityLabel, simpleStateLabel } from "../utils/format";

interface CleanupPreviewDialogProps {
  preview: CleanupPreview | null;
  duplicateMode: DuplicateMatchMode;
  busy: boolean;
  onChangeDuplicateMode: (mode: DuplicateMatchMode) => void;
  onConfirmRemove: (
    taskIds: string[],
    kind: CleanupPreview["kind"],
    expectedStates: Record<string, string>,
  ) => Promise<void>;
  onClose: () => void;
}

export function CleanupPreviewDialog({
  preview,
  duplicateMode,
  busy,
  onChangeDuplicateMode,
  onConfirmRemove,
  onClose,
}: CleanupPreviewDialogProps) {
  // Maps task_id -> whether the user has selected it for removal
  const [removeChecked, setRemoveChecked] = useState<Record<string, boolean>>({});
  // For Remove Duplicates: allows user to override which task_id in a duplicate_group_key is retained
  const [keeperOverride, setKeeperOverride] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!preview) return;
    const initChecked: Record<string, boolean> = {};
    const initKeepers: Record<string, string> = {};
    for (const item of preview.items) {
      initChecked[item.task_id] = item.default_checked_for_removal;
      if (item.duplicate_group_key && item.retained_task_id) {
        initKeepers[item.duplicate_group_key] = item.retained_task_id;
      }
    }
    setRemoveChecked(initChecked);
    setKeeperOverride(initKeepers);
    setError(null);
  }, [preview]);

  const effectiveItems = useMemo(() => {
    if (!preview) return [];
    if (preview.kind !== "remove_duplicates") return preview.items;

    // Re-evaluate keeper overrides dynamically in the UI while protecting Completed items
    const byId = new Map(preview.items.map((i) => [i.task_id, i]));
    return preview.items.map((item) => {
      if (!item.duplicate_group_key) return item;
      const chosenId = keeperOverride[item.duplicate_group_key] ?? item.retained_task_id;
      const chosen = chosenId ? byId.get(chosenId) : undefined;
      if (!chosen) return item;
      const isKeeper = item.task_id === chosen.task_id || item.state === "completed";
      return {
        ...item,
        action: isKeeper ? ("keep" as const) : ("remove" as const),
        retained_task_id: chosen.task_id,
        retained_title: chosen.title,
        reason: isKeeper
          ? item.state === "completed"
            ? "Completed copy — protected and kept"
            : "Selected copy to retain"
          : `Duplicate of '${chosen.title}' (${chosen.output_kind} ${chosen.format_ext.toUpperCase()})`,
      };
    });
  }, [preview, keeperOverride]);

  const selectedRemoveIds = useMemo(() => {
    if (!preview) return [];
    return effectiveItems
      .filter((i) => !i.locked_keep && i.action === "remove" && removeChecked[i.task_id])
      .map((i) => i.task_id);
  }, [preview, effectiveItems, removeChecked]);

  if (!preview) return null;

  const isKeepFirst = preview.kind === "keep_first_only";
  const removableItems = effectiveItems.filter((i) => !i.locked_keep && i.action === "remove");
  const totalDisplayed = effectiveItems.length + preview.untouched_individual_count;
  const finalKeptCount = totalDisplayed - selectedRemoveIds.length;

  const handleChooseKeeper = (item: CleanupPreviewItem) => {
    if (!item.duplicate_group_key) return;
    const key = item.duplicate_group_key;
    const groupItems = effectiveItems.filter((x) => x.duplicate_group_key === key);
    // Do not switch keeper away if another copy in this group is completed & locked
    const hasCompleted = groupItems.some((x) => x.state === "completed");
    if (hasCompleted && item.state !== "completed") return;

    setKeeperOverride((prev) => ({ ...prev, [key]: item.task_id }));
    setRemoveChecked((prev) => {
      const next = { ...prev };
      for (const g of groupItems) {
        if (g.state === "completed") {
          next[g.task_id] = false;
        } else if (g.task_id === item.task_id) {
          next[g.task_id] = false;
        } else {
          next[g.task_id] = !g.is_active_or_paused;
        }
      }
      return next;
    });
  };

  const handleConfirm = async () => {
    setError(null);
    const expectedStates: Record<string, string> = {};
    for (const item of effectiveItems) {
      if (selectedRemoveIds.includes(item.task_id)) {
        expectedStates[item.task_id] = item.state;
      }
    }
    try {
      await onConfirmRemove(selectedRemoveIds, preview.kind, expectedStates);
    } catch (err) {
      setError(String(err));
    }
  };

  return (
    <Dialog.Root open={!!preview} onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content"
          style={{ width: "min(860px, 94vw)", maxWidth: 860, maxHeight: "88vh", display: "flex", flexDirection: "column", gap: 14 }}
        >
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
            <div>
              <Dialog.Title className="h-title" style={{ fontSize: 18 }}>
                {isKeepFirst ? "Keep First Video Only — Preview" : "Remove Duplicates — Preview"}
              </Dialog.Title>
              <div className="text-caption" style={{ marginTop: 4 }}>
                {isKeepFirst
                  ? `${preview.total_groups} playlists checked · Keeping ${finalKeptCount} (${preview.untouched_individual_count} individual videos untouched) · Removing ${selectedRemoveIds.length}`
                  : `${preview.total_groups} duplicate groups found · Keeping ${finalKeptCount} · Removing ${selectedRemoveIds.length}`}
              </div>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="btn btn-ghost btn-sm" aria-label="Close">
                <X size={16} />
              </button>
            </Dialog.Close>
          </div>

          {!isKeepFirst && (
            <div style={{ display: "flex", alignItems: "center", gap: 10, flexWrap: "wrap" }}>
              <span className="text-caption" style={{ fontWeight: 600 }}>Match rule:</span>
              <select
                className="select-control"
                aria-label="Duplicate matching mode"
                value={duplicateMode}
                onChange={(e) => onChangeDuplicateMode(e.target.value as DuplicateMatchMode)}
              >
                <option value="format_and_output_kind">Same media, type (Video/Audio) & format (MP3 ≠ MP4)</option>
                <option value="format_quality_and_kind">Same media, type, format & quality</option>
                <option value="output_kind_only">Same media & type (ignore format)</option>
              </select>
            </div>
          )}

          {preview.warnings.length > 0 && (
            <div className="banner banner-warning" style={{ padding: "10px 14px" }}>
              <AlertTriangle size={16} style={{ flexShrink: 0, marginTop: 2 }} />
              <div style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 13 }}>
                {preview.warnings.map((w, idx) => (
                  <div key={idx}>{w}</div>
                ))}
              </div>
            </div>
          )}

          {preview.items.length === 0 ? (
            <div className="card" style={{ padding: 24, textAlign: "center" }}>
              <Layers size={22} style={{ color: "var(--text-quiet)", marginBottom: 8 }} />
              <div style={{ fontWeight: 600 }}>
                {isKeepFirst ? "No multi-video playlists in queue" : "No duplicate items found"}
              </div>
              <div className="text-caption" style={{ marginTop: 4 }}>
                {isKeepFirst
                  ? "Individually added videos and single-entry playlists remain untouched."
                  : "All queued items have unique links or distinct formats (such as MP3 vs MP4)."}
              </div>
            </div>
          ) : (
            <>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => {
                      const next: Record<string, boolean> = {};
                      for (const i of removableItems) {
                        next[i.task_id] = true;
                      }
                      setRemoveChecked(next);
                    }}
                  >
                    Select all removable ({removableItems.length})
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => {
                      const next: Record<string, boolean> = {};
                      for (const i of removableItems) {
                        next[i.task_id] = !i.is_active_or_paused;
                      }
                      setRemoveChecked(next);
                    }}
                  >
                    Skip active/paused
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => setRemoveChecked({})}
                  >
                    Uncheck all
                  </button>
                </div>

                <span className="text-caption" style={{ display: "flex", alignItems: "center", gap: 5 }}>
                  <ShieldCheck size={14} style={{ color: "var(--success)" }} />
                  Recoverable for 30 days · Completed files untouched
                </span>
              </div>

              <div
                style={{
                  flex: 1,
                  minHeight: 160,
                  maxHeight: 380,
                  overflowY: "auto",
                  border: "1px solid var(--border-line)",
                  borderRadius: 10,
                  padding: 8,
                  display: "flex",
                  flexDirection: "column",
                  gap: 6,
                  background: "var(--bg-sunken)",
                }}
              >
                {effectiveItems.map((item) => {
                  const isKeep = item.action === "keep" || item.locked_keep;
                  const checked = !isKeep && !!removeChecked[item.task_id];
                  const canSwapKeeper =
                    !isKeepFirst &&
                    item.duplicate_group_key &&
                    !isKeep &&
                    !effectiveItems.some(
                      (x) =>
                        x.duplicate_group_key === item.duplicate_group_key &&
                        x.state === "completed",
                    );

                  return (
                    <div
                      key={item.task_id}
                      className="card"
                      style={{
                        padding: "10px 12px",
                        display: "flex",
                        alignItems: "center",
                        gap: 10,
                        borderColor: checked ? "var(--error)" : isKeep ? "var(--success)" : undefined,
                      }}
                    >
                      <input
                        type="checkbox"
                        disabled={isKeep}
                        checked={checked}
                        aria-label={`Remove ${item.title}`}
                        onChange={(e) =>
                          setRemoveChecked((prev) => ({
                            ...prev,
                            [item.task_id]: e.target.checked,
                          }))
                        }
                      />

                      <div style={{ minWidth: 0, flex: 1 }}>
                        <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                          {item.playlist_index !== null && (
                            <span className="pill tabular-nums">#{item.playlist_index}</span>
                          )}
                          {item.playlist_title && (
                            <span className="pill">{item.playlist_title}</span>
                          )}
                          <span style={{ fontWeight: 600, wordBreak: "break-word" }}>
                            {item.title}
                          </span>
                          <span className={`pill ${isKeep ? "pill-success" : checked ? "pill-error" : ""}`}>
                            {isKeep ? "Keep" : checked ? "Remove" : "Excluded"}
                          </span>
                          <span className="pill">{simpleStateLabel(item.state)}</span>
                        </div>
                        <div className="text-caption" style={{ marginTop: 3 }}>
                          {friendlyQualityLabel(item.quality, item.output_kind, item.format_ext)} · {item.reason}
                        </div>
                      </div>

                      {canSwapKeeper && (
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => handleChooseKeeper(item)}
                        >
                          <Check size={14} />
                          Keep this copy
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
            </>
          )}

          {error && (
            <div style={{ color: "var(--error)", fontSize: 13 }} role="alert">
              {error}
            </div>
          )}

          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
            <button type="button" className="btn" onClick={onClose}>
              Cancel
            </button>
            <button
              type="button"
              className="btn btn-danger"
              disabled={busy || selectedRemoveIds.length === 0}
              onClick={() => void handleConfirm()}
            >
              <Trash2 size={15} />
              {busy
                ? "Applying..."
                : `Remove ${selectedRemoveIds.length} ${selectedRemoveIds.length === 1 ? "entry" : "entries"}`}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
