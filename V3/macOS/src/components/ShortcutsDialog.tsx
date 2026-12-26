import * as Dialog from "@radix-ui/react-dialog";
import { Keyboard, X } from "lucide-react";
import { modKeyLabel } from "../utils/platform";

interface ShortcutsDialogProps {
  open: boolean;
  onClose: () => void;
}

const SHORTCUTS: Array<[string, string]> = [
  [`${modKeyLabel} + V`, "Paste link(s) on Home and start checking automatically"],
  ["Enter", "Submit link(s) in the URL box"],
  [`${modKeyLabel} + N`, "Switch to Home and focus URL input"],
  [`${modKeyLabel} + Z`, "Undo last queue removal batch (even after restart)"],
  [`${modKeyLabel} + F`, "Focus search box in Downloads or History"],
  [`${modKeyLabel} + A`, "Select all items in active list (outside text fields)"],
  ["Delete", "Remove selected queue entries (recoverable 30 days)"],
  ["Space", "Pause or resume the selected active/paused download"],
  ["Escape", "Close dialogs or clear current list selection"],
];

export function ShortcutsDialog({ open, onClose }: ShortcutsDialogProps) {
  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content" style={{ maxWidth: 520, display: "flex", flexDirection: "column", gap: 14 }}>
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
            <Dialog.Title className="h-title" style={{ fontSize: 18, display: "flex", alignItems: "center", gap: 8 }}>
              <Keyboard size={18} />
              Keyboard Shortcuts
            </Dialog.Title>
            <Dialog.Close asChild>
              <button type="button" className="btn btn-ghost btn-sm" aria-label="Close">
                <X size={16} />
              </button>
            </Dialog.Close>
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            {SHORTCUTS.map(([keys, desc]) => (
              <div
                key={keys}
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 12,
                  paddingBottom: 6,
                  borderBottom: "1px solid var(--border-line)",
                }}
              >
                <span style={{ fontSize: 13 }}>{desc}</span>
                <kbd
                  style={{
                    fontFamily: "var(--font-mono)",
                    fontSize: 12,
                    padding: "2px 8px",
                    borderRadius: 6,
                    background: "var(--bg-sunken)",
                    border: "1px solid var(--border-line)",
                    whiteSpace: "nowrap",
                  }}
                >
                  {keys}
                </kbd>
              </div>
            ))}
          </div>

          <div style={{ display: "flex", justifyContent: "flex-end" }}>
            <button type="button" className="btn" onClick={onClose}>
              Close
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
