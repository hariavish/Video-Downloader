import { open, save } from "@tauri-apps/plugin-dialog";
import {
  Activity,
  CheckCircle2,
  Clock,
  Cpu,
  Database,
  Download,
  FileAudio,
  Folder,
  RefreshCw,
  RotateCcw,
  Shield,
  ShieldAlert,
  Trash2,
  Wifi,
} from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api } from "../api/commands";
import { isMacOs } from "../utils/platform";
import type {
  AdvancedSettings,
  AuthStatusInfo,
  ConversionPreset,
  ConversionResult,
  DuplicateMatchMode,
  LogEntry,
  NetworkTestResult,
  SimpleSettings,
  ToolVersionsInfo,
  ToolsEventPayload,
} from "../types/domain";
import { formatBytes } from "../utils/format";
import { Banner } from "./Banner";
import { SettingRow, ToggleSwitch } from "./SettingRow";

type AdvTab = "engine" | "templates" | "network" | "schedule" | "converter" | "diagnostics";

interface AdvancedSettingsPanelProps {
  simple: SimpleSettings;
  toolsState: ToolsEventPayload | null;
  onUpdateSimple: (patch: Partial<SimpleSettings>) => Promise<void>;
  onRefreshAll: () => Promise<void>;
}

const TEMPLATE_TOKENS = [
  "{title}",
  "{uploader}",
  "{date}",
  "{id}",
  "{playlist}",
  "{index}",
  "{resolution}",
];

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] as const;

