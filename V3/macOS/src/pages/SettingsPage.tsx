import { open } from "@tauri-apps/plugin-dialog";
import { ArchiveRestore, Check, Folder, Keyboard, Wrench } from "lucide-react";
import { useState } from "react";
import { api } from "../api/commands";
import { AdvancedSettingsPanel } from "../components/AdvancedSettingsPanel";
import { SettingRow, ToggleSwitch } from "../components/SettingRow";
import { V2ImportDialog } from "../components/V2ImportDialog";
import type { SimpleSettings, ToolsEventPayload } from "../types/domain";
import { isMacOs } from "../utils/platform";

interface SettingsPageProps {
  settings: SimpleSettings;
  toolsState: ToolsEventPayload | null;
  onUpdateSettings: (next: SimpleSettings) => Promise<void>;
  onRefresh: () => Promise<void>;
  onOpenShortcuts: () => void;
}

const ACCENTS: Array<{
  id: SimpleSettings["accent_color"];
  label: string;
  swatch: string;
}> = [
  { id: "blue", label: "Blue", swatch: "#3451C7" },
  { id: "teal", label: "Teal", swatch: "#0E6B64" },
  { id: "plum", label: "Plum", swatch: "#7A3996" },
  { id: "graphite", label: "Graphite", swatch: "#3B4252" },
];

