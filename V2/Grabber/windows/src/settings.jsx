import { Appearance } from "./appearance.jsx";
import { AudioSelect, FilenameBuilder, Modal, SpeedInput, Toggle, VideoSelect } from "./components.jsx";
import { BITRATES, QUALITIES, api } from "./helpers.js";
import { I, Logo } from "./icons.jsx";

const { useState, useEffect, useRef } = React;

const SECTIONS = [
  ["general", "General", "home"],
  ["appearance", "Appearance", "brush"],
  ["downloads", "Downloads", "download"],
  ["connection", "Connection", "wifi"],
  ["advanced", "Advanced", "sliders"],
  ["notifications", "Notifications", "bell"],
  ["authorization", "Authorization", "key"],
  ["about", "About", "info"],
];

function Field({ f, prefs, setPref }) {
  const [t, k, l, o, note] = f;
  const v = prefs[k] ?? "";
  const [d, setD] = useState(String(v));
  useEffect(() => setD(String(v)), [v]);
  return (
    <div className="fr">
      <span>
        {l}
        {note && <small>{note}</small>}
      </span>
      {t === "t" ? (
        <Toggle on={!!v} set={(x) => setPref(k, x)} />
      ) : t === "s" ? (
        <select className="sel" value={String(v)} onChange={(e) => setPref(k, e.target.value)}>
          {o.map((x) =>
            Array.isArray(x) ? (
              <option key={x[0]} value={x[0]}>{x[1]}</option>
            ) : (
              <option key={x} value={x}>{x}</option>
            ),
          )}
        </select>
      ) : (
        <input
          className="inp"
          style={{ width: 240 }}
          type={t === "p" ? "password" : "text"}
          value={d}
          onChange={(e) => setD(e.target.value)}
          onBlur={() => d !== String(v) && setPref(k, d)}
        />
      )}
    </div>
  );
}

const GENERAL_FIELDS = [
  ["t", "startup", "Launch at startup", null, "Windows only. Starts Grabber when you sign in."],
  ["t", "minimized", "Start minimized"],
  ["t", "tray", "Keep running in tray when window is closed", null, "Downloads & scheduled tasks continue running in the background."],
  ["t", "clipboardMonitor", "Monitor clipboard for supported links", null, "Shows a prompt when you copy a supported video or music link."],
  ["t", "autoDownload", "Auto-start downloads after adding links"],
  ["t", "autoUpdate", "Keep yt-dlp up to date automatically"],
  ["t", "confirmDel", "Confirm before removing downloads"],
];

const DOWNLOAD_FIELDS = [
  ["s", "parallel", "Simultaneous downloads", ["1", "2", "3", "4", "5", "6"], "Maximum concurrent download jobs."],
  ["s", "vcodecPref", "Preferred video codec (when resolution matches)", [["auto", "Auto (best for container)"], ["h264", "H.264 (AVC)"], ["h265", "H.265 (HEVC)"], ["vp9", "VP9"], ["av1", "AV1"]], "Requested resolution (e.g. 4K / 8K) always takes priority over codec."],
  ["t", "subfolders", "Create playlist subfolders", null, "Playlist items save into a subfolder named after the playlist."],
  ["t", "channelFolders", "Create channel subfolders for subscriptions"],
  ["s", "dupes", "If output file already exists", [["skip", "Skip"], ["overwrite", "Overwrite"], ["rename", "Rename with video ID"]]],
  ["s", "dupeCheck", "Duplicate link handling", [["ask", "Warn and let me review"], ["skip", "Skip duplicates automatically"], ["allow", "Allow duplicate jobs"]]],
  ["t", "subs", "Download subtitles (English)"],
  ["t", "embedSubs", "Embed subtitles into video"],
  ["t", "thumbs", "Embed thumbnail as cover art", null, "Saves a .jpg sidecar automatically for containers like WebM that lack cover-art support."],
  ["t", "meta", "Embed media metadata tags"],
  ["t", "history", "Keep completed downloads in history"],
];