export function AdvancedSettingsPanel({
  simple,
  toolsState,
  onUpdateSimple,
  onRefreshAll,
}: AdvancedSettingsPanelProps) {
  const [tab, setTab] = useState<AdvTab>("engine");
  const [adv, setAdv] = useState<AdvancedSettings | null>(null);
  const [authStatus, setAuthStatus] = useState<AuthStatusInfo | null>(null);
  const [toolVersions, setToolVersions] = useState<ToolVersionsInfo | null>(null);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Proxy creds local form (never pre-populated with password!)
  const [proxyUser, setProxyUser] = useState("");
  const [proxyPass, setProxyPass] = useState("");
  const [netTestUrl, setNetTestUrl] = useState("https://www.youtube.com/robots.txt");
  const [netTestResult, setNetTestResult] = useState<NetworkTestResult | null>(null);
  const [netTestBusy, setNetTestBusy] = useState(false);

  // Media converter state
  const [convSource, setConvSource] = useState("");
  const [convDestDir, setConvDestDir] = useState("");
  const [convPreset, setConvPreset] = useState<ConversionPreset>("video_to_mp3");
  const [convBusy, setConvBusy] = useState(false);
  const [convResult, setConvResult] = useState<ConversionResult | null>(null);

  const loadAdvanced = useCallback(async () => {
    try {
      const [a, auth] = await Promise.all([
        api.getAdvancedSettings(),
        api.getAuthStatus(),
      ]);
      setAdv(a);
      setAuthStatus(auth);
      if (auth.proxy_username) {
        setProxyUser((prev) => prev || auth.proxy_username || "");
      }
    } catch (err) {
      setError(String(err));
    }
  }, []);

  useEffect(() => {
    void loadAdvanced();
  }, [loadAdvanced]);

  const loadDiagnosticsData = useCallback(async () => {
    try {
      const [vers, recentLogs] = await Promise.all([
        api.getToolVersions(),
        api.getDiagnosticLogs(250),
      ]);
      setToolVersions(vers);
      setLogs(recentLogs);
    } catch {
      // ignore initial read failures
    }
  }, []);

  useEffect(() => {
    if (tab === "diagnostics") {
      void loadDiagnosticsData();
    }
  }, [tab, loadDiagnosticsData]);

  const saveAdv = async (patch: Partial<AdvancedSettings>) => {
    if (!adv) return;
    setError(null);
    setNotice(null);
    try {
      const saved = await api.saveAdvancedSettings({ ...adv, ...patch });
      setAdv(saved);
      setNotice("Advanced settings saved.");
    } catch (err) {
      setError(String(err));
    }
  };

  if (!adv) {
    return (
      <section className="card-lg">
        <div className="text-caption">Loading advanced settings...</div>
      </section>
    );
  }

  const toggleExtraFlag = (flag: string, enabled: boolean) => {
    const set = new Set(adv.extra_ytdlp_flags);
    if (enabled) set.add(flag);
    else set.delete(flag);
    void saveAdv({ extra_ytdlp_flags: Array.from(set) });
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }} role="tablist" aria-label="Advanced categories">
        {(
          [
            ["engine", "Engine & Speed", <Cpu size={14} key="i" />],
            ["templates", "Templates & UI+", <Folder size={14} key="i" />],
            ["network", "Network & Auth", <Wifi size={14} key="i" />],
            ["schedule", "Scheduling", <Clock size={14} key="i" />],
            ["converter", "Media Converter", <FileAudio size={14} key="i" />],
            ["diagnostics", "Diagnostics & Backup", <Activity size={14} key="i" />],
          ] as Array<[AdvTab, string, JSX.Element]>
        ).map(([id, label, icon]) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={tab === id}
            className={`btn btn-sm ${tab === id ? "btn-primary" : ""}`}
            onClick={() => setTab(id)}
          >
            {icon}
            {label}
          </button>
        ))}
      </div>

      {error && (
        <Banner tone="error" icon={<ShieldAlert size={16} />} title="Settings validation error" description={error} />
      )}
      {notice && (
        <Banner tone="success" icon={<CheckCircle2 size={16} />} title={notice} />
      )}

      {tab === "engine" && (
        <section className="card-lg">
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: 8 }}>
            <h2 style={{ margin: 0, fontSize: 16, fontWeight: 600 }}>Engine, Concurrency & Speed</h2>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() =>
                void api
                  .resetAdvancedSettings()
                  .then((d) => {
                    setAdv(d);
                    setNotice("Advanced settings reset to defaults.");
                  })
                  .catch((e) => setError(String(e)))
              }
            >
              <RotateCcw size={13} />
              Reset defaults
            </button>
          </div>

          <SettingRow
            label="Simultaneous downloads"
            description="Applies live without interrupting running tasks (1–6)."
            control={
              <input
                type="number"
                className="input-text tabular-nums"
                style={{ width: 88 }}
                min={1}
                max={6}
                aria-label="Simultaneous downloads"
                value={adv.max_concurrent_downloads}
                onChange={(e) =>
                  void saveAdv({
                    max_concurrent_downloads: Math.max(1, Math.min(6, Number(e.target.value) || 2)),
                  })
                }
              />
            }
          />

          <SettingRow
            label="Simultaneous link checks"
            description="Concurrent metadata extraction workers (1–4)."
            control={
              <input
                type="number"
                className="input-text tabular-nums"
                style={{ width: 88 }}
                min={1}
                max={4}
                aria-label="Simultaneous link checks"
                value={adv.max_concurrent_checks}
                onChange={(e) =>
                  void saveAdv({
                    max_concurrent_checks: Math.max(1, Math.min(4, Number(e.target.value) || 2)),
                  })
                }
              />
            }
          />

          <SettingRow
            label="Global download speed limit (KB/s)"
            description="0 = Unlimited. Enforced by yt-dlp (--limit-rate) and direct HTTP throttling."
            control={
              <div style={{ display: "flex", gap: 6, alignItems: "center", flexWrap: "wrap" }}>
                <input
                  type="number"
                  className="input-text tabular-nums"
                  style={{ width: 110 }}
                  min={0}
                  step={128}
                  aria-label="Speed limit KB/s"
                  value={adv.speed_limit_kbps}
                  onChange={(e) =>
                    void saveAdv({ speed_limit_kbps: Math.max(0, Number(e.target.value) || 0) })
                  }
                />
                {[
                  [0, "Unlimited"],
                  [512, "512 KB/s"],
                  [2048, "2 MB/s"],
                  [5120, "5 MB/s"],
                ].map(([val, lbl]) => (
                  <button
                    key={lbl}
                    type="button"
                    className={`btn btn-sm ${adv.speed_limit_kbps === val ? "btn-primary" : ""}`}
                    onClick={() => void saveAdv({ speed_limit_kbps: Number(val) })}
                  >
                    {lbl}
                  </button>
                ))}
              </div>
            }
          />

          <SettingRow
            label="Automatic retry policy"
            description="Max attempts and backoff wait before failing retryable errors."
            control={
              <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                <label className="text-caption">
                  Retries:
                  <input
                    type="number"
                    className="input-text tabular-nums"
                    style={{ width: 64, marginLeft: 6 }}
                    min={0}
                    max={10}
                    value={adv.max_retries}
                    onChange={(e) =>
                      void saveAdv({ max_retries: Math.max(0, Math.min(10, Number(e.target.value) || 0)) })
                    }
                  />
                </label>
                <label className="text-caption">
                  Delay (s):
                  <input
                    type="number"
                    className="input-text tabular-nums"
                    style={{ width: 64, marginLeft: 6 }}
                    min={1}
                    max={60}
                    value={adv.retry_delay_secs}
                    onChange={(e) =>
                      void saveAdv({
                        retry_delay_secs: Math.max(1, Math.min(60, Number(e.target.value) || 3)),
                      })
                    }
                  />
                </label>
              </div>
            }
          />

          <SettingRow
            label="FFmpeg merge container & audio bitrate"
            control={
              <div style={{ display: "flex", gap: 8 }}>
                <select
                  className="select-control"
                  aria-label="Merge container"
                  value={adv.preferred_merge_container}
                  onChange={(e) =>
                    void saveAdv({
                      preferred_merge_container: e.target.value as AdvancedSettings["preferred_merge_container"],
                    })
                  }
                >
                  <option value="auto">Auto (follow selection)</option>
                  <option value="mp4">Prefer MP4</option>
                  <option value="mkv">Prefer MKV</option>
                  <option value="webm">Prefer WebM</option>
                </select>
                <select
                  className="select-control"
                  aria-label="Audio bitrate"
                  value={adv.audio_bitrate_kbps}
                  onChange={(e) =>
                    void saveAdv({ audio_bitrate_kbps: Number(e.target.value) || 192 })
                  }
                >
                  <option value={128}>128 kbps</option>
                  <option value={192}>192 kbps</option>
                  <option value={256}>256 kbps</option>
                  <option value={320}>320 kbps</option>
                </select>
              </div>
            }
          />

          <SettingRow
            label="Custom yt-dlp format expression (-f)"
            description="Leave blank to use automatic quality selection. Strict syntax validation prevents shell injection."
            control={
              <input
                type="text"
                className="input-text"
                style={{ width: 260, fontFamily: "var(--font-mono)", fontSize: 12 }}
                placeholder="e.g. bv*[height<=2160]+ba/b"
                value={adv.custom_format_expr}
                onChange={(e) => setAdv({ ...adv, custom_format_expr: e.target.value })}
                onBlur={() => void saveAdv({ custom_format_expr: adv.custom_format_expr })}
              />
            }
          />

          <SettingRow
            label="Fragment concurrency (-N)"
            description="Parallel DASH/HLS fragments per yt-dlp job (1–8)."
            control={
              <input
                type="number"
                className="input-text tabular-nums"
                style={{ width: 88 }}
                min={1}
                max={8}
                value={adv.fragment_concurrency}
                onChange={(e) =>
                  void saveAdv({
                    fragment_concurrency: Math.max(1, Math.min(8, Number(e.target.value) || 4)),
                  })
                }
              />
            }
          />

          <SettingRow
            label="Post-processing & yt-dlp safe options"
            description="Only allowlisted metadata and network options are permitted."
            control={
              <div style={{ display: "flex", gap: 12, flexWrap: "wrap", fontSize: 13 }}>
                <label style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <input
                    type="checkbox"
                    checked={adv.embed_metadata}
                    onChange={(e) => void saveAdv({ embed_metadata: e.target.checked })}
                  />
                  Embed metadata
                </label>
                <label style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <input
                    type="checkbox"
                    checked={adv.embed_thumbnail}
                    onChange={(e) => void saveAdv({ embed_thumbnail: e.target.checked })}
                  />
                  Embed thumbnail
                </label>
                <label style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <input
                    type="checkbox"
                    checked={adv.embed_chapters}
                    onChange={(e) => void saveAdv({ embed_chapters: e.target.checked })}
                  />
                  Embed chapters
                </label>
                <label style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <input
                    type="checkbox"
                    checked={adv.extra_ytdlp_flags.includes("--force-ipv4")}
                    onChange={(e) => toggleExtraFlag("--force-ipv4", e.target.checked)}
                  />
                  Force IPv4
                </label>
                <label style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <input
                    type="checkbox"
                    checked={adv.extra_ytdlp_flags.includes("--geo-bypass")}
                    onChange={(e) => toggleExtraFlag("--geo-bypass", e.target.checked)}
                  />
                  Geo-bypass
                </label>
              </div>
            }
          />

          <div style={{ borderBottom: "none" }}>
            <SettingRow
              label="Duplicate detection rule"
              control={
                <select
                  className="select-control"
                  value={adv.duplicate_match_mode}
                  onChange={(e) =>
                    void saveAdv({
                      duplicate_match_mode: e.target.value as DuplicateMatchMode,
                    })
                  }
                >
                  <option value="format_and_output_kind">Same media, type & format</option>
                  <option value="format_quality_and_kind">Same media, type, format & quality</option>
                  <option value="output_kind_only">Same media & type only</option>
                </select>
              }
            />
          </div>
        </section>
      )}

      {tab === "templates" && (
        <section className="card-lg">
          <h2 style={{ margin: "0 0 8px", fontSize: 16, fontWeight: 600 }}>
            Output Templates & Accessibility
          </h2>

          <SettingRow
            label="Output naming template"
            description="Subfolders (using /) and filenames are sanitized automatically inside your save folder."
            control={
              <div style={{ display: "flex", flexDirection: "column", gap: 6, minWidth: 280 }}>
                <input
                  type="text"
                  className="input-text"
                  style={{ fontFamily: "var(--font-mono)", fontSize: 12 }}
                  value={adv.output_template}
                  onChange={(e) => setAdv({ ...adv, output_template: e.target.value })}
                  onBlur={() => void saveAdv({ output_template: adv.output_template })}
                />
                <div style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
                  {TEMPLATE_TOKENS.map((tok) => (
                    <button
                      key={tok}
                      type="button"
                      className="btn btn-sm"
                      onClick={() =>
                        void saveAdv({
                          output_template: adv.output_template
                            ? `${adv.output_template}${adv.output_template.endsWith("/") ? "" : " - "}${tok}`
                            : tok,
                        })
                      }
                    >
                      {tok}
                    </button>
                  ))}
                </div>
              </div>
            }
          />

          <SettingRow
            label="Font size"
            control={
              <div className="segmented">
                <button
                  type="button"
                  className={`segmented-btn ${simple.font_scale !== "large" ? "active" : ""}`}
                  onClick={() => void onUpdateSimple({ font_scale: "normal" })}
                >
                  Normal
                </button>
                <button
                  type="button"
                  className={`segmented-btn ${simple.font_scale === "large" ? "active" : ""}`}
                  onClick={() => void onUpdateSimple({ font_scale: "large" })}
                >
                  Large
                </button>
              </div>
            }
          />

          <SettingRow
            label="High contrast borders and text"
            control={
              <ToggleSwitch
                checked={!!simple.high_contrast}
                onCheckedChange={(v) => void onUpdateSimple({ high_contrast: v })}
                ariaLabel="High contrast mode"
              />
            }
          />

          <SettingRow
            label="Confirm before closing during active downloads"
            control={
              <ToggleSwitch
                checked={simple.confirm_before_exit ?? true}
                onCheckedChange={(v) => void onUpdateSimple({ confirm_before_exit: v })}
                ariaLabel="Confirm before exit"
              />
            }
          />
        </section>
      )}

      {tab === "network" && (
        <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
          <section className="card-lg">
            <h2 style={{ margin: "0 0 8px", fontSize: 16, fontWeight: 600 }}>Proxy & Timeouts</h2>

            <SettingRow
              label="Use proxy server"
              description="Supports HTTP, HTTPS, SOCKS4, and SOCKS5 for yt-dlp (HTTP/HTTPS for direct checks)."
              control={
                <ToggleSwitch
                  checked={adv.proxy_enabled}
                  onCheckedChange={(v) => void saveAdv({ proxy_enabled: v })}
                  ariaLabel="Use proxy"
                />
              }
            />

            <SettingRow
              label="Proxy endpoint"
              control={
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  <select
                    className="select-control"
                    aria-label="Proxy scheme"
                    value={adv.proxy_scheme}
                    onChange={(e) =>
                      void saveAdv({
                        proxy_scheme: e.target.value as AdvancedSettings["proxy_scheme"],
                      })
                    }
                  >
                    <option value="http">HTTP</option>
                    <option value="https">HTTPS</option>
                    <option value="socks5">SOCKS5</option>
                    <option value="socks4">SOCKS4</option>
                  </select>
                  <input
                    type="text"
                    className="input-text"
                    style={{ width: 160 }}
                    placeholder="127.0.0.1"
                    value={adv.proxy_host}
                    onChange={(e) => setAdv({ ...adv, proxy_host: e.target.value })}
                    onBlur={() => {
                      if (adv.proxy_enabled && adv.proxy_host.trim()) {
                        void saveAdv({ proxy_host: adv.proxy_host });
                      }
                    }}
                  />
                  <input
                    type="number"
                    className="input-text tabular-nums"
                    style={{ width: 84 }}
                    min={1}
                    max={65535}
                    value={adv.proxy_port}
                    onChange={(e) =>
                      setAdv({ ...adv, proxy_port: Number(e.target.value) || 8080 })
                    }
                    onBlur={() => {
                      if (adv.proxy_enabled && adv.proxy_host.trim()) {
                        void saveAdv({ proxy_port: adv.proxy_port });
                      }
                    }}
                  />
                </div>
              }
            />

            <SettingRow
              label={isMacOs ? "Proxy credentials (macOS Keychain)" : "Proxy credentials"}
              description={
                authStatus?.has_proxy_credentials
                  ? `Stored securely in ${isMacOs ? "macOS Keychain" : "system keychain"} for user '${authStatus.proxy_username ?? ""}'. Passwords are never saved to SQLite or shown here.`
                  : `Optional username and password stored securely via ${isMacOs ? "macOS Keychain" : "system keychain"}.`
              }
              control={
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center" }}>
                  <input
                    type="text"
                    className="input-text"
                    style={{ width: 120 }}
                    placeholder="Username"
                    value={proxyUser}
                    onChange={(e) => setProxyUser(e.target.value)}
                  />
                  <input
                    type="password"
                    className="input-text"
                    style={{ width: 120 }}
                    placeholder="Password"
                    value={proxyPass}
                    onChange={(e) => setProxyPass(e.target.value)}
                  />
                  <button
                    type="button"
                    className="btn btn-sm btn-primary"
                    disabled={!proxyUser.trim()}
                    onClick={() =>
                      void api
                        .saveProxyCredentials(proxyUser, proxyPass)
                        .then((st) => {
                          setAuthStatus(st);
                          setProxyPass("");
                          setNotice(
                            `Proxy credentials saved securely in ${isMacOs ? "macOS Keychain" : "system keychain"}.`,
                          );
                        })
                        .catch((e) => setError(String(e)))
                    }
                  >
                    Save
                  </button>
                  {authStatus?.has_proxy_credentials && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() =>
                        void api
                          .clearProxyCredentials()
                          .then((st) => {
                            setAuthStatus(st);
                            setProxyUser("");
                            setProxyPass("");
                            setNotice("Proxy credentials removed.");
                          })
                          .catch((e) => setError(String(e)))
                      }
                    >
                      Clear
                    </button>
                  )}
                </div>
              }
            />

            <SettingRow
              label="Timeouts (seconds)"
              control={
                <div style={{ display: "flex", gap: 10 }}>
                  <label className="text-caption">
                    Connect:
                    <input
                      type="number"
                      className="input-text tabular-nums"
                      style={{ width: 70, marginLeft: 6 }}
                      min={5}
                      max={120}
                      value={adv.connect_timeout_secs}
                      onChange={(e) =>
                        void saveAdv({
                          connect_timeout_secs: Math.max(5, Math.min(120, Number(e.target.value) || 30)),
                        })
                      }
                    />
                  </label>
                  <label className="text-caption">
                    Read:
                    <input
                      type="number"
                      className="input-text tabular-nums"
                      style={{ width: 70, marginLeft: 6 }}
                      min={5}
                      max={300}
                      value={adv.read_timeout_secs}
                      onChange={(e) =>
                        void saveAdv({
                          read_timeout_secs: Math.max(5, Math.min(300, Number(e.target.value) || 30)),
                        })
                      }
                    />
                  </label>
                </div>
              }
            />

            <div style={{ borderBottom: "none" }}>
              <SettingRow
                label="Connection test"
                description={
                  netTestResult
                    ? `HTTP ${netTestResult.status_code} · ${netTestResult.latency_ms} ms · ${netTestResult.summary}`
                    : "Verify direct or proxy network connectivity without running a download."
                }
                control={
                  <div style={{ display: "flex", gap: 6 }}>
                    <input
                      type="url"
                      className="input-text"
                      style={{ width: 220 }}
                      value={netTestUrl}
                      onChange={(e) => setNetTestUrl(e.target.value)}
                    />
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={netTestBusy}
                      onClick={async () => {
                        setNetTestBusy(true);
                        setError(null);
                        try {
                          const r = await api.testNetworkConnection(netTestUrl);
                          setNetTestResult(r);
                        } catch (err) {
                          setError(String(err));
                        } finally {
                          setNetTestBusy(false);
                        }
                      }}
                    >
                      {netTestBusy ? "Testing..." : "Test"}
                    </button>
                  </div>
                }
              />
            </div>
          </section>

          <section className="card-lg">
            <h2 style={{ margin: "0 0 8px", fontSize: 16, fontWeight: 600 }}>
              Authentication & Cookies
            </h2>

            <Banner
              tone="warning"
              icon={<Shield size={16} />}
              title="Cookie security note"
              description="Browser or Netscape cookie files grant temporary session access to sites you are logged into. Grabber stores imported cookies in your user-protected app folder and never exposes cookie contents in logs, diagnostics, or UI screens."
            />

            <SettingRow
              label="Authentication source"
              description={
                authStatus?.cookie_file_present
                  ? `${authStatus.cookie_entry_count} validated Netscape cookies stored safely.`
                  : "Used only by yt-dlp for age-gated or member-only supported sites (never bypasses DRM)."
              }
              control={
                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <select
                    className="select-control"
                    aria-label="Auth mode"
                    value={adv.auth_mode}
                    onChange={(e) =>
                      void saveAdv({
                        auth_mode: e.target.value as AdvancedSettings["auth_mode"],
                      }).then(() => api.getAuthStatus().then(setAuthStatus).catch(() => {}))
                    }
                  >
                    <option value="none">No authentication</option>
                    <option value="browser">Import from browser</option>
                    <option value="cookie_file">Netscape cookies.txt file</option>
                  </select>

                  {adv.auth_mode === "browser" && (
                    <select
                      className="select-control"
                      aria-label="Browser name"
                      value={adv.browser_name}
                      onChange={(e) =>
                        void saveAdv({
                          browser_name: e.target.value as AdvancedSettings["browser_name"],
                        })
                      }
                    >
                      {isMacOs && <option value="safari">Safari</option>}
                      <option value="chrome">Chrome</option>
                      <option value="edge">Microsoft Edge</option>
                      <option value="firefox">Firefox</option>
                      <option value="brave">Brave</option>
                      <option value="opera">Opera</option>
                      <option value="vivaldi">Vivaldi</option>
                    </select>
                  )}

                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={async () => {
                      const picked = await open({
                        multiple: false,
                        filters: [{ name: "Netscape Cookies", extensions: ["txt"] }],
                        title: "Import Netscape cookies.txt",
                      });
                      if (typeof picked === "string" && picked.trim()) {
                        try {
                          const st = await api.importCookieFile(picked);
                          setAuthStatus(st);
                          await loadAdvanced();
                          setNotice(`Imported ${st.cookie_entry_count} validated cookie entries.`);
                        } catch (err) {
                          setError(String(err));
                        }
                      }
                    }}
                  >
                    Import cookies.txt
                  </button>

                  {(adv.auth_mode !== "none" || authStatus?.cookie_file_present) && (
                    <button
                      type="button"
                      className="btn btn-sm btn-danger"
                      onClick={() =>
                        void api
                          .clearAuthConfig()
                          .then((st) => {
                            setAuthStatus(st);
                            setAdv((prev) => (prev ? { ...prev, auth_mode: "none" } : prev));
                            setNotice("Cleared authentication and removed stored cookie file.");
                          })
                          .catch((e) => setError(String(e)))
                      }
                    >
                      <Trash2 size={13} />
                      Clear auth
                    </button>
                  )}
                </div>
              }
            />
          </section>
        </div>
      )}

      {tab === "schedule" && (
        <section className="card-lg">
          <h2 style={{ margin: "0 0 8px", fontSize: 16, fontWeight: 600 }}>
            Queue Schedule Window
          </h2>

          <Banner
            tone="info"
            icon={<Clock size={16} />}
            title="How queue scheduling works"
            description={`Scheduled start windows and per-task start times operate automatically while Grabber stays open (or hidden in the ${isMacOs ? "menu bar" : "system tray"}). Grabber does not register hidden background OS services without your consent.`}
          />

          <SettingRow
            label="Only start queued downloads during scheduled hours"
            control={
              <ToggleSwitch
                checked={adv.schedule_window_enabled}
                onCheckedChange={(v) => void saveAdv({ schedule_window_enabled: v })}
                ariaLabel="Enable download schedule window"
              />
            }
          />

          <SettingRow
            label="Allowed hours (local time)"
            description="Supports overnight windows such as 23:00 to 06:00."
            control={
              <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                <input
                  type="time"
                  className="input-text"
                  value={adv.schedule_start_hhmm}
                  onChange={(e) => void saveAdv({ schedule_start_hhmm: e.target.value })}
                />
                <span>to</span>
                <input
                  type="time"
                  className="input-text"
                  value={adv.schedule_end_hhmm}
                  onChange={(e) => void saveAdv({ schedule_end_hhmm: e.target.value })}
                />
              </div>
            }
          />

          <SettingRow
            label="Active days"
            description="Leave all unchecked for Daily."
            control={
              <div style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
                {WEEKDAYS.map((day, idx) => {
                  const active = adv.schedule_days.includes(idx);
                  return (
                    <button
                      key={day}
                      type="button"
                      className={`btn btn-sm ${active ? "btn-primary" : ""}`}
                      onClick={() => {
                        const next = active
                          ? adv.schedule_days.filter((d) => d !== idx)
                          : [...adv.schedule_days, idx].sort();
                        void saveAdv({ schedule_days: next });
                      }}
                    >
                      {day}
                    </button>
                  );
                })}
              </div>
            }
          />

          <SettingRow
            label="Pause active resumable downloads when window ends"
            control={
              <ToggleSwitch
                checked={adv.pause_outside_window}
                onCheckedChange={(v) => void saveAdv({ pause_outside_window: v })}
                ariaLabel="Pause outside schedule window"
              />
            }
          />

          <SettingRow
            label="Exit Grabber automatically when queue finishes"
            description={`Cleanly closes Grabber after a 10-second cancellable countdown once all queued, scheduled, and active items finish (respects minimize/close-to-${isMacOs ? "menu bar" : "tray"} while downloads run; does not power off your ${isMacOs ? "Mac" : "computer"}).`}
            control={
              <ToggleSwitch
                checked={adv.shutdown_when_done}
                onCheckedChange={(v) => void saveAdv({ shutdown_when_done: v })}
                ariaLabel="Exit Grabber when queue finishes"
              />
            }
          />
        </section>
      )}

      {tab === "converter" && (
        <section className="card-lg">
          <h2 style={{ margin: "0 0 8px", fontSize: 16, fontWeight: 600 }}>
            FFmpeg Media Converter
          </h2>
          <div className="text-caption" style={{ marginBottom: 12 }}>
            Converts local video/audio files into a new output file without ever overwriting your
            original source file. All outputs are verified before completing.
          </div>

          <SettingRow
            label="Source media file"
            description={convSource || `Choose a video or audio file on your ${isMacOs ? "Mac" : "computer"}`}
            control={
              <button
                type="button"
                className="btn"
                onClick={async () => {
                  const picked = await open({
                    multiple: false,
                    title: "Choose media file to convert",
                  });
                  if (typeof picked === "string" && picked.trim()) {
                    setConvSource(picked);
                    setConvResult(null);
                  }
                }}
              >
                Choose file...
              </button>
            }
          />

          <SettingRow
            label="Output folder (optional)"
            description={convDestDir || "Same folder as the source file (collision-safe name)"}
            control={
              <div style={{ display: "flex", gap: 6 }}>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={async () => {
                    const picked = await open({
                      directory: true,
                      multiple: false,
                      defaultPath: simple.default_save_dir,
                      title: "Choose output folder",
                    });
                    if (typeof picked === "string" && picked.trim()) {
                      setConvDestDir(picked);
                    }
                  }}
                >
                  Choose folder
                </button>
                {convDestDir && (
                  <button type="button" className="btn btn-sm" onClick={() => setConvDestDir("")}>
                    Reset
                  </button>
                )}
              </div>
            }
          />

          <SettingRow
            label="Conversion preset"
            control={
              <div style={{ display: "flex", gap: 8 }}>
                <select
                  className="select-control"
                  value={convPreset}
                  onChange={(e) => setConvPreset(e.target.value as ConversionPreset)}
                >
                  <option value="video_to_mp3">Video to Audio (MP3)</option>
                  <option value="video_to_m4a">Video to Audio (M4A / AAC)</option>
                  <option value="audio_to_mp3">Audio to MP3</option>
                  <option value="audio_to_m4a">Audio to M4A</option>
                  <option value="audio_to_flac">Audio to FLAC (Lossless)</option>
                  <option value="audio_to_opus">Audio to Opus</option>
                  <option value="audio_to_wav">Audio to WAV</option>
                  <option value="remux_mp4">Remux container to MP4 (Lossless)</option>
                  <option value="remux_mkv">Remux container to MKV (Lossless)</option>
                  <option value="scale_1080p">Convert & resize to 1080p MP4</option>
                  <option value="scale_720p">Convert & resize to 720p MP4</option>
                  <option value="extract_thumbnail">Extract video thumbnail (JPG)</option>
                  <option value="extract_subtitles">Extract embedded subtitles (SRT)</option>
                </select>
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={!convSource || convBusy}
                  onClick={async () => {
                    setConvBusy(true);
                    setError(null);
                    setConvResult(null);
                    try {
                      const res = await api.runMediaConversion(
                        convSource,
                        convPreset,
                        convDestDir || undefined,
                      );
                      setConvResult(res);
                      setNotice(`Conversion complete: ${res.output_path}`);
                    } catch (err) {
                      setError(String(err));
                    } finally {
                      setConvBusy(false);
                    }
                  }}
                >
                  {convBusy ? "Converting..." : "Convert"}
                </button>
              </div>
            }
          />

          {convResult && (
            <Banner
              tone="success"
              icon={<CheckCircle2 size={16} />}
              title={`Verified output created (${formatBytes(convResult.size_bytes)})`}
              description={convResult.output_path}
            />
          )}
        </section>
      )}

      {tab === "diagnostics" && (
        <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
          <section className="card-lg">
            <h2 style={{ margin: "0 0 8px", fontSize: 16, fontWeight: 600 }}>
              Backup, Restore & Tool Versions
            </h2>

            <SettingRow
              label="SQLite database safety"
              description="Create WAL-safe backups or restore a verified backup snapshot."
              control={
                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      void api
                        .checkDbIntegrity()
                        .then((ok) => setNotice(ok ? "Database integrity check passed (OK)." : "Integrity check failed."))
                        .catch((e) => setError(String(e)))
                    }
                  >
                    <Database size={14} />
                    Check integrity
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      void api
                        .createDbBackup()
                        .then((p) => setNotice(`WAL-safe backup written: ${p}`))
                        .catch((e) => setError(String(e)))
                    }
                  >
                    Create backup
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={async () => {
                      const picked = await open({
                        multiple: false,
                        filters: [{ name: "SQLite Backup", extensions: ["db", "sqlite", "bak"] }],
                        title: "Select verified Grabber database backup",
                      });
                      if (typeof picked === "string" && picked.trim()) {
                        await api
                          .restoreDbFromBackup(picked)
                          .then((msg) => setNotice(msg))
                          .catch((e) => setError(String(e)));
                      }
                    }}
                  >
                    Restore backup...
                  </button>
                </div>
              }
            />

            <SettingRow
              label="Settings backup (JSON)"
              control={
                <div style={{ display: "flex", gap: 8 }}>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={async () => {
                      const dest = await save({
                        defaultPath: "grabber-v3-settings.json",
                        filters: [{ name: "JSON", extensions: ["json"] }],
                      });
                      if (dest) {
                        await api
                          .exportSettingsBundle(dest)
                          .then((p) => setNotice(`Settings exported to ${p}`))
                          .catch((e) => setError(String(e)));
                      }
                    }}
                  >
                    Export settings
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={async () => {
                      const src = await open({
                        multiple: false,
                        filters: [{ name: "JSON", extensions: ["json"] }],
                      });
                      if (typeof src === "string" && src.trim()) {
                        await api
                          .importSettingsBundle(src)
                          .then(async (b) => {
                            setAdv(b.advanced);
                            await onRefreshAll();
                            setNotice("Settings imported cleanly.");
                          })
                          .catch((e) => setError(String(e)));
                      }
                    }}
                  >
                    Import settings
                  </button>
                </div>
              }
            />

            <SettingRow
              label="Engine tools & updates"
              description={`yt-dlp: ${toolVersions?.ytdlp_version ?? "checking..."} · ffmpeg: ${toolVersions?.ffmpeg_version?.slice(0, 32) ?? "checking..."}`}
              control={
                <div style={{ display: "flex", gap: 8 }}>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      void api
                        .updateYtdlp()
                        .then(() => {
                          void loadDiagnosticsData();
                          void onRefreshAll();
                          setNotice("yt-dlp updated and verified via SHA-256 manifest.");
                        })
                        .catch((e) => setError(String(e)))
                    }
                  >
                    <Download size={14} />
                    Update yt-dlp
                  </button>
                  {toolsState?.status.can_rollback_ytdlp && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() =>
                        void api
                          .rollbackYtdlp()
                          .then(() => {
                            void loadDiagnosticsData();
                            void onRefreshAll();
                            setNotice("Rolled back to previous yt-dlp build.");
                          })
                          .catch((e) => setError(String(e)))
                      }
                    >
                      Rollback yt-dlp
                    </button>
                  )}
                </div>
              }
            />
          </section>

          <section className="card-lg">
            <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: 10 }}>
              <div>
                <h2 style={{ margin: 0, fontSize: 16, fontWeight: 600 }}>Diagnostics & Logs</h2>
                <div className="text-caption">
                  Secrets, proxy passwords, and cookies are automatically redacted.
                </div>
              </div>
              <div style={{ display: "flex", gap: 8 }}>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => void loadDiagnosticsData()}
                >
                  <RefreshCw size={13} />
                  Refresh
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  onClick={async () => {
                    const dest = await save({
                      defaultPath: "grabber-v3-diagnostics.json",
                      filters: [{ name: "JSON", extensions: ["json"] }],
                    });
                    if (dest) {
                      await api
                        .exportDiagnosticsBundle(dest)
                        .then((p) => setNotice(`Redacted diagnostics exported to ${p}`))
                        .catch((e) => setError(String(e)));
                    }
                  }}
                >
                  Export diagnostic bundle
                </button>
              </div>
            </div>

            <div
              style={{
                maxHeight: 240,
                overflowY: "auto",
                background: "var(--bg-sunken)",
                border: "1px solid var(--border-line)",
                borderRadius: 8,
                padding: 10,
                fontFamily: "var(--font-mono)",
                fontSize: 11,
                display: "flex",
                flexDirection: "column",
                gap: 4,
              }}
            >
              {logs.length === 0 ? (
                <div className="text-caption">No diagnostic log entries recorded in this session yet.</div>
              ) : (
                logs.map((entry, idx) => (
                  <div key={idx} style={{ wordBreak: "break-word" }}>
                    <span style={{ color: "var(--text-quiet)" }}>
                      [{new Date(entry.timestamp_ms).toLocaleTimeString()}] [{entry.level}] [{entry.category}]
                    </span>{" "}
                    {entry.message}
                  </div>
                ))
              )}
            </div>
          </section>

          <section className="card">
            <div style={{ fontWeight: 600 }}>About Grabber V3 (v3.0.0)</div>
            <div className="text-caption" style={{ marginTop: 4 }}>
              Built on Tauri 2 (MIT/Apache-2.0), SQLite (Public Domain), yt-dlp (The Unlicense),
              FFmpeg / FFprobe (LGPL/GPL), Inter font (SIL OFL). Local private build.
            </div>
          </section>
        </div>
      )}
    </div>
  );
}
