import { RotateCcw, X } from "lucide-react";
import type { RemovedBatchSummary } from "../types/domain";
import { modKeyLabel } from "../utils/platform";

interface UndoBarProps {
  batch: RemovedBatchSummary | null;
  busy: boolean;
  onUndo: (batchId: string) => Promise<void>;
  onDismiss: (batchId: string) => void;
}

export function UndoBar({ batch, busy, onUndo, onDismiss }: UndoBarProps) {
  if (!batch) return null;

  return (
    <div
      role="status"
      style={{
        display: "flex",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 12,
        padding: "10px 16px",
        borderRadius: 10,
        background: "var(--bg-surface)",
        border: "1px solid var(--accent)",
        boxShadow: "0 4px 16px rgba(0, 0, 0, 0.08)",
      }}
    >
      <div style={{ display: "flex", alignItems: "center", gap: 10, minWidth: 0 }}>
        <span className="pill pill-accent tabular-nums">{batch.item_count} removed</span>
        <span style={{ fontWeight: 500, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
          {batch.description} — kept for 30 days
        </span>
      </div>

      <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
        <button
          type="button"
          className="btn btn-sm btn-primary"
          disabled={busy}
          onClick={() => void onUndo(batch.id)}
        >
          <RotateCcw size={14} />
          {busy ? "Restoring..." : `Undo (${modKeyLabel}+Z)`}
        </button>
        <button
          type="button"
          className="btn btn-sm btn-ghost"
          aria-label="Dismiss undo notice"
          onClick={() => onDismiss(batch.id)}
        >
          <X size={14} />
        </button>
      </div>
    </div>
  );
}