const CONNECTION_FIELDS = [
  ["t", "proxy", "Use a proxy"],
  ["s", "ptype", "Proxy type", ["http", "https", "socks5"]],
  ["x", "phost", "Proxy host"],
  ["x", "pport", "Proxy port"],
  ["x", "puser", "Username"],
  ["p", "ppass", "Password"],
  ["x", "timeout", "Connection timeout (seconds)"],
  ["x", "retries", "Automatic retry attempts"],
  ["x", "retryDelay", "Retry delay (seconds)"],
];

const NOTIFICATION_FIELDS = [
  ["t", "nDone", "Download completed"],
  ["t", "nFail", "Download failed"],
  ["t", "nSub", "New videos from followed channels"],
  ["t", "nSchedule", "Scheduled download started"],
  ["t", "nDupe", "Duplicate detected"],
  ["t", "nSound", "Play OS notification sound"],
];

export function SettingsModal({
  tab,
  setTab,
  onClose,
  settings,
  saveSetting,
  saveDir,
  setSaveDir,
  browse,
  cfg,
  prefs,
  setPref,
  themeProps,
  toast,
  onOpenOnboarding,
}) {
  const d = settings.defaults;
  const [cookieStatus, setCookieStatus] = useState({ profiles: [], txt: { exists: false, entryCount: 0, domainCount: 0 } });
  const [cookieTest, setCookieTest] = useState(null);
  const [cookieTesting, setCookieTesting] = useState(false);
  const [pasteCookiesOpen, setPasteCookiesOpen] = useState(false);
  const [cookiesDraft, setCookiesDraft] = useState("");
  const [logs, setLogs] = useState(null);
  const [presetName, setPresetName] = useState("");
  const cookieFileRef = useRef();

  const loadCookieStatus = (browser) => {
    api(`/api/cookies/status?browser=${encodeURIComponent(browser || prefs.cookies || "chrome")}`)
      .then(setCookieStatus)
      .catch(() => {});
  };

  useEffect(() => {
    if (tab === "authorization") loadCookieStatus(prefs.cookies);
    if (tab === "advanced") api("/api/logs").then(setLogs).catch(() => {});
  }, [tab, prefs.cookies]);

  const upd = async () => {
    toast("Checking for yt-dlp update…");
    try {
      toast((await api("/api/update-ytdlp", {})).message, "var(--success)");
    } catch (e) {
      toast(e.message, "var(--danger)");
    }
  };

  const runCookieTest = async () => {
    setCookieTesting(true);
    setCookieTest(null);
    try {
      const r = await api("/api/cookies/test", {
        mode: prefs.cookiesMode || "none",
        browser: prefs.cookies || "none",
        profile: prefs.cookiesProfile || "",
      });
      setCookieTest(r);
    } catch (e) {
      setCookieTest({ ok: false, message: e.message });
    } finally {
      setCookieTesting(false);
    }
  };

  const handleCookieFile = async (e) => {
    const f = e.target.files?.[0];
    if (!f) return;
    try {
      const txt = await f.text();
      await api("/api/cookies/upload", { content: txt });
      setPref("cookiesMode", "file");
      loadCookieStatus(prefs.cookies);
      toast("cookies.txt imported safely", "var(--success)");
    } catch (err) {
      toast(err.message, "var(--danger)");
    } finally {
      e.target.value = "";
    }
  };

  const addCustomPreset = () => {
    const name = presetName.trim();
    if (!name) return;
    const next = [
      ...(settings.customPresets || []),
      { id: "cp_" + Date.now(), name, ...d },
    ];
    saveSetting({ customPresets: next });
    setPresetName("");
    toast(`Saved preset "${name}"`, "var(--success)");
  };

  return (
    <Modal title="Settings" lg onClose={onClose}>
      <div className="set">
        <nav className="snav">
          {SECTIONS.map(([k, l, ic]) => (
            <button key={k} type="button" className={"ni" + (tab === k ? " on" : "")} onClick={() => setTab(k)}>
              <I n={ic} />
              <span>{l}</span>
            </button>
          ))}
        </nav>

        <div className="sbody">
          {tab === "appearance" && <Appearance {...themeProps} prefs={prefs} setPref={setPref} />}

          {tab === "general" && (
            <>
              <h2>General</h2>
              <div className="fr">
                <span>
                  Default download location
                  <small>Used as the default save folder for new downloads.</small>
                </span>
                <span className="path" style={{ flex: "0 1 320px", height: 32 }}>
                  <input
                    className="inp"
                    style={{ border: 0, background: "none", flex: 1, minWidth: 0 }}
                    value={saveDir}
                    placeholder={cfg.defaultDir}
                    onChange={(e) => setSaveDir(e.target.value)}
                    onBlur={() => saveSetting({ dir: saveDir.trim() })}
                  />
                  <button type="button" className="btn" onClick={browse}>Browse…</button>
                </span>
              </div>
              {GENERAL_FIELDS
                // Launch-at-startup, start-minimized and tray are Windows-only features
                .filter((f) => (cfg.os || "windows") === "windows" || !["startup", "minimized", "tray"].includes(f[1]))
                .map((f) => <Field key={f[1]} f={f} prefs={prefs} setPref={setPref} />)}
              <div className="fr">
                <span>
                  First-launch welcome wizard
                  <small>Walk through interface styles, themes, and download setup again.</small>
                </span>
                <button type="button" className="btn" onClick={() => { onClose(); onOpenOnboarding(); }}>
                  Open Setup Wizard
                </button>
              </div>
            </>
          )}

          {tab === "downloads" && (
            <>
              <h2>Downloads & Formats</h2>
              <div className="fr">
                <span>Default video quality</span>
                <select className="sel" value={d.quality} onChange={(e) => saveSetting({ defaults: { quality: e.target.value } })}>
                  {QUALITIES.map((q) => <option key={q} value={q}>{q}</option>)}
                </select>
              </div>
              <div className="fr">
                <span>Default video format</span>
                <VideoSelect
                  value={d.vformat}
                  onChange={(f) => saveSetting({ defaults: { vformat: f, aformat: f !== "none" && d.aformat === "mp3" ? "aac" : d.aformat } })}
                />
              </div>
              <div className="fr">
                <span>Default audio format</span>
                <AudioSelect
                  value={d.aformat}
                  noneDisabled={d.vformat === "none"}
                  mp3Disabled={d.vformat !== "none"}
                  onChange={(f) => saveSetting({ defaults: { aformat: f } })}
                />
              </div>
              <div className="fr">
                <span>Default audio bitrate</span>
                <select className="sel" value={d.abitrate} onChange={(e) => saveSetting({ defaults: { abitrate: e.target.value } })}>
                  {BITRATES.map(([k, l]) => <option key={k} value={k}>{l}</option>)}
                </select>
              </div>

              <FilenameBuilder value={prefs.tmpl} onSave={(v) => setPref("tmpl", v)} />
              {DOWNLOAD_FIELDS.map((f) => <Field key={f[1]} f={f} prefs={prefs} setPref={setPref} />)}

              <div className="sec">Custom Download Presets</div>
              <div style={{ display: "flex", gap: 8, marginBottom: 8 }}>
                <input
                  className="inp"
                  style={{ flex: 1 }}
                  placeholder={`Save current defaults (${d.vformat} ${d.quality}) as preset…`}
                  value={presetName}
                  onChange={(e) => setPresetName(e.target.value)}
                />
                <button type="button" className="btn pri" disabled={!presetName.trim()} onClick={addCustomPreset}>
                  Save Preset
                </button>
              </div>
              {(settings.customPresets || []).map((cp) => (
                <div className="fr" key={cp.id}>
                  <span>
                    {cp.name}
                    <small>{cp.vformat === "none" ? `Audio ${cp.aformat} (${cp.abitrate})` : `${cp.vformat.toUpperCase()} ${cp.quality} + ${cp.aformat}`}</small>
                  </span>
                  <button
                    type="button"
                    className="btn gh ib"
                    onClick={() => saveSetting({ customPresets: settings.customPresets.filter((x) => x.id !== cp.id) })}
                  >
                    <I n="trash" />
                  </button>
                </div>
              ))}
            </>
          )}

          {tab === "connection" && (
            <>
              <h2>Connection & Speed Limiter</h2>
              <div className="fr">
                <span>Speed limit profile</span>
                <div className="seg">
                  {[
                    ["unlimited", "Unlimited"],
                    ["medium", "Medium"],
                    ["slow", "Slow"],
                    ["custom", "Custom"],
                  ].map(([k, l]) => (
                    <button key={k} type="button" className={settings.speed === k ? "on" : ""} onClick={() => saveSetting({ speed: k })}>
                      {l}
                    </button>
                  ))}
                </div>
              </div>
              <div className="fr">
                <span>
                  Limit scope
                  <small>Global divides the cap across concurrent downloads; Per-download applies the full cap to each stream.</small>
                </span>
                <div className="seg">
                  {[
                    ["global", "Global total"],
                    ["per-download", "Per download"],
                  ].map(([k, l]) => (
                    <button key={k} type="button" className={(settings.speedMode || "global") === k ? "on" : ""} onClick={() => saveSetting({ speedMode: k })}>
                      {l}
                    </button>
                  ))}
                </div>
              </div>
              <SpeedInput label="Custom speed limit" value={settings.speedCustom || "5M"} onSave={(v) => saveSetting({ speedCustom: v })} note="Used when Speed limit profile is set to Custom." />
              <SpeedInput label="Medium preset speed" value={settings.speedMedium} onSave={(v) => saveSetting({ speedMedium: v })} />
              <SpeedInput label="Slow preset speed" value={settings.speedSlow} onSave={(v) => saveSetting({ speedSlow: v })} />
              {CONNECTION_FIELDS.map((f) => <Field key={f[1]} f={f} prefs={prefs} setPref={setPref} />)}
            </>
          )}

          {tab === "advanced" && (
            <>
              <h2>Advanced & Diagnostics</h2>
              <Field f={["x", "temp", "Temporary directory", null, "Full folder path for .part files. Leave empty to use save folder."]} prefs={prefs} setPref={setPref} />
              <Field f={["t", "sleep", "Prevent system sleep while downloading"]} prefs={prefs} setPref={setPref} />
              <div className="fr">
                <span>Check followed channels every</span>
                <select className="sel" value={settings.checkMinutes} onChange={(e) => saveSetting({ checkMinutes: Number(e.target.value) })}>
                  {[
                    [0, "Every minute"],
                    [15, "15 minutes"],
                    [60, "1 hour"],
                    [180, "3 hours"],
                    [720, "12 hours"],
                  ].map(([m, l]) => <option key={m} value={m}>{l}</option>)}
                </select>
              </div>
              <div className="fr">
                <span>
                  yt-dlp engine update
                  <small>Updates yt-dlp to the latest release (disabled while downloads are active).</small>
                </span>
                <button type="button" className="btn" onClick={upd}>Update yt-dlp Now</button>
              </div>
              <div className="fr">
                <span>App data directory</span>
                <code style={{ fontSize: 12, color: "var(--text-secondary)", userSelect: "text" }}>{cfg.appDir}</code>
              </div>
              <div className="sec">Diagnostic Log (recent lines)</div>
              <textarea readOnly rows={8} value={logs?.lines || "No log entries yet."} />
              <div style={{ display: "flex", gap: 8, marginTop: 8 }}>
                <button type="button" className="btn" onClick={() => api("/api/logs").then(setLogs).catch(() => {})}>Refresh Logs</button>
                <button type="button" className="btn" onClick={() => api("/api/open", { file: cfg.appDir, mode: "file" }).catch(() => {})}>Open App Data Folder</button>
              </div>
            </>
          )}

          {tab === "notifications" && (
            <>
              <h2>Notifications</h2>
              {NOTIFICATION_FIELDS.map((f) => <Field key={f[1]} f={f} prefs={prefs} setPref={setPref} />)}
            </>
          )}

          {tab === "authorization" && (
            <>
              <h2>Authorization & Cookies</h2>
              <div className="fr">
                <span>
                  Cookie authorization mode
                  <small>Required only for age-restricted, members-only, or private playlists.</small>
                </span>
                <div className="seg">
                  {[
                    ["none", "Disabled"],
                    ["browser", "Browser"],
                    ["file", "cookies.txt"],
                  ].map(([m, l]) => (
                    <button
                      key={m}
                      type="button"
                      className={(prefs.cookiesMode || "none") === m ? "on" : ""}
                      onClick={() => {
                        setPref("cookiesMode", m);
                        setCookieTest(null);
                      }}
                    >
                      {l}
                    </button>
                  ))}
                </div>
              </div>

              {(prefs.cookiesMode || "none") === "browser" && (
                <>
                  <div className="fr">
                    <span>
                      Browser
                      <small>On Windows, Chrome/Edge lock cookies while open. Firefox or cookies.txt are most reliable.</small>
                    </span>
                    <select
                      className="sel"
                      value={prefs.cookies || "chrome"}
                      onChange={(e) => {
                        setPref("cookies", e.target.value);
                        setPref("cookiesProfile", "");
                        setCookieTest(null);
                      }}
                    >
                      {["chrome", "edge", "firefox", "brave", "opera", "vivaldi"].map((b) => (
                        <option key={b} value={b}>{b[0].toUpperCase() + b.slice(1)}</option>
                      ))}
                    </select>
                  </div>
                  <div className="fr">
                    <span>
                      Browser profile
                      <small>Detected local profiles on this machine.</small>
                    </span>
                    <select
                      className="sel"
                      value={prefs.cookiesProfile || ""}
                      onChange={(e) => setPref("cookiesProfile", e.target.value)}
                    >
                      <option value="">Default / Auto</option>
                      {(cookieStatus.profiles || []).map((p) => (
                        <option key={p} value={p}>{p}</option>
                      ))}
                    </select>
                  </div>
                </>
              )}

              {(prefs.cookiesMode || "none") === "file" && (
                <>
                  <div className="fr">
                    <span>
                      Imported cookies.txt
                      <small>
                        {cookieStatus.txt?.exists
                          ? `Loaded ${cookieStatus.txt.entryCount} entries across ${cookieStatus.txt.domainCount} domain(s). Stored privately; never logged.`
                          : "No cookies.txt file imported yet. Export Netscape cookies.txt from your browser."}
                      </small>
                    </span>
                    <span style={{ display: "flex", gap: 6 }}>
                      <button type="button" className="btn pri" onClick={() => cookieFileRef.current?.click()}>Import File…</button>
                      <button type="button" className="btn" onClick={() => setPasteCookiesOpen(!pasteCookiesOpen)}>Paste Text</button>
                      {cookieStatus.txt?.exists && (
                        <button
                          type="button"
                          className="btn dng"
                          onClick={async () => {
                            await api("/api/cookies/clear", {});
                            loadCookieStatus(prefs.cookies);
                            toast("Cleared cookies.txt");
                          }}
                        >
                          Clear
                        </button>
                      )}
                      <input ref={cookieFileRef} type="file" accept=".txt" style={{ display: "none" }} onChange={handleCookieFile} />
                    </span>
                  </div>
                  {pasteCookiesOpen && (
                    <div style={{ marginTop: 8 }}>
                      <textarea
                        rows={5}
                        value={cookiesDraft}
                        onChange={(e) => setCookiesDraft(e.target.value)}
                        placeholder="# Netscape HTTP Cookie File..."
                      />
                      <div style={{ display: "flex", gap: 8, marginTop: 6 }}>
                        <button
                          type="button"
                          className="btn pri"
                          onClick={async () => {
                            try {
                              await api("/api/cookies/upload", { content: cookiesDraft });
                              setCookiesDraft("");
                              setPasteCookiesOpen(false);
                              loadCookieStatus(prefs.cookies);
                              toast("Saved cookies.txt", "var(--success)");
                            } catch (e) {
                              toast(e.message, "var(--danger)");
                            }
                          }}
                        >
                          Save Cookies
                        </button>
                        <button type="button" className="btn" onClick={() => setPasteCookiesOpen(false)}>Cancel</button>
                      </div>
                    </div>
                  )}
                </>
              )}

              <div className="fr">
                <span>
                  Verify cookie extraction
                  <small>Tests whether yt-dlp can access the configured cookies without exposing any secrets.</small>
                </span>
                <button type="button" className="btn" disabled={cookieTesting} onClick={runCookieTest}>
                  {cookieTesting && <I n="loader" className="spin" />} Test Cookies
                </button>
              </div>
              {cookieTest && (
                <div className={"notice-box " + (cookieTest.ok ? "ok" : "err-box")}>
                  <b>{cookieTest.message}</b>
                  {cookieTest.hint && <p style={{ margin: "6px 0 0" }}>{cookieTest.hint}</p>}
                </div>
              )}

              <div className="sec">Spotify Web API (for Spotify DL)</div>
              <p style={{ color: "var(--text-secondary)", marginTop: 0 }}>
                Create a free app at <code>developer.spotify.com/dashboard</code> to obtain a Client ID and Client Secret for reading Spotify tracks, albums, and playlists cleanly.
              </p>
              <Field f={["x", "spotifyClientId", "Spotify Client ID"]} prefs={prefs} setPref={setPref} />
              <Field f={["p", "spotifyClientSecret", "Spotify Client Secret"]} prefs={prefs} setPref={setPref} />
            </>
          )}

          {tab === "about" && (
            <>
              <h2>About Grabber</h2>
              <div style={{ display: "flex", alignItems: "center", gap: 14, marginBottom: 14 }}>
                <div style={{ width: 52, height: 52 }}><Logo /></div>
                <div>
                  <h3 style={{ margin: 0 }}>Grabber</h3>
                  <small style={{ color: "var(--text-secondary)" }}>Desktop Video & Audio Download Manager</small>
                </div>
              </div>
              {[
                ["Version", `Version ${cfg.version || "2.0"}`],
                ["Platform", `${cfg.os || "windows"} (${cfg.arch || "x64"})`],
                ["Download Engine", "yt-dlp (local binary)"],
                ["Media Processing", cfg.hasFfprobe ? "FFmpeg + FFprobe (verified)" : "FFmpeg"],
                ["Spotify Metadata", cfg.hasSpotdl ? "Spotify Web API / oEmbed + spotDL" : "Spotify Web API / oEmbed"],
                ["Interface Runtime", "React 18 + WebView2 / Native Webview + Deno"],
              ].map(([a, b]) => (
                <div className="fr" key={a}><span>{a}</span><b>{b}</b></div>
              ))}
              <div className="sec">Open-Source Credits & Licenses</div>
              <p style={{ color: "var(--text-secondary)", lineHeight: 1.55 }}>
                Grabber integrates local open-source tools: <b>yt-dlp</b> (Unlicense), <b>FFmpeg / FFprobe</b> (GPL/LGPL), <b>React</b> (MIT), and <b>Deno</b> (MIT). Grabber does not bundle DRM bypass tools and respects platform authorization boundaries.
              </p>
            </>
          )}
        </div>
      </div>
    </Modal>
  );
}
