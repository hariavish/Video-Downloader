import * as Dialog from "@radix-ui/react-dialog";
import { open } from "@tauri-apps/plugin-dialog";
import { CheckCircle2, FolderSearch, ShieldCheck, X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api } from "../api/commands";
import type { V2ImportPreview, V2ImportResult } from "../types/domain";
import { isMacOs } from "../utils/platform";
import { Banner } from "./Banner";

interface V2ImportDialogProps {
  openDialog: boolean;
  onClose: () => void;
  onImported: () => Promise<void>;
}

export function V2ImportDialog({
  openDialog,
  onClose,
  onImported,
}: V2ImportDialogProps) {
  const [customDir, setCustomDir] = useState("");
  const [preview, setPreview] = useState<V2ImportPreview | null>(null);
  const [importSettings, setImportSettings] = useState(true);
  const [importHistory, setImportHistory] = useState(true);
  const [importQueue, setImportQueue] = useState(true);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<V2ImportResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadPreview = useCallback(async (dirOverride?: string) => {
    setError(null);
    try {
      const p = await api.previewV2Import(dirOverride || undefined);
      setPreview(p);
    } catch (err) {
      setError(String(err));
    }
  }, []);

  useEffect(() => {
    if (openDialog) {
      setResult(null);
      void loadPreview(customDir);
    }
  }, [openDialog, customDir, loadPreview]);

  const handleImport = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await api.executeV2Import({
        v2_dir: customDir.trim() || undefined,
        import_settings: importSettings,
        import_history: importHistory,
        import_queue: importQueue,
      });
      setResult(res);
      await onImported();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog.Root open={openDialog} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content" style={{ maxWidth: 620, display: "flex", flexDirection: "column", gap: 14 }}>
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
            <Dialog.Title className="h-title" style={{ fontSize: 18 }}>
              Import from Grabber V2 (Optional)
            </Dialog.Title>
            <Dialog.Close asChild>
              <button type="button" className="btn btn-ghost btn-sm" aria-label="Close">
                <X size={16} />
              </button>
            </Dialog.Close>
          </div>

          <Banner
            tone="info"
            icon={<ShieldCheck size={16} />}
            title="Read-only & non-destructive migration"
            description="V2 files remain untouched, V2 executables and raw passwords are never copied, and Grabber V3 creates a SQLite backup before importing."
          />

          <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
            <input
              type="text"
              className="input-text"
              style={{ flex: 1, fontSize: 12 }}
              value={customDir || preview?.v2_dir || ""}
              placeholder={
                isMacOs
                  ? "~/Library/Application Support/GrabberDownloader"
                  : "%APPDATA%\\GrabberDownloader"
              }
              onChange={(e) => setCustomDir(e.target.value)}
            />
            <button
              type="button"
              className="btn btn-sm"
              onClick={async () => {
                const picked = await open({
                  directory: true,
                  multiple: false,
                  title: "Select Grabber V2 data folder",
                });
                if (typeof picked === "string" && picked.trim()) {
                  setCustomDir(picked);
                }
              }}
            >
              <FolderSearch size={14} />
              Browse
            </button>
          </div>

          {preview && !preview.v2_dir_found && (
            <div className="card" style={{ padding: 14 }}>
              <div style={{ fontWeight: 600 }}>No Grabber V2 data found in this folder</div>
              <div className="text-caption" style={{ marginTop: 4 }}>
                Checked path: {preview.v2_dir}
              </div>
            </div>
          )}

          {preview && preview.v2_dir_found && !result && (
            <div className="card" style={{ padding: 14, display: "flex", flexDirection: "column", gap: 10 }}>
              <div className="text-caption">
                Found in <strong>{preview.v2_dir}</strong>
                {preview.detected_save_dir ? ` · V2 folder: ${preview.detected_save_dir}` : ""}
              </div>

              <label style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <input
                  type="checkbox"
                  disabled={!preview.settings_found}
                  checked={importSettings && preview.settings_found}
                  onChange={(e) => setImportSettings(e.target.checked)}
                />
                <span>
                  Import preferences ({preview.settings_found ? "settings.json found" : "none"})
                </span>
              </label>

              <label style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <input
                  type="checkbox"
                  disabled={preview.history_importable_count === 0}
                  checked={importHistory && preview.history_importable_count > 0}
                  onChange={(e) => setImportHistory(e.target.checked)}
                />
                <span>
                  Import completed history ({preview.history_importable_count} items)
                </span>
              </label>

              <label style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <input
                  type="checkbox"
                  disabled={preview.queue_importable_count === 0}
                  checked={importQueue && preview.queue_importable_count > 0}
                  onChange={(e) => setImportQueue(e.target.checked)}
                />
                <span>
                  Import queued/paused items cleanly as Paused ({preview.queue_importable_count} items)
                </span>
              </label>

              <div className="text-caption">
                Skipped automatically: {preview.skipped_duplicates_count} duplicates in V3 ·{" "}
                {preview.skipped_invalid_count} invalid URLs
              </div>

              {preview.sample_titles.length > 0 && (
                <div className="text-caption">
                  Sample items: {preview.sample_titles.join(" · ")}
                </div>
              )}
            </div>
          )}

          {result && (
            <Banner
              tone="success"
              icon={<CheckCircle2 size={16} />}
              title="V2 import finished safely"
              description={`Imported settings: ${result.settings_imported ? "yes" : "no"} · History: ${result.history_imported} · Queue: ${result.queue_imported} · Pre-import backup saved at ${result.backup_path}`}
            />
          )}

          {error && (
            <div style={{ color: "var(--error)", fontSize: 13 }} role="alert">
              {error}
            </div>
          )}

          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
            <button type="button" className="btn" onClick={onClose}>
              {result ? "Done" : "Cancel"}
            </button>
            {!result && (
              <button
                type="button"
                className="btn btn-primary"
                disabled={
                  busy ||
                  !preview?.v2_dir_found ||
                  (!importSettings && !importHistory && !importQueue)
                }
                onClick={() => void handleImport()}
              >
                {busy ? "Importing..." : "Back up V3 & import selected"}
              </button>
            )}
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
