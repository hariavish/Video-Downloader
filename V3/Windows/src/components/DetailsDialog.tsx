import * as Dialog from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import type { TaskRecord } from "../types/domain";
import { formatBytes, friendlyQualityLabel, simpleStateLabel } from "../utils/format";

interface DetailsDialogProps {
  task: TaskRecord | null;
  onClose: () => void;
  onRetry?: (taskId: string) => void;
  onRepairTools?: () => void;
}

export function DetailsDialog({
  task,
  onClose,
  onRetry,
  onRepairTools,
}: DetailsDialogProps) {
  if (!task) return null;

  const missingTool =
    task.error_code === "missing_ytdlp" || task.error_code === "missing_ffmpeg";

  return (
    <Dialog.Root open={!!task} onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content">
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 12,
            }}
          >
            <Dialog.Title className="h-title" style={{ fontSize: 18 }}>
              Download details
            </Dialog.Title>
            <Dialog.Close asChild>
              <button type="button" className="btn btn-ghost btn-sm" aria-label="Close">
                <X size={16} strokeWidth={1.8} />
              </button>
            </Dialog.Close>
          </div>

          <div style={{ fontWeight: 600, wordBreak: "break-word" }}>{task.title}</div>

          {task.error_message && (
            <div className="banner banner-error" style={{ padding: 12 }}>
              <div>
                <div style={{ fontWeight: 600 }}>{task.error_message}</div>
                {task.error_details && (
                  <pre
                    style={{
                      margin: "8px 0 0",
                      fontSize: 12,
                      fontFamily: "var(--font-mono)",
                      whiteSpace: "pre-wrap",
                      wordBreak: "break-word",
                      maxHeight: 140,
                      overflowY: "auto",
                    }}
                  >
                    {task.error_details}
                  </pre>
                )}
              </div>
            </div>
          )}

          <dl
            style={{
              display: "grid",
              gridTemplateColumns: "130px 1fr",
              gap: "8px 12px",
              margin: 0,
              fontSize: 13,
            }}
          >
            <dt className="text-quiet">Status</dt>
            <dd style={{ margin: 0 }}>{simpleStateLabel(task.state)}</dd>

            <dt className="text-quiet">Format</dt>
            <dd style={{ margin: 0 }}>
              {friendlyQualityLabel(task.quality, task.output_kind, task.format_ext)}
            </dd>

            <dt className="text-quiet">Downloaded</dt>
            <dd style={{ margin: 0 }} className="tabular-nums">
              {formatBytes(task.downloaded_bytes)}
              {task.total_bytes ? ` of ${formatBytes(task.total_bytes)}` : ""}
            </dd>

            <dt className="text-quiet">Save folder</dt>
            <dd style={{ margin: 0, wordBreak: "break-all" }}>{task.save_dir}</dd>

            {task.final_path && (
              <>
                <dt className="text-quiet">Saved file</dt>
                <dd style={{ margin: 0, wordBreak: "break-all" }}>{task.final_path}</dd>
              </>
            )}

            <dt className="text-quiet">Link</dt>
            <dd style={{ margin: 0, wordBreak: "break-all" }}>{task.url}</dd>

            <dt className="text-quiet">Attempts</dt>
            <dd style={{ margin: 0 }} className="tabular-nums">
              {task.attempt_count}
            </dd>
          </dl>

          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
            {missingTool && onRepairTools && (
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => {
                  onRepairTools();
                  onClose();
                }}
              >
                Repair required tools
              </button>
            )}
            {task.state === "failed" && onRetry && (
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => {
                  onRetry(task.id);
                  onClose();
                }}
              >
                Try again
              </button>
            )}
            <Dialog.Close asChild>
              <button type="button" className="btn">
                Close
              </button>
            </Dialog.Close>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