export function SettingsPage({
  settings,
  toolsState,
  onUpdateSettings,
  onRefresh,
  onOpenShortcuts,
}: SettingsPageProps) {
  const [savedNotice, setSavedNotice] = useState(false);
  const [repairBusy, setRepairBusy] = useState(false);
  const [toolError, setToolError] = useState<string | null>(null);
  const [v2ImportOpen, setV2ImportOpen] = useState(false);

  const update = async (patch: Partial<SimpleSettings>) => {
    setToolError(null);
    try {
      await onUpdateSettings({ ...settings, ...patch });
      setSavedNotice(true);
      window.setTimeout(() => setSavedNotice(false), 1600);
    } catch (err) {
      setToolError(`Failed saving settings: ${String(err)}`);
    }
  };

  const handleChooseFolder = async () => {
    const picked = await open({
      directory: true,
      multiple: false,
      defaultPath: settings.default_save_dir,
      title: "Choose default download folder",
    });
    if (typeof picked === "string" && picked.trim()) {
      await update({ default_save_dir: picked });
    }
  };

  const handleRepairTools = async () => {
    setRepairBusy(true);
    setToolError(null);
    try {
      await api.installOrRepairTools();
      await onRefresh();
    } catch (err) {
      setToolError(String(err));
    } finally {
      setRepairBusy(false);
    }
  };

  const st = toolsState?.status ?? null;
  const toolsReady =
    st !== null && st.ytdlp_present && st.ffmpeg_present && st.ffprobe_present;
  const installing = !!toolsState?.installing || repairBusy;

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
          <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
            <h1 className="h-title">Settings</h1>
            {savedNotice && (
              <span className="pill pill-success">
                <Check size={13} />
                Saved
              </span>
            )}
          </div>

          <div className="segmented" role="group" aria-label="Interface mode">
            <button
              type="button"
              className={`segmented-btn ${settings.ui_mode === "simple" ? "active" : ""}`}
              onClick={() => void update({ ui_mode: "simple" })}
            >
              Simple
            </button>
            <button
              type="button"
              className={`segmented-btn ${settings.ui_mode === "advanced" ? "active" : ""}`}
              onClick={() => void update({ ui_mode: "advanced" })}
            >
              Advanced
            </button>
          </div>
        </div>

        {settings.ui_mode === "advanced" && (
          <AdvancedSettingsPanel
            simple={settings}
            toolsState={toolsState}
            onUpdateSimple={update}
            onRefreshAll={onRefresh}
          />
        )}

        <section className="card-lg">
          <h2 style={{ margin: "0 0 8px", fontSize: 16, fontWeight: 600 }}>Downloads</h2>

          <SettingRow
            label="Save files to"
            description={settings.default_save_dir}
            control={
              <button type="button" className="btn" onClick={() => void handleChooseFolder()}>
                <Folder size={16} strokeWidth={1.8} />
                Change
              </button>
            }
          />

          <SettingRow
            label="Default download type"
            description="Used when you paste a new link on Home."
            control={
              <div className="segmented" role="group" aria-label="Default download type">
                <button
                  type="button"
                  className={`segmented-btn ${settings.default_output_kind === "video" ? "active" : ""}`}
                  onClick={() => void update({ default_output_kind: "video" })}
                >
                  Video
                </button>
                <button
                  type="button"
                  className={`segmented-btn ${settings.default_output_kind === "audio" ? "active" : ""}`}
                  onClick={() => void update({ default_output_kind: "audio" })}
                >
                  Audio only
                </button>
              </div>
            }
          />

          <SettingRow
            label="Default video quality"
            control={
              <select
                className="select-control"
                aria-label="Default video quality"
                value={settings.default_quality}
                onChange={(e) => void update({ default_quality: e.target.value })}
              >
                <option value="best">Best available</option>
                <option value="4320p">4320p (8K)</option>
                <option value="2160p">2160p (4K / UHD)</option>
                <option value="1440p">1440p (2K / QHD)</option>
                <option value="1080p">1080p (Full HD)</option>
                <option value="720p">720p (HD)</option>
                <option value="480p">480p</option>
                <option value="360p">360p</option>
                <option value="240p">240p</option>
                <option value="144p">144p</option>
              </select>
            }
          />

          <SettingRow
            label="Ask me about quality each time"
            description="Show the quality, format, and file size chooser before downloading single videos."
            control={
              <ToggleSwitch
                checked={settings.ask_quality_each_time}
                onCheckedChange={(v) => void update({ ask_quality_each_time: v })}
                ariaLabel="Ask me about quality each time"
              />
            }
          />

          <div style={{ borderBottom: "none" }}>
            <SettingRow
              label="Offer links I copy"
              description="Show a prompt on Home when your clipboard contains a web link."
              control={
                <ToggleSwitch
                  checked={settings.offer_clipboard_links}
                  onCheckedChange={(v) => void update({ offer_clipboard_links: v })}
                  ariaLabel="Offer links I copy"
                />
              }
            />
          </div>
        </section>

        <section className="card-lg">
          <h2 style={{ margin: "0 0 8px", fontSize: 16, fontWeight: 600 }}>
            Notifications and window
          </h2>

          <SettingRow
            label="Tell me when downloads finish"
            description="Show a desktop notification when a download completes."
            control={
              <ToggleSwitch
                checked={settings.notify_on_complete}
                onCheckedChange={(v) => void update({ notify_on_complete: v })}
                ariaLabel="Tell me when downloads finish"
              />
            }
          />

          <SettingRow
            label="Tell me when downloads fail"
            control={
              <ToggleSwitch
                checked={settings.notify_on_failure ?? true}
                onCheckedChange={(v) => void update({ notify_on_failure: v })}
                ariaLabel="Tell me when downloads fail"
              />
            }
          />

          <SettingRow
            label="Tell me when entire queue finishes"
            control={
              <ToggleSwitch
                checked={settings.notify_on_queue_complete ?? true}
                onCheckedChange={(v) => void update({ notify_on_queue_complete: v })}
                ariaLabel="Tell me when queue finishes"
              />
            }
          />

          <SettingRow
            label="When I close the window"
            description={
              isMacOs
                ? "Choose whether closing hides Grabber to the macOS menu bar or exits."
                : "Choose whether closing hides Grabber to the system tray or exits."
            }
            control={
              <select
                className="select-control"
                aria-label="When I close the window"
                value={settings.close_behavior}
                onChange={(e) =>
                  void update({
                    close_behavior: e.target.value as SimpleSettings["close_behavior"],
                  })
                }
              >
                <option value="tray">
                  {isMacOs ? "Keep downloading in menu bar" : "Keep downloading in the tray"}
                </option>
                <option value="exit">Close Grabber</option>
              </select>
            }
          />

          <SettingRow
            label={isMacOs ? "Hide to menu bar on minimize" : "Minimize to system tray"}
            description={
              isMacOs
                ? "Keep Grabber accessible from the macOS menu bar when minimizing."
                : "Hide taskbar button when minimizing the window."
            }
            control={
              <ToggleSwitch
                checked={!!settings.minimize_to_tray}
                onCheckedChange={(v) => void update({ minimize_to_tray: v })}
                ariaLabel="Minimize to tray or menu bar"
              />
            }
          />

          <SettingRow
            label={isMacOs ? "Start Grabber hidden in menu bar" : "Start Grabber minimized to tray"}
            control={
              <ToggleSwitch
                checked={!!settings.start_minimized_to_tray}
                onCheckedChange={(v) => void update({ start_minimized_to_tray: v })}
                ariaLabel="Start hidden"
              />
            }
          />

          <div style={{ borderBottom: "none" }}>
            <SettingRow
              label={isMacOs ? "Launch when macOS starts" : "Launch at login"}
              description={
                isMacOs
                  ? "Adds or removes only Grabber V3 from your per-user macOS LaunchAgents."
                  : "Adds or removes only Grabber V3 from your Startup apps list."
              }
              control={
                <ToggleSwitch
                  checked={!!settings.launch_at_startup}
                  onCheckedChange={(v) => void update({ launch_at_startup: v })}
                  ariaLabel="Launch when system starts"
                />
              }
            />
          </div>
        </section>

        <section className="card-lg">
          <h2 style={{ margin: "0 0 8px", fontSize: 16, fontWeight: 600 }}>Appearance</h2>

          <SettingRow
            label="Theme"
            control={
              <div className="segmented" role="group" aria-label="Theme">
                {(
                  [
                    ["system", isMacOs ? "Match macOS" : "Match system"],
                    ["light", "Light"],
                    ["dark", "Dark"],
                  ] as const
                ).map(([val, label]) => (
                  <button
                    key={val}
                    type="button"
                    className={`segmented-btn ${settings.theme === val ? "active" : ""}`}
                    onClick={() => void update({ theme: val })}
                  >
                    {label}
                  </button>
                ))}
              </div>
            }
          />

          <SettingRow
            label="Accent colour"
            control={
              <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }} role="group" aria-label="Accent colour">
                {ACCENTS.map((acc) => {
                  const active = settings.accent_color === acc.id;
                  return (
                    <button
                      key={acc.id}
                      type="button"
                      className={`btn btn-sm ${active ? "btn-primary" : ""}`}
                      onClick={() => void update({ accent_color: acc.id })}
                    >
                      <span
                        style={{
                          width: 12,
                          height: 12,
                          borderRadius: "50%",
                          background: acc.swatch,
                          border: "1px solid rgba(255,255,255,0.4)",
                        }}
                      />
                      {acc.label}
                    </button>
                  );
                })}
              </div>
            }
          />

          <SettingRow
            label="List size"
            control={
              <div className="segmented" role="group" aria-label="List size">
                <button
                  type="button"
                  className={`segmented-btn ${settings.list_density === "comfortable" ? "active" : ""}`}
                  onClick={() => void update({ list_density: "comfortable" })}
                >
                  Comfortable
                </button>
                <button
                  type="button"
                  className={`segmented-btn ${settings.list_density === "compact" ? "active" : ""}`}
                  onClick={() => void update({ list_density: "compact" })}
                >
                  Compact
                </button>
              </div>
            }
          />

          <SettingRow
            label="Reduce movement"
            description="Turns off transitions and animated progress sweeps."
            control={
              <div className="segmented" role="group" aria-label="Reduce movement">
                {(
                  [
                    ["system", isMacOs ? "Match macOS" : "Match system"],
                    ["on", "On"],
                    ["off", "Off"],
                  ] as const
                ).map(([val, label]) => (
                  <button
                    key={val}
                    type="button"
                    className={`segmented-btn ${settings.reduce_motion === val ? "active" : ""}`}
                    onClick={() => void update({ reduce_motion: val })}
                  >
                    {label}
                  </button>
                ))}
              </div>
            }
          />
        </section>

        <section className="card">
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 12,
            }}
          >
            <div>
              <div style={{ fontWeight: 600 }}>Download tools</div>
              <div className="text-caption" style={{ marginTop: 2 }}>
                {installing
                  ? "Installing or verifying required download tools..."
                  : toolsReady
                    ? "All required tools are installed and ready."
                    : `Missing: ${[
                        st && !st.ytdlp_present ? "yt-dlp" : null,
                        st && !st.ffmpeg_present ? "FFmpeg" : null,
                        st && !st.ffprobe_present ? "FFprobe" : null,
                      ]
                        .filter(Boolean)
                        .join(", ") || "tools"}`}
              </div>
              {(toolError || toolsState?.error) && (
                <div style={{ color: "var(--error)", fontSize: 12, marginTop: 4 }}>
                  {toolError ?? toolsState?.error}
                </div>
              )}
            </div>
            <button
              type="button"
              className={`btn ${!toolsReady ? "btn-primary" : ""}`}
              disabled={installing}
              onClick={() => void handleRepairTools()}
            >
              <Wrench size={15} />
              {installing ? "Installing..." : toolsReady ? "Check & repair" : "Repair tools"}
            </button>
          </div>
        </section>

        <section className="card">
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 12,
              flexWrap: "wrap",
            }}
          >
            <div>
              <div style={{ fontWeight: 600 }}>Migrate from Grabber V2 & Shortcuts</div>
              <div className="text-caption" style={{ marginTop: 2 }}>
                Optionally preview and import V2 settings/history read-only, or view keyboard shortcuts.
              </div>
            </div>
            <div style={{ display: "flex", gap: 8 }}>
              <button type="button" className="btn" onClick={onOpenShortcuts}>
                <Keyboard size={15} />
                Shortcuts
              </button>
              <button type="button" className="btn" onClick={() => setV2ImportOpen(true)}>
                <ArchiveRestore size={15} />
                Import V2 data...
              </button>
            </div>
          </div>
        </section>
      </div>

      <V2ImportDialog
        openDialog={v2ImportOpen}
        onClose={() => setV2ImportOpen(false)}
        onImported={onRefresh}
      />
    </div>
  );
}
