// server.ts: Video Downloader desktop app (Windows + macOS), one file.
//
// One executable, two modes:
//   normal      -> reuses a running background server or starts one ("--server"), opens the window
//   "--server"  -> HTTP server + download job manager + subscriptions (no window)
//
// Downloads are owned by the SERVER (not the page), which is what makes pause/resume,
// background downloading after the window closes, and channel subscriptions possible.
// All top-level constants stay ABOVE the entry point at the bottom.

import { Webview } from "jsr:@webview/webview";
import { fromFileUrl, isAbsolute, join, basename } from "jsr:@std/path";

// ===============================================================
// CONSTANTS + STATE
// ===============================================================
const VERSION = "1.0";
const PORT = 8000;
const IS_WIN = Deno.build.os === "windows";
const IS_MAC = Deno.build.os === "darwin";
const IS_ARM = Deno.build.arch === "aarch64";
const HOME = Deno.env.get(IS_WIN ? "USERPROFILE" : "HOME") ?? ".";
const MAX_PARALLEL = 3;

const APP_DIR = IS_WIN
  ? join(Deno.env.get("APPDATA") ?? join(HOME, "AppData", "Roaming"), "GrabberDownloader")
  : join(HOME, "Library", "Application Support", "GrabberDownloader");
const YTDLP = join(APP_DIR, IS_WIN ? "yt-dlp.exe" : "yt-dlp");
const FFMPEG = join(APP_DIR, IS_WIN ? "ffmpeg.exe" : "ffmpeg");
const SPOTDL = join(APP_DIR, IS_WIN ? "spotdl.exe" : "spotdl");
const LOG_FILE = join(APP_DIR, "grabber.log");
const SETTINGS_FILE = join(APP_DIR, "settings.json");
const DEFAULT_DIR = join(HOME, IS_WIN ? "Videos" : "Movies", "Video Downloader");

const YTDLP_URL = IS_WIN
  ? "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
  : "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos"; // universal binary
const FFMPEG_ZIP_URL = IS_WIN
  ? "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"
  : `https://ffmpeg.martin-riedl.de/redirect/latest/macos/${IS_ARM ? "arm64" : "amd64"}/release/ffmpeg.zip`;
// spotdl asset names contain the version, so we look them up through the GitHub API
const SPOTDL_RELEASE_API = "https://api.github.com/repos/spotDL/spotify-downloader/releases/latest";
const SPOTDL_ASSET = IS_WIN ? /win32\.exe$/ : /-darwin$/;

const THUMB_ARGS = ["--embed-thumbnail", "--convert-thumbnails", "jpg", "--embed-metadata"];
const AUDIO_EXT: Record<string, string> = { mp3: "mp3", aac: "m4a", opus: "opus" }; // AAC lives in .m4a (supports cover art)
const BITRATE: Record<string, string> = { high: "320K", medium: "192K", low: "128K" };
const LIMIT_RE = /^\d+(\.\d+)?[KkMmGg]?$/; // what yt-dlp --limit-rate accepts: 2M, 500K, 1.5M ...
const HISTORY_FILE = join(APP_DIR, "history.json");
const APP_PREFS = { parallel: 3, subfolders: true, dupes: "skip", subs: false, embedSubs: false, thumbs: true, meta: true, history: true,
  tmpl: "%(title)s.%(ext)s", temp: "", sleep: true, proxy: false, ptype: "http", phost: "", pport: "", puser: "", ppass: "",
  timeout: 30, retries: 3, cookies: "none", autoUpdate: true, startup: false, minimized: false, tray: false,
  nDone: true, nFail: true, nSub: true, nSound: false, autoDownload: false, confirmDel: true };
const BROWSERS = ["chrome", "edge", "firefox", "brave", "opera", "vivaldi"];
const DEFAULT_PREFS = { vformat: "mp4", aformat: "aac", quality: "1080p", abitrate: "high" };

const setup = { state: "working" as "working" | "ready" | "error", message: "Starting…", percent: 0, hasSpotdl: false };

type Job = {
  id: string; url: string; title: string; thumbnail: string | null; duration: number | null;
  source: "youtube" | "spotify"; vformat: string; aformat: string; quality: string; abitrate: string; dir: string;
  status: "queued" | "downloading" | "paused" | "done" | "error";
  progress: number; speed: string; eta: string; error: string; auto: boolean; file: string; folder: string;
};
const jobs = new Map<string, Job>();
let trayMsg = "", lastUiPoll = 0, tray: Deno.ChildProcess | null = null, parentPid = 0;
const procs = new Map<string, Deno.ChildProcess>();
// macOS lifecycle state (the engine is a long-lived background process; window processes come and go)
let quitting = false;        // a shutdown has begun: refuse new work, never restart the tray
let windowPid = 0;           // macOS: the window process that currently owns this engine (0 = no window open)
let trayGaveUp = false;      // macOS: the menu-bar helper keeps crashing and was abandoned
let caffeinate: Deno.ChildProcess | null = null;   // macOS: keeps the Mac awake while downloading

const settings = {
  dir: "", speed: "unlimited", speedMedium: "2M", speedSlow: "500K", checkMinutes: 60,
  defaults: { ...DEFAULT_PREFS },
  prefs: { ...APP_PREFS } as Record<string, any>,
  channels: [] as { url: string; name: string; seen: string[]; last: number }[],
};

const SPLASH_HTML = `<!DOCTYPE html><html><body style="margin:0;background:#09090b;color:#e4e4e7;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh">
<div style="width:380px;text-align:center"><h2 style="margin:0 0 6px">Video Downloader</h2>
<p id="m" style="color:#a1a1aa;font-size:14px;margin:0 0 16px">Starting…</p>
<div style="height:8px;background:#27272a;border-radius:99px;overflow:hidden"><div id="b" style="height:100%;width:0;background:linear-gradient(90deg,#8b5cf6,#d946ef);transition:width .3s"></div></div>
<p style="color:#52525b;font-size:12px;margin-top:16px">First launch only: downloading the video tools.</p></div>
<script>
async function poll(){try{const s=await (await fetch('/api/setup-status')).json();
document.getElementById('m').textContent=s.message;document.getElementById('b').style.width=s.percent+'%';
if(s.state==='ready'){location.reload();return;}
if(s.state==='error'){document.getElementById('m').style.color='#f87171';return;}}catch(e){}
setTimeout(poll,400);}poll();</script></body></html>`;

const PS_FOLDER_DIALOG = `Add-Type -AssemblyName System.Windows.Forms;
$o = New-Object System.Windows.Forms.Form -Property @{TopMost=$true};
$f = New-Object System.Windows.Forms.FolderBrowserDialog; $f.Description='Choose download folder'; $f.ShowNewFolderButton=$true;
if ($f.ShowDialog($o) -eq 'OK') { [Console]::Out.Write($f.SelectedPath) }`;

// ===============================================================
// HELPERS
// ===============================================================
function log(message: string) {
  try {
    Deno.mkdirSync(APP_DIR, { recursive: true });
    Deno.writeTextFileSync(LOG_FILE, `[${new Date().toISOString()}] ${message}\n`, { append: true });
  } catch { /* logging must never crash the app */ }
}

function json(data: unknown, status = 200): Response {
  return new Response(JSON.stringify(data), { status, headers: { "Content-Type": "application/json" } });
}

async function exists(path: string): Promise<boolean> {
  try { await Deno.stat(path); return true; } catch { return false; }
}

// FLASHING CMD FIX (Windows): a --no-terminal exe has no console, so every console program it starts
// (yt-dlp, ffmpeg, powershell, taskkill) gets a brand-new VISIBLE one. We create our own console once,
// hide it, and every child inherits that hidden console instead. Runs first thing in both modes.
function hideConsoleOnWindows() {
  if (!IS_WIN) return;
  try {
    const k32 = Deno.dlopen("kernel32.dll", {
      AllocConsole: { parameters: [], result: "i32" },
      GetConsoleWindow: { parameters: [], result: "pointer" },
    });
    const u32 = Deno.dlopen("user32.dll", { ShowWindow: { parameters: ["pointer", "i32"], result: "i32" } });
    const created = k32.symbols.AllocConsole() !== 0; // 0 = we already had a console (e.g. started from a terminal)
    if (created) { const hwnd = k32.symbols.GetConsoleWindow(); if (hwnd) u32.symbols.ShowWindow(hwnd, 0); }
    log(`hideConsole: created=${created}`);
  } catch (e) { log(`hideConsole failed: ${e}`); }
}

const clampInt = (v: unknown, lo: number, hi: number, d: number) => { const n = Math.round(Number(v)); return Number.isFinite(n) ? Math.min(hi, Math.max(lo, n)) : d; };
function safeName(s: unknown) { return String(s ?? "").replace(/[<>:"/\\|?*\x00-\x1f]/g, "_").replace(/\.+$/, "").trim().slice(0, 80); }
// proxy / timeout / retries / browser cookies: used by every yt-dlp call
function commonArgs(): string[] {
  const p = settings.prefs, a = ["--socket-timeout", String(clampInt(p.timeout, 5, 300, 30)), "--retries", String(clampInt(p.retries, 0, 50, 3))];
  if (p.proxy && String(p.phost).trim()) {
    const cred = p.puser ? `${encodeURIComponent(p.puser)}${p.ppass ? ":" + encodeURIComponent(p.ppass) : ""}@` : "";
    const scheme = ["http", "https", "socks5"].includes(String(p.ptype).toLowerCase()) ? String(p.ptype).toLowerCase() : "http";
    a.push("--proxy", `${scheme}://${cred}${String(p.phost).trim()}${p.pport ? ":" + String(p.pport).trim() : ""}`);
  }
  if (BROWSERS.includes(p.cookies)) a.push("--cookies-from-browser", p.cookies);
  return a;
}
const psEncode = (script: string) => { const u = new Uint8Array(script.length * 2); for (let i = 0; i < script.length; i++) { const c = script.charCodeAt(i); u[2 * i] = c & 255; u[2 * i + 1] = c >> 8; } let b = ""; u.forEach((x) => b += String.fromCharCode(x)); return btoa(b); };
const runPs = (script: string, piped = false) => new Deno.Command("powershell.exe", { args: ["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-EncodedCommand", psEncode(script)], stdin: "null", stdout: "null", stderr: piped ? "piped" : "null" }).spawn();

// Windows balloon notification (only when the window is closed/hidden: otherwise the in-app toast is enough)
function notify(title: string, text: string, flag: string) {
  if (!settings.prefs[flag] || Date.now() - lastUiPoll < 3000) return;
  if (!IS_WIN) {   // macOS notification centre
    try { const q2 = (x: string) => x.replace(/[\\"]/g, " ").slice(0, 120); new Deno.Command("osascript", { args: ["-e", `display notification "${q2(text)}" with title "${q2(title)}"${settings.prefs.nSound ? ' sound name "Glass"' : ""}`], stdin: "null", stdout: "null", stderr: "null" }).spawn(); } catch (e) { log(`notify failed: ${e}`); }
    return;
  }
  const q = (x: string) => x.replace(/'/g, "''").slice(0, 120);
  try {
    runPs(`Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$n=New-Object System.Windows.Forms.NotifyIcon; $n.Icon=[System.Drawing.Icon]::ExtractAssociatedIcon('${q(Deno.execPath())}'); $n.Visible=$true
$n.ShowBalloonTip(6000,'${q(title)}','${q(text)}','Info'); ${settings.prefs.nSound ? "[System.Media.SystemSounds]::Asterisk.Play();" : ""} Start-Sleep 7; $n.Dispose()`);
  } catch (e) { log(`notify failed: ${e}`); }
}

// Background mode: a small hidden PowerShell process owns the tray icon (Open / Exit). Closing the window keeps downloads running.
// macOS: menu-bar icon (Open / Quit completely) drawn by a tiny JavaScript-for-Automation helper that ships with every Mac
function macTrayScript(): string {
  const exe = Deno.execPath(), bundle = exe.match(/^(.*\.app)\/Contents\/MacOS\//)?.[1] ?? "";
  return `ObjC.import('Cocoa');
const PORT = ${PORT}, BUNDLE = ${JSON.stringify(bundle)}, EXE = ${JSON.stringify(exe)};
const sa = Application.currentApplication(); sa.includeStandardAdditions = true;
const Q = String.fromCharCode(39), q = s => Q + String(s).split(Q).join(Q + '"' + Q + '"' + Q) + Q;
const sh = c => { try { return sa.doShellScript(c); } catch (e) { return null; } };
const app = $.NSApplication.sharedApplication; app.setActivationPolicy($.NSApplicationActivationPolicyAccessory);
let fails = 0;
ObjC.registerSubclass({ name: 'VDHandler', methods: {
  'openApp:': { types: ['void', ['id']], implementation: function (s) { sh(BUNDLE ? 'open ' + q(BUNDLE) : q(EXE) + ' >/dev/null 2>&1 &'); } },
  'quitApp:': { types: ['void', ['id']], implementation: function (s) { sh('curl -s -m 3 -X POST http://127.0.0.1:' + PORT + '/api/quit'); $.NSApp.terminate(null); } },
  'tick:': { types: ['void', ['id']], implementation: function (t) {
    const r = sh('curl -s -m 3 http://127.0.0.1:' + PORT + '/api/tray-msg');
    if (r === null || r === '') { fails++; if (fails >= 4) $.NSApp.terminate(null); return; }
    fails = 0; try { const m = JSON.parse(r).msg; if (m) sa.displayNotification(m, { withTitle: 'Video Downloader' }); } catch (e) {}
  } } } });
const item = $.NSStatusBar.systemStatusBar.statusItemWithLength($.NSVariableStatusItemLength);
try { const img = $.NSImage.alloc.initWithContentsOfFile(BUNDLE + '/Contents/Resources/icon.icns'); img.setSize($.NSMakeSize(18, 18)); item.button.image = img; } catch (e) { item.button.title = 'VD'; }
const h = $.VDHandler.alloc.init, menu = $.NSMenu.alloc.init;
const a = menu.addItemWithTitleActionKeyEquivalent('Open Video Downloader', 'openApp:', ''); a.target = h;
const b = menu.addItemWithTitleActionKeyEquivalent('Quit completely', 'quitApp:', ''); b.target = h;
item.menu = menu;
$.NSTimer.scheduledTimerWithTimeIntervalTargetSelectorUserInfoRepeats(2, h, 'tick:', null, true);
app.run;`;
}
function startTray() {
  if (tray || !(IS_WIN || IS_MAC)) return;
  if (IS_MAC) {
    try {
      const t = new Deno.Command("osascript", { args: ["-l", "JavaScript", "-e", macTrayScript()], stdin: "null", stdout: "null", stderr: "piped" }).spawn();
      tray = t; log("tray: started (menu bar)");
      (async () => { try { for await (const c of t.stderr) log(`tray: ${new TextDecoder().decode(c).trim()}`); } catch { /* closed */ } })();
      // `tray === t` is false when stopTray() removed it on purpose (or a newer helper replaced it): only a surprise exit is restarted
      t.status.then((st) => { log(`tray: exited (${st.code})`); if (tray === t) { tray = null; restartTraySoon(); } }).catch(() => { if (tray === t) { tray = null; restartTraySoon(); } });
    } catch (e) { log(`tray failed: ${e}`); tray = null; restartTraySoon(); }
    return;
  }
  try {
    tray = runPs(`Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$exe='${Deno.execPath().replace(/'/g, "''")}'
$n=New-Object System.Windows.Forms.NotifyIcon; $n.Icon=[System.Drawing.Icon]::ExtractAssociatedIcon($exe); $n.Text='Video Downloader'; $n.Visible=$true
$m=New-Object System.Windows.Forms.ContextMenuStrip; $open=$m.Items.Add('Open Video Downloader'); $quit=$m.Items.Add('Exit completely')
$open.add_Click({ Start-Process -FilePath $exe }); $n.add_DoubleClick({ Start-Process -FilePath $exe })
$quit.add_Click({ try { Invoke-WebRequest -UseBasicParsing -Method Post -Uri 'http://127.0.0.1:${PORT}/api/quit' | Out-Null } catch {}; $n.Visible=$false; [System.Windows.Forms.Application]::Exit() })
$n.ContextMenuStrip=$m
$script:fails=0; $t=New-Object System.Windows.Forms.Timer; $t.Interval=2000
$t.add_Tick({ try { $r = Invoke-RestMethod -Uri 'http://127.0.0.1:${PORT}/api/tray-msg'; $script:fails=0; if ($r.msg) { $n.ShowBalloonTip(4000,'Video Downloader',$r.msg,'Info') } } catch { $script:fails++; if ($script:fails -ge 4) { $n.Visible=$false; [System.Windows.Forms.Application]::Exit() } } })
$t.Start(); [System.Windows.Forms.Application]::Run()`, true);
    const t = tray; log("tray: started");
    (async () => { try { for await (const c of t.stderr) log(`tray error: ${new TextDecoder().decode(c).trim()}`); } catch { /* closed */ } })();
    t.status.then((st) => { log(`tray: exited (${st.code})`); tray = null; }).catch(() => { tray = null; });
  } catch (e) { log(`tray failed: ${e}`); tray = null; }
}
async function stopTray(wait = false) { if (tray) { const t = tray; tray = null; await killTree(t, wait); } }

// macOS: the menu-bar icon is what lets the user reach a windowless engine, so if its helper dies unexpectedly (and background mode
// is still on) it is started again. At most 5 restarts per minute so a broken helper cannot loop forever.
const trayRestarts: number[] = [];
function restartTraySoon() {
  if (!IS_MAC || quitting || !settings.prefs.tray) return;
  const now = Date.now();
  while (trayRestarts.length && now - trayRestarts[0] > 60000) trayRestarts.shift();
  if (trayRestarts.length >= 5) { trayGaveUp = true; log("tray: giving up, the menu-bar helper keeps exiting"); return; }
  trayRestarts.push(now);
  setTimeout(() => { if (!quitting && settings.prefs.tray && !tray) startTray(); }, 2000);
}

// ---- macOS: who owns the engine? ----
// The engine (this process, started with --server) outlives its window. A window process registers itself here; when it goes away
// (red close button, Cmd+Q, crash: whatever the cause) the ENGINE decides what happens: keep running if background mode is on,
// otherwise shut everything down. Nothing depends on the window process still being alive to do that.
// Returns true when the engine keeps running.
function windowGone(pid: number): boolean {
  if (pid && windowPid && pid !== windowPid) return true;      // a stale report from an older window: the current one is still open
  windowPid = 0;
  if (quitting) return false;
  if (settings.prefs.tray) {
    trayMsg = "Video Downloader is still running in the background. Click this menu-bar icon to reopen it or quit.";
    trayGaveUp = false; if (!tray) startTray();
    log("window closed: engine keeps running in the background");
    return true;
  }
  void shutdownAll("window closed and background mode is off");
  return false;
}
let watchdogBusy = false;
async function macWatchdog() {
  if (watchdogBusy || quitting) return; watchdogBusy = true;
  try {
    if (windowPid && !(await isOurWindow(windowPid))) { log(`window process ${windowPid} is gone`); windowGone(windowPid); }
    // No window and no way to reach the engine (the menu-bar helper was abandoned): finish what is running, then exit instead of lingering invisibly
    if (!quitting && trayGaveUp && !windowPid && ![...jobs.values()].some((j) => j.status === "downloading" || j.status === "queued")) void shutdownAll("no window, no menu-bar icon and nothing to download");
  } finally { watchdogBusy = false; }
}
// "Prevent sleep while downloading" on macOS: caffeinate exits by itself when the engine does (-w)
function macSleepGuard() {
  const want = !quitting && settings.prefs.sleep && [...jobs.values()].some((j) => j.status === "downloading");
  if (want && !caffeinate) {
    try {
      const c = new Deno.Command("caffeinate", { args: ["-i", "-w", String(Deno.pid)], stdin: "null", stdout: "null", stderr: "null" }).spawn();
      caffeinate = c; c.status.then(() => { if (caffeinate === c) caffeinate = null; }).catch(() => { if (caffeinate === c) caffeinate = null; });
    } catch (e) { log(`sleep guard failed: ${e}`); }
  } else if (!want && caffeinate) { const c = caffeinate; caffeinate = null; try { c.kill("SIGTERM"); } catch { /* gone */ } }
}

// Launch at startup (Windows: current-user Run key)
async function setStartup(on: boolean) {
  if (!IS_WIN) return;
  const key = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
  try {
    const args = on ? ["add", key, "/v", "VideoDownloader", "/t", "REG_SZ", "/d", `"${Deno.execPath()}" --startup`, "/f"] : ["delete", key, "/v", "VideoDownloader", "/f"];
    await new Deno.Command("reg.exe", { args, stdout: "null", stderr: "null" }).output();
  } catch (e) { log(`startup setting failed: ${e}`); }
}

function saveHistory() {
  try { Deno.writeTextFileSync(HISTORY_FILE, JSON.stringify([...jobs.values()].filter((j) => j.status === "done").slice(-200))); } catch (e) { log(`history: ${e}`); }
}
function loadHistory() {
  try { for (const j of JSON.parse(Deno.readTextFileSync(HISTORY_FILE)) as Job[]) jobs.set(j.id, { ...j, status: "done", progress: 100 }); } catch { /* none yet */ }
}

// "Open file" / "Show in folder" for a finished download
function openInShell(path: string, reveal: boolean) {
  const args = IS_WIN ? (reveal ? [`/select,${path}`] : [path]) : (reveal ? ["-R", path] : [path]);
  new Deno.Command(IS_WIN ? "explorer.exe" : "open", { args, stdin: "null", stdout: "null", stderr: "null" }).spawn();
}

async function updateYtdlp(): Promise<string> {
  const r = await new Deno.Command(YTDLP, { args: ["-U"], stdout: "piped", stderr: "piped" }).output();
  const out = (new TextDecoder().decode(r.stdout) + new TextDecoder().decode(r.stderr)).trim().split("\n").filter(Boolean);
  return out.at(-1) ?? "Done";
}

// ---- unix process helpers (macOS) ----
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const psOut = async (args: string[]) => {
  try { const r = await new Deno.Command("ps", { args, stdin: "null", stdout: "piped", stderr: "null" }).output(); return new TextDecoder().decode(r.stdout); } catch { return ""; }
};
// Every descendant of `root` (children, grandchildren ...). yt-dlp_macos is a PyInstaller launcher that starts the real
// yt-dlp, which in turn starts ffmpeg, so killing only direct children (the old `pkill -P`) left ffmpeg running.
async function descendantPids(root: number): Promise<number[]> {
  const kids = new Map<number, number[]>();
  for (const line of (await psOut(["-A", "-o", "pid=,ppid="])).split("\n")) {
    const m = line.trim().match(/^(\d+)\s+(\d+)$/); if (!m) continue;
    const ppid = Number(m[2]); const list = kids.get(ppid) ?? []; list.push(Number(m[1])); kids.set(ppid, list);
  }
  const out: number[] = [], stack = [root];
  while (stack.length) for (const k of kids.get(stack.pop()!) ?? []) { out.push(k); stack.push(k); }
  return out;
}
async function anyAlive(pids: number[]): Promise<boolean> {
  if (!pids.length) return false;
  return (await psOut(["-p", pids.join(","), "-o", "pid=,stat="])).split("\n").some((l) => l.trim() && !/\sZ/.test(l));   // zombies are dead
}
// Is `pid` alive AND one of our own window processes (same executable, not the --server engine)? Guards against recycled PIDs.
async function isOurWindow(pid: number): Promise<boolean> {
  if (!pid || pid === Deno.pid) return false;
  const line = (await psOut(["-p", String(pid), "-o", "stat=,args="])).trim();
  return !!line && !/^Z/.test(line) && line.includes(basename(Deno.execPath())) && !line.includes("--server");
}
async function killUnixTree(pid: number, wait: boolean) {
  const pids = [...(await descendantPids(pid)).reverse(), pid];   // snapshot first (children get re-parented once their parent dies), leaves first
  for (const p of pids) { try { Deno.kill(p, "SIGTERM"); } catch { /* already gone */ } }
  const finish = async () => {
    for (let i = 0; i < 15; i++) { await sleep(200); if (!(await anyAlive(pids))) return; }
    for (const p of pids) { try { Deno.kill(p, "SIGKILL"); } catch { /* gone */ } }   // ignored SIGTERM: force it
  };
  if (wait) await finish(); else void finish();
}

// Kill a process AND its children (yt-dlp on Windows is a launcher + a real process; it also starts ffmpeg).
// wait=true (shutdown): don't return until the whole tree is really gone (macOS escalates to SIGKILL after 3s).
async function killTree(child: Deno.ChildProcess, wait = false) {
  try {
    if (IS_WIN) await new Deno.Command("taskkill", { args: ["/PID", String(child.pid), "/T", "/F"], stdout: "null", stderr: "null" }).output();
    else await killUnixTree(child.pid, wait);
  } catch { /* already gone */ }
}

// Orderly exit of the whole app (the "Quit completely" path). Safe to call more than once.
let shutdownPromise: Promise<void> | null = null;
function shutdownAll(reason: string): Promise<void> {
  quitting = true;                                  // 1. stop accepting new downloads (HTTP gate, pump() and the channel poller check this)
  return shutdownPromise ??= (async () => {
    log(`shutdown: ${reason}`);
    setTimeout(() => Deno.exit(0), 10000);          // never hang: whatever is left after 10s is not worth waiting for
    try {
      const running = [...procs.values()]; procs.clear();
      await Promise.all(running.map((c) => killTree(c, true)));                  // 2. yt-dlp / spotDL and their ffmpeg children
      if (caffeinate) { const c = caffeinate; caffeinate = null; try { c.kill("SIGTERM"); } catch { /* gone */ } }
      await stopTray(true);                                                     // 3. menu-bar icon
      if (IS_WIN) {                                                             // 4. the window process
        if (parentPid) await new Deno.Command("taskkill", { args: ["/PID", String(parentPid), "/T", "/F"], stdout: "null", stderr: "null" }).output().catch(() => {});
      } else if (windowPid && await isOurWindow(windowPid)) {
        const wp = windowPid; windowPid = 0;
        try { Deno.kill(wp, "SIGTERM"); } catch { /* gone */ }
        for (let i = 0; i < 10 && await isOurWindow(wp); i++) await sleep(150);
        if (await isOurWindow(wp)) { try { Deno.kill(wp, "SIGKILL"); } catch { /* gone */ } }
      }
    } catch (e) { log(`shutdown error: ${e}`); }
    Deno.exit(0);                                                               // 5. the engine itself
  })();
}

function saveSettings() { try { Deno.writeTextFileSync(SETTINGS_FILE, JSON.stringify(settings, null, 2)); } catch (e) { log(`save settings: ${e}`); } }
function loadSettings() {
  try {
    const saved = JSON.parse(Deno.readTextFileSync(SETTINGS_FILE));
    Object.assign(settings, saved);
    settings.prefs = { ...APP_PREFS, ...(saved.prefs ?? {}) };
    // Older versions stored a different "defaults" shape: merge over the current defaults
    settings.defaults = { ...DEFAULT_PREFS, ...(saved.defaults ?? {}) };
    delete (settings.defaults as any).vbitrate; // removed option from older settings files
  } catch { /* first run */ }
}

// ===============================================================
// SETUP: yt-dlp + ffmpeg + spotdl for this OS / CPU
// ===============================================================
function setStatus(message: string, percent = setup.percent) {
  setup.message = message; setup.percent = percent;
  try { Deno.stdout.writeSync(new TextEncoder().encode(`\r${message}            `)); } catch { /* no console */ }
}

async function downloadFile(url: string, dest: string, label: string) {
  const res = await fetch(url, { redirect: "follow" });
  if (!res.ok || !res.body) throw new Error(`Download of ${label} failed (HTTP ${res.status})`);
  const total = Number(res.headers.get("content-length")) || 0;
  let received = 0;
  const counter = new TransformStream<Uint8Array, Uint8Array>({
    transform(chunk, controller) {
      received += chunk.length;
      const pct = total ? Math.round((received / total) * 100) : 0;
      setStatus(`Downloading ${label}… ${total ? pct + "%" : (received / 1048576).toFixed(0) + " MB"}`, pct);
      controller.enqueue(chunk);
    },
  });
  const file = await Deno.open(dest + ".part", { write: true, create: true, truncate: true });
  await res.body.pipeThrough(counter).pipeTo(file.writable);
  await Deno.rename(dest + ".part", dest);
}

async function findFile(dir: string, name: string): Promise<string | null> {
  for await (const entry of Deno.readDir(dir)) {
    const full = join(dir, entry.name);
    if (entry.isFile && entry.name.toLowerCase() === name) return full;
    if (entry.isDirectory) { const f = await findFile(full, name); if (f) return f; }
  }
  return null;
}

async function ensureTools() {
  await Deno.mkdir(APP_DIR, { recursive: true });

  if (!(await exists(YTDLP))) {
    await downloadFile(YTDLP_URL, YTDLP, "yt-dlp");
    if (!IS_WIN) await Deno.chmod(YTDLP, 0o755);
  }

  if (!(await exists(FFMPEG))) {
    const zipPath = join(APP_DIR, "ffmpeg.zip"), extractDir = join(APP_DIR, "ffmpeg_tmp");
    await downloadFile(FFMPEG_ZIP_URL, zipPath, "ffmpeg");
    setStatus("Unpacking ffmpeg…", 100);
    await Deno.mkdir(extractDir, { recursive: true });
    const untar = await new Deno.Command("tar", { args: ["-xf", zipPath, "-C", extractDir], stdout: "null", stderr: "piped" }).output();
    if (!untar.success) throw new Error("Could not unpack ffmpeg: " + new TextDecoder().decode(untar.stderr));
    const found = await findFile(extractDir, IS_WIN ? "ffmpeg.exe" : "ffmpeg");
    if (!found) throw new Error("ffmpeg was not found inside the downloaded archive");
    await Deno.copyFile(found, FFMPEG);
    if (!IS_WIN) await Deno.chmod(FFMPEG, 0o755);
    await Deno.remove(zipPath).catch(() => {});
    await Deno.remove(extractDir, { recursive: true }).catch(() => {});
  }

  // spotdl is OPTIONAL: if it fails, YouTube downloads still work and Spotify links report an error
  try {
    if (!(await exists(SPOTDL))) {
      setStatus("Looking up spotDL…", 0);
      const rel = await (await fetch(SPOTDL_RELEASE_API, { headers: { "User-Agent": "Grabber" } })).json();
      const asset = rel.assets?.find((a: any) => SPOTDL_ASSET.test(a.name));
      if (!asset) throw new Error("no spotdl build found for this OS");
      await downloadFile(asset.browser_download_url, SPOTDL, "spotDL");
      if (!IS_WIN) await Deno.chmod(SPOTDL, 0o755);
    }
    setup.hasSpotdl = true;
  } catch (e) { log(`spotdl unavailable: ${e}`); }
}

// ===============================================================
// METADATA (YouTube, channels, Spotify)
// ===============================================================
const SPOTIFY_RE = /open\.spotify\.com\/(track|playlist|album)\/|^spotify:(track|playlist|album):/;
const CHANNEL_RE = /youtube\.com\/(@[^/?#]+|channel\/[^/?#]+|c\/[^/?#]+|user\/[^/?#]+)(\/(videos|shorts|streams|featured))?\/?$/;
const channelBase = (u: string) => u.replace(/[?#].*$/, "").replace(/\/(videos|shorts|streams|featured)\/?$/, "").replace(/\/$/, "");

async function runYtdlp(args: string[]) {
  const r = await new Deno.Command(YTDLP, { args: [...commonArgs(), ...args], stdout: "piped", stderr: "piped" }).output();
  return { ok: r.code === 0, out: new TextDecoder().decode(r.stdout), err: new TextDecoder().decode(r.stderr).trim() };
}

// One JSON object per stdout line -> simplified videos
function toVideos(out: string, fallbackUrl: string) {
  return out.split("\n").filter(Boolean).map((line) => {
    const e = JSON.parse(line);
    return {
      id: e.id, title: e.title, source: "youtube",
      url: e.webpage_url ?? e.url ?? fallbackUrl,
      thumbnail: e.thumbnail ?? e.thumbnails?.at(-1)?.url ?? null,
      duration: e.duration ?? null, playlist: e.playlist_title ?? e.playlist ?? null,
      heights: e.formats ? [...new Set(e.formats.map((f: any) => f.height).filter(Boolean))].sort((a: any, b: any) => b - a) : [],
    };
  });
}

type ChannelOpts = { content: "videos" | "shorts" | "both"; days: number; limit: number };

async function getMetadata(url: string, opts?: ChannelOpts) {
  try {
    if (SPOTIFY_RE.test(url)) return await getSpotify(url);

    if (CHANNEL_RE.test(url)) {
      const o = opts ?? { content: "videos", days: 0, limit: 30 };
      const tabs = o.content === "both" ? ["videos", "shorts"] : [o.content];
      let videos: any[] = [];
      for (const tab of tabs) {
        // A date filter needs real upload dates, which "flat" listings don't have (slower but accurate)
        const args = ["--dump-json", "--no-warnings", "--playlist-end", String(o.limit),
          ...(o.days ? ["--dateafter", `now-${o.days}days`] : ["--flat-playlist"]), `${channelBase(url)}/${tab}`];
        const r = await runYtdlp(args);
        if (!r.ok && !r.out) return { url, error: r.err };
        videos = videos.concat(toVideos(r.out, url));
      }
      return { url, isPlaylist: true, videos };
    }

    const r = await runYtdlp(["--dump-json", "--flat-playlist", "--no-warnings", url]);
    if (!r.ok) return { url, error: r.err };
    const videos = toVideos(r.out, url);
    return { url, isPlaylist: videos.length > 1, videos };
  } catch (e) { return { url, error: String(e) }; }
}

async function getSpotify(url: string) {
  if (!setup.hasSpotdl) return { url, error: "spotDL could not be installed, so Spotify links are unavailable." };
  const tmp = join(APP_DIR, `sp_${crypto.randomUUID()}.spotdl`);
  const r = await new Deno.Command(SPOTDL, { args: ["save", url, "--save-file", tmp], stdout: "null", stderr: "piped" }).output();
  if (!r.success) return { url, error: new TextDecoder().decode(r.stderr).trim().split("\n").slice(-2).join(" ") };
  const songs = JSON.parse(await Deno.readTextFile(tmp)); await Deno.remove(tmp).catch(() => {});
  const videos = songs.map((s: any) => ({
    id: s.song_id, source: "spotify", url: s.url, heights: [],
    title: `${s.artist ?? s.artists?.[0] ?? ""} - ${s.name}`, thumbnail: s.cover_url ?? null, duration: s.duration ?? null,
  }));
  return { url, isPlaylist: videos.length > 1, videos };
}

// ===============================================================
// JOB MANAGER (pause = kill the process, resume = start it again; yt-dlp continues the .part file)
// ===============================================================
const limitFor = () => ({ unlimited: "", medium: settings.speedMedium, slow: settings.speedSlow } as Record<string, string>)[settings.speed] ?? "";

// VIDEO and AUDIO are chosen separately, and either can be "none":
//   video none            -> audio only (extract + convert, with the chosen audio bitrate)
//   audio none            -> video only (no audio stream)
//   both set              -> video + audio merged into the video container (e.g. MP4/MKV/WebM video + Opus audio)
function ytdlpArgs(job: Job): string[] {
  const p = settings.prefs, lim = limitFor();
  let tmpl = String(p.tmpl || "%(title)s.%(ext)s").trim();
  if (/^[\\/]|\.\.|^[a-zA-Z]:/.test(tmpl)) tmpl = "%(title)s.%(ext)s";          // template must stay inside the save folder
  if (!/%\(ext\)s/.test(tmpl)) tmpl += ".%(ext)s";
  const outDir = p.subfolders && job.folder ? join(job.dir, job.folder) : job.dir;
  const audioOnly = job.vformat === "none";
  const subs = (p.subs || (p.embedSubs && !audioOnly)) ? ["--write-subs", "--write-auto-subs", "--sub-langs", "en.*,en", ...(p.embedSubs && !audioOnly ? ["--embed-subs"] : [])] : [];
  const meta = p.meta ? ["--embed-metadata"] : [];
  const thumb = p.thumbs ? ["--embed-thumbnail", "--convert-thumbnails", "jpg"] : [];
  const base = ["--newline", "--no-playlist", "--ffmpeg-location", FFMPEG, "-o", join(outDir, tmpl), ...commonArgs(), ...subs,
    p.dupes === "overwrite" ? "--force-overwrites" : "--no-overwrites",
    ...(p.temp && isAbsolute(String(p.temp)) ? ["--paths", `temp:${p.temp}`] : []),
    ...(lim ? ["--limit-rate", lim] : [])];

  if (audioOnly) {
    return [...base, "-x", "--audio-format", AUDIO_EXT[job.aformat] ?? "mp3", "--audio-quality", BITRATE[job.abitrate] ?? "320K", ...thumb, ...meta, job.url];
  }

  const h = job.quality === "4K" ? 2160 : parseInt(job.quality) || 1080;
  const vf = `[height<=${h}]`;
  const vpref = job.vformat === "mp4" ? "[vcodec^=avc]" : job.vformat === "webm" ? "[ext=webm]" : "";
  const apick = job.aformat === "opus" ? "[acodec=opus]" : job.aformat === "aac" ? "[ext=m4a]" : "";
  const container = job.vformat === "webm" && job.aformat === "aac" ? "mkv" : job.vformat;
  const merge = job.aformat === "none" ? ["--remux-video", container] : ["--merge-output-format", container];
  const sel = job.aformat === "none" ? `bv${vf}${vpref}/bv${vf}/bv*${vf}/b${vf}` : `bv*${vf}${vpref}+ba${apick}/bv*${vf}+ba/b${vf}`;
  return [...base, "-f", sel, ...merge, ...(container === "webm" ? [] : thumb), ...meta, job.url];
}

function spotdlArgs(job: Job): string[] {
  return ["download", job.url, "--output", join(job.dir, "{artists} - {title}.{output-ext}"), "--ffmpeg", FFMPEG,
    "--format", AUDIO_EXT[job.aformat] ?? "mp3", "--bitrate", (BITRATE[job.abitrate] ?? "320K").toLowerCase()];
}

// "[download]  45.3% of 120MiB at 3.2MiB/s ETA 00:23"
function parseProgress(line: string) {
  const m = line.match(/\[download\]\s+(\d+(?:\.\d+)?)%(?:.*?\sat\s+(\S+))?(?:\s+ETA\s+(\S+))?/);
  return m ? { percent: parseFloat(m[1]), speed: m[2] ?? "", eta: m[3] ?? "" } : null;
}

// A speed limit is a TOTAL limit: with one active download yt-dlp's --limit-rate is exact, so a limited queue runs one at a time.
const maxParallel = () => (limitFor() ? 1 : clampInt(settings.prefs.parallel, 1, 6, MAX_PARALLEL));
// Called when the speed setting changes: restart running downloads so the new limit applies immediately (yt-dlp resumes the .part file)
async function restartRunning() {
  for (const job of jobs.values()) {
    if (job.status !== "downloading") continue;
    const c = procs.get(job.id); procs.delete(job.id); job.status = "queued"; job.speed = ""; job.eta = "";
    if (c) await killTree(c);
  }
  pump();
}
function pump() {
  if (quitting) return;
  let active = [...jobs.values()].filter((j) => j.status === "downloading").length;
  for (const job of jobs.values()) {
    if (active >= maxParallel()) break;
    if (job.status === "queued") { active++; runJob(job); }
  }
}

async function runJob(job: Job) {
  job.status = "downloading"; job.error = "";
  const spotify = job.source === "spotify";
  try {
    if (!isAbsolute(job.dir)) throw new Error(`Save folder must be a full path, e.g. ${DEFAULT_DIR}`);
    await Deno.mkdir(job.dir, { recursive: true });
    const child = new Deno.Command(spotify ? SPOTDL : YTDLP, {
      args: spotify ? spotdlArgs(job) : ytdlpArgs(job), stdout: "piped", stderr: "piped",
    }).spawn();
    procs.set(job.id, child);
    const errText = new Response(child.stderr).text(); // drain stderr so the process never blocks on a full pipe

    if (spotify) { job.progress = Math.max(job.progress, 30); job.speed = "spotDL…"; }
    const reader = child.stdout.pipeThrough(new TextDecoderStream()).getReader();
    let buffer = "";
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      buffer += value;
      const lines = buffer.split(/\r?\n/); buffer = lines.pop() ?? "";
      for (const line of lines) {
        const fm = line.match(/^\[(?:download|ExtractAudio)\] Destination: (.+)$/) ?? line.match(/^\[VideoRemuxer\].*Destination: (.+)$/) ?? line.match(/^\[Merger\] Merging formats into "(.+)"$/) ?? line.match(/^\[download\] (.+) has already been downloaded$/);
        if (fm) job.file = fm[1].trim();
        const p = parseProgress(line);
        if (p) { job.progress = Math.max(job.progress, Math.min(99, p.percent)); job.speed = p.speed; job.eta = p.eta; }
      }
    }
    const status = await child.status, err = await errText;
    if (procs.get(job.id) !== child) return; // paused or removed while running: that code path owns the state
    procs.delete(job.id);
    if (status.success) { job.status = "done"; job.progress = 100; job.speed = ""; job.eta = ""; if (settings.prefs.history) saveHistory(); notify("Download complete", job.title, "nDone"); }
    else { job.status = "error"; job.error = err.trim().split("\n").slice(-2).join(" ") || "Download failed"; notify("Download failed", job.title, "nFail"); }
  } catch (e) {
    job.status = "error"; job.error = e instanceof Error ? e.message : String(e);
  }
  pump();
}

function createJob(v: Partial<Job> & { url: string }, auto = false): Job {
  const d = settings.defaults;
  const job: Job = {
    id: crypto.randomUUID(), url: v.url, title: v.title || v.url, thumbnail: v.thumbnail ?? null, duration: v.duration ?? null,
    source: v.source === "spotify" ? "spotify" : "youtube",
    vformat: v.source === "spotify" ? "none" : v.vformat || d.vformat, aformat: v.aformat || d.aformat,
    quality: v.quality || d.quality, abitrate: v.abitrate || d.abitrate,
    dir: v.dir || settings.dir || DEFAULT_DIR,
    status: "queued", progress: 0, speed: "", eta: "", error: "", auto, file: "", folder: safeName(v.folder),
  };
  jobs.set(job.id, job);
  return job;
}

async function jobAction(action: string, id?: string) {
  const targets = id ? [jobs.get(id)].filter(Boolean) as Job[] : [...jobs.values()];
  for (const job of targets) {
    const child = procs.get(job.id);
    if (action === "pause" && (job.status === "downloading" || job.status === "queued")) {
      job.status = "paused"; job.speed = ""; job.eta = "";
      procs.delete(job.id);                // delete first so runJob knows this was a deliberate pause
      if (child) await killTree(child);
    } else if (action === "resume" && job.status === "paused") {
      job.status = "queued";
    } else if (action === "remove") {
      procs.delete(job.id); jobs.delete(job.id);
      if (child) await killTree(child);
    } else if (action === "clear-done" && (job.status === "done" || job.status === "error")) {
      jobs.delete(job.id);
    }
  }
  pump();
}

// ===============================================================
// SUBSCRIPTIONS (followed channels)
// ===============================================================
async function flatList(url: string, n: number) {
  const r = await runYtdlp(["--flat-playlist", "--dump-json", "--no-warnings", "--playlist-end", String(n), url]);
  return r.out.split("\n").filter(Boolean).map((l) => JSON.parse(l));
}

async function addChannel(rawUrl: string) {
  const url = channelBase(rawUrl.trim());
  if (!CHANNEL_RE.test(url)) throw new Error("That doesn't look like a YouTube channel link (e.g. https://youtube.com/@name)");
  if (settings.channels.some((c) => c.url === url)) throw new Error("Already following this channel");
  const entries = await flatList(`${url}/videos`, 30);
  if (!entries.length) throw new Error("Could not read that channel");
  // Everything already uploaded counts as "seen": we only auto-download videos uploaded from now on
  settings.channels.push({ url, name: entries[0].channel ?? entries[0].uploader ?? url, seen: entries.map((e) => e.id), last: Date.now() });
  saveSettings();
}

let polling = false;
async function pollChannels() {
  if (polling || quitting || setup.state !== "ready") return;
  polling = true;
  try {
    for (const ch of settings.channels) {
      if (Date.now() - ch.last < settings.checkMinutes * 60000) continue;
      ch.last = Date.now();
      const fresh = (await flatList(`${ch.url}/videos`, 10)).filter((e) => !ch.seen.includes(e.id)).reverse(); // oldest first
      for (const e of fresh) {
        createJob({ url: e.webpage_url ?? e.url ?? `https://www.youtube.com/watch?v=${e.id}`, title: e.title, thumbnail: e.thumbnails?.at(-1)?.url, duration: e.duration }, true);
        ch.seen.push(e.id);
      }
      ch.seen = ch.seen.slice(-500);
      if (fresh.length) { log(`Channel ${ch.name}: ${fresh.length} new video(s)`); notify("New uploads", `${ch.name}: ${fresh.length} new video(s)`, "nSub"); }
      saveSettings(); pump();
    }
  } catch (e) { log(`poll error: ${e}`); } finally { polling = false; }
}

// ===============================================================
// FILE SIZE ESTIMATE (yt-dlp -J, cached per link; the same selection rules as the real download)
// ===============================================================
const infoCache = new Map<string, any>();
const infoWaiters: (() => void)[] = [];
let infoSlots = 0;

async function getInfo(url: string) {
  if (infoCache.has(url)) return infoCache.get(url);
  while (infoSlots >= 3) await new Promise<void>((r) => infoWaiters.push(r)); // at most 3 lookups at once
  infoSlots++;
  try {
    if (infoCache.has(url)) return infoCache.get(url);
    const r = await runYtdlp(["-J", "--no-playlist", "--no-warnings", url]);
    let info = null;
    if (r.ok) {
      const j = JSON.parse(r.out); // keep only the fields we need, the full JSON is big
      info = { duration: j.duration ?? 0, formats: (j.formats ?? []).map((f: any) => ({
        height: f.height, tbr: f.tbr, abr: f.abr, vcodec: f.vcodec, acodec: f.acodec, ext: f.ext, filesize: f.filesize, filesize_approx: f.filesize_approx })) };
    }
    infoCache.set(url, info);
    return info;
  } finally { infoSlots--; infoWaiters.shift()?.(); }
}

// filesize, else filesize_approx, else bitrate x duration (kbit/s * 125 = bytes per second)
const fmtBytes = (f: any, dur: number) => f.filesize ?? f.filesize_approx ?? ((f.tbr ?? f.abr ?? 0) * 125 * dur);

function estimateBytes(info: any, o: any): number | null {
  const dur: number = info.duration, fm: any[] = info.formats;
  if (o.vformat === "none") { // audio-only is re-encoded, so the size follows the chosen bitrate
    const abr = parseInt(BITRATE[o.abitrate] ?? "320");
    return dur ? abr * 125 * dur : null;
  }
  const h = o.quality === "4K" ? 2160 : parseInt(o.quality) || 1080;
  const videoOnly = fm.filter((f) => f.vcodec && f.vcodec !== "none" && (!f.acodec || f.acodec === "none"));
  let pool = videoOnly.length ? videoOnly : fm.filter((f) => f.vcodec && f.vcodec !== "none"); // some sites only offer combined files
  const fit = pool.filter((f) => (f.height ?? 0) <= h); if (fit.length) pool = fit;
  const pref = pool.filter((f) => o.vformat === "mp4" ? String(f.vcodec).startsWith("avc") : o.vformat === "webm" ? f.ext === "webm" : true);
  if (pref.length) pool = pref;
  const video = [...pool].sort((a, b) => (b.height ?? 0) - (a.height ?? 0) || (b.tbr ?? 0) - (a.tbr ?? 0))[0];
  if (!video) return null;
  let total = fmtBytes(video, dur);

  if (o.aformat !== "none" && videoOnly.length) { // combined files already contain their audio
    let audios = fm.filter((f) => f.acodec && f.acodec !== "none" && (!f.vcodec || f.vcodec === "none"));
    const want = o.aformat === "opus" ? audios.filter((f) => String(f.acodec).startsWith("opus")) : o.aformat === "aac" ? audios.filter((f) => f.ext === "m4a") : [];
    if (want.length) audios = want;
    const audio = [...audios].sort((a, b) => (b.abr ?? 0) - (a.abr ?? 0))[0];
    if (audio) total += fmtBytes(audio, dur);
  }
  return total || null;
}

// ===============================================================
// NATIVE FOLDER PICKER
// ===============================================================
async function browseFolder(): Promise<string | null> {
  const cmd = IS_WIN
    ? new Deno.Command("powershell.exe", { args: ["-NoProfile", "-STA", "-Command", PS_FOLDER_DIALOG], stdout: "piped", stderr: "null" })
    : new Deno.Command("osascript", { args: ["-e", 'POSIX path of (choose folder with prompt "Choose download folder")'], stdout: "piped", stderr: "null" });
  const r = await cmd.output();
  let p = new TextDecoder().decode(r.stdout).trim();
  if (!r.success || !p) return null; // user cancelled
  if (p.length > 3 && /[\\/]$/.test(p)) p = p.slice(0, -1);
  return p;
}

// ===============================================================
// HTTP SERVER
// ===============================================================
async function runServer() {
  log("Server starting");
  hideConsoleOnWindows();
  // Only one engine may own the port. A second one (two windows racing to start it) exits quietly instead of "crashing".
  try { Deno.listen({ hostname: "127.0.0.1", port: PORT }).close(); }
  catch (e) { if (e instanceof Deno.errors.AddrInUse) { log(`Port ${PORT} is already in use (another engine is running): this engine exits`); Deno.exit(0); } }
  if (IS_MAC && parentPid) windowPid = parentPid;   // the window that started us owns us until it says otherwise
  if (!IS_WIN) for (const sig of ["SIGTERM", "SIGINT", "SIGHUP"] as const) { try { Deno.addSignalListener(sig, () => { void shutdownAll(`signal ${sig}`); }); } catch { /* not supported */ } }
  loadSettings();
  if (settings.prefs.history) loadHistory();

  Deno.serve({
    port: PORT, hostname: "127.0.0.1",
    onListen: () => log(`Listening on port ${PORT}`),
    onError: (e) => { log(`Request error: ${e}`); return json({ error: String(e) }, 500); },
  }, async (req) => {
    const url = new URL(req.url), path = url.pathname;

    // Same-origin only: other websites must not be able to drive the API
    const origin = req.headers.get("origin");
    if (origin && origin !== `http://localhost:${PORT}` && origin !== `http://127.0.0.1:${PORT}`) return json({ error: "Forbidden" }, 403);

    // Once a shutdown has begun: no new downloads, and a window that probes us must see "no engine" (so it starts a fresh one)
    if (quitting) return json({ error: "Video Downloader is quitting." }, 503);

    if (path === "/api/setup-status") return json(setup);
    if (path === "/api/tray-msg") { const m = trayMsg; trayMsg = ""; return json({ msg: m }); }
    if (IS_MAC && path === "/api/window-open" && req.method === "POST") {
      // A window process attaches to this engine. Refuse a second window (only possible when the exe is started by hand, since the
      // app bundle is single-instance): the engine and its downloads stay shared, never duplicated.
      const pid = Number((await req.json().catch(() => ({}))).pid) || 0;
      if (windowPid && windowPid !== pid && await isOurWindow(windowPid)) return json({ ok: false, existing: windowPid });
      windowPid = pid; return json({ ok: true });
    }
    if (path === "/api/window-closed" && req.method === "POST") {
      if (IS_MAC) return json({ ok: true, keep: windowGone(Number((await req.json().catch(() => ({}))).pid) || 0) });
      trayMsg = "Still running in the background. Double-click this icon to open it."; return json({ ok: true });
    }
    if (path === "/api/quit" && req.method === "POST") {
      quitting = true;                                                   // refuse new work immediately, then tear down after the reply is sent
      setTimeout(() => { void shutdownAll("quit requested"); }, 150);
      return json({ ok: true });
    }
    if (path === "/") {
      if (setup.state !== "ready") return new Response(SPLASH_HTML, { headers: { "Content-Type": "text/html" } });
      return new Response(await Deno.readTextFile(new URL("./index.html", import.meta.url)), { headers: { "Content-Type": "text/html; charset=utf-8" } });
    }
    if (setup.state !== "ready") return json({ error: "Still setting up, please wait." }, 503);

    try {
      if (path === "/api/config") return json({ defaultDir: DEFAULT_DIR, os: Deno.build.os, hasSpotdl: setup.hasSpotdl, version: VERSION, canStartup: IS_WIN, canTray: IS_WIN || IS_MAC });

      if (path === "/api/settings") {
        if (req.method === "POST") {
          const b = await req.json();
          for (const k of ["speedMedium", "speedSlow"] as const) {
            if (b[k] !== undefined && !LIMIT_RE.test(String(b[k]).trim())) throw new Error("Speed limits look like 2M or 500K");
          }
          for (const k of ["dir", "speed", "speedMedium", "speedSlow", "checkMinutes"] as const) if (b[k] !== undefined) (settings as any)[k] = b[k];
          if (b.defaults) Object.assign(settings.defaults, b.defaults);
          const speedChanged = ["speed", "speedMedium", "speedSlow"].some((k) => b[k] !== undefined);
          if (b.prefs) {
            const old = { ...settings.prefs };
            for (const k of Object.keys(APP_PREFS)) if (b.prefs[k] !== undefined) settings.prefs[k] = b.prefs[k];
            if (old.startup !== settings.prefs.startup) await setStartup(!!settings.prefs.startup);
            if (old.tray !== settings.prefs.tray) { if (settings.prefs.tray) startTray(); else await stopTray(); }
          }
          saveSettings();
          if (speedChanged) await restartRunning(); else pump();
        }
        return json({ ...settings, channels: settings.channels.map((c) => ({ url: c.url, name: c.name })) });
      }
      if (path === "/api/channels" && req.method === "POST") { await addChannel((await req.json()).url); return json({ ok: true }); }
      if (path === "/api/channels/remove" && req.method === "POST") {
        const { url: u } = await req.json(); settings.channels = settings.channels.filter((c) => c.url !== u); saveSettings(); return json({ ok: true });
      }

      if (path === "/api/browse") return json({ path: await browseFolder() });

      if (path === "/api/estimate" && req.method === "POST") {
        const b = await req.json();
        const abr = parseInt(BITRATE[b.abitrate] ?? "320");
        if (b.source === "spotify") return json({ bytes: b.duration ? abr * 125 * b.duration : null });
        const info = await getInfo(b.url);
        return json({ bytes: info ? estimateBytes(info, b) : null });
      }

      if (path === "/api/metadata" && req.method === "POST") {
        const { urls, channel = {} } = await req.json();
        if (!Array.isArray(urls)) return json({ error: "urls must be an array" }, 400);
        return json(await Promise.all(urls.map((u: string) => getMetadata(u, channel[u]))));
      }

      if (path === "/api/jobs" && req.method === "GET") { lastUiPoll = Date.now(); return json([...jobs.values()]); }
      if (path === "/api/open" && req.method === "POST") {
        const { id, mode } = await req.json(), job = id ? jobs.get(id) : undefined;
        if (id && !job) return json({ error: "Download not found" }, 404);
        const dir = job ? (settings.prefs.subfolders && job.folder ? join(job.dir, job.folder) : job.dir) : (settings.dir || DEFAULT_DIR);
        if (job?.file && await exists(job.file)) openInShell(job.file, mode !== "file");
        else { await Deno.mkdir(dir, { recursive: true }); openInShell(dir, false); }
        return json({ ok: true });
      }
      if (path === "/api/update-ytdlp" && req.method === "POST") {
        if ([...jobs.values()].some((j) => j.status === "downloading")) return json({ error: "Wait until downloads finish, then update." }, 400);
        return json({ message: await updateYtdlp() });
      }
      if (path === "/api/jobs" && req.method === "POST") {
        const { items, dir } = await req.json();
        for (const it of items) createJob({ ...it, dir: (dir || "").trim() });
        pump();
        return json({ ok: true });
      }
      if (path === "/api/jobs/action" && req.method === "POST") {
        const { action, id } = await req.json(); await jobAction(action, id); return json({ ok: true });
      }
    } catch (e) { return json({ error: e instanceof Error ? e.message : String(e) }, 400); }

    return json({ error: "Not found" }, 404);
  });

  setInterval(pollChannels, 60000);
  if (IS_MAC) { setInterval(macWatchdog, 2000); setInterval(macSleepGuard, 15000); }
  if (settings.prefs.tray) startTray();
  try {   // "prevent sleep while downloading" (Windows)
    const k32 = IS_WIN ? Deno.dlopen("kernel32.dll", { SetThreadExecutionState: { parameters: ["u32"], result: "u32" } }) : null;
    if (k32) setInterval(() => k32.symbols.SetThreadExecutionState(settings.prefs.sleep && [...jobs.values()].some((j) => j.status === "downloading") ? 0x80000001 : 0x80000000), 15000);
  } catch (e) { log(`sleep guard failed: ${e}`); }

  try {
    setStatus("Checking tools…", 0);
    await ensureTools();
    setup.state = "ready"; setStatus("Ready", 100); log("Tools ready");
    pollChannels();
    if (settings.prefs.autoUpdate) updateYtdlp().then((m) => log(`yt-dlp update: ${m}`)).catch(() => {});
  } catch (e) {
    setup.state = "error";
    const msg = e instanceof Error ? e.message : String(e);
    setStatus(`Setup failed: ${msg}. Check your internet connection and relaunch.`, 0); log(`Setup failed: ${msg}`);
  }
}

// ===============================================================
// WINDOW MODE
// ===============================================================
// Is OUR engine answering on the port? (Some other program on port 8000 must not count, and neither must an engine that is quitting: it answers 503.)
async function serverUp(timeoutMs: number, cancel = { stop: false }): Promise<boolean> {
  const deadline = Date.now() + timeoutMs;
  do {
    try {
      const res = await fetch(`http://127.0.0.1:${PORT}/api/setup-status`, { signal: AbortSignal.timeout(2000) });
      if (res.ok) { const j = await res.json().catch(() => null); if (j && typeof j.state === "string" && "percent" in j) return true; }
      else await res.body?.cancel();
    } catch { /* not listening yet */ }
    if (cancel.stop) return false;
    await sleep(250);
  } while (Date.now() < deadline && !cancel.stop);
  return false;
}

// Start the engine process: this same executable with --server. (Compiled: execPath is the app itself. Dev `deno run`: execPath is deno, so pass the script too.)
function spawnServer(): Deno.ChildProcess {
  const isDev = /^deno(\.exe)?$/i.test(basename(Deno.execPath()));
  const tail = ["--server", "--parent", String(Deno.pid)], args = isDev ? ["run", "-A", fromFileUrl(import.meta.url), ...tail] : tail;
  const opts = { stdin: "null", stdout: "null", stderr: "null" } as const;
  if (IS_MAC) {
    // Put the engine in its OWN session/process group (perl ships with macOS; exec keeps the PID), so nothing that happens to the window
    // process or its group (the app being closed, a signal sent to the group) can reach the engine. Falls back to a plain spawn.
    try { return new Deno.Command("/usr/bin/perl", { args: ["-e", "use POSIX qw(setsid); setsid(); exec { $ARGV[0] } @ARGV or exit 127;", Deno.execPath(), ...args], ...opts }).spawn(); }
    catch (e) { log(`detached spawn unavailable (${e}); starting the engine as a plain child`); }
  }
  return new Deno.Command(Deno.execPath(), { args, ...opts }).spawn();
}

// macOS: reuse the engine that is already running (background mode) or start one. Never leaves two engines.
async function ensureMacEngine(): Promise<{ up: boolean; server: Deno.ChildProcess | null }> {
  if (await serverUp(800)) { log("window: attaching to the running engine"); return { up: true, server: null }; }
  for (let attempt = 0; attempt < 4; attempt++) {
    const server = spawnServer(), cancel = { stop: false };
    const r = await Promise.race([serverUp(15000, cancel).then((ok) => ok ? "up" : "timeout"), server.status.then(() => "exit")]);
    cancel.stop = true;
    if (r === "up") return { up: true, server };
    if (r === "timeout") { await killTree(server, true); return { up: false, server: null }; }
    // The new engine exited at once: the port is usually still held by an engine that is finishing its quit, or another window just started one
    if (await serverUp(2500)) return { up: true, server: null };
    await sleep(500);
  }
  return { up: false, server: null };
}
// Tell the engine this window is gone. The engine decides: keep running (background mode) or shut down. Returns false if it never answered.
async function reportWindowClosed(): Promise<boolean> {
  for (let i = 0; i < 3; i++) {
    try { const r = await fetch(`http://127.0.0.1:${PORT}/api/window-closed`, { method: "POST", body: JSON.stringify({ pid: Deno.pid }), signal: AbortSignal.timeout(3000) }); await r.body?.cancel(); if (r.ok) return true; } catch { /* retry */ }
    await sleep(300);
  }
  return false;
}

// WINDOW ICON (Windows). @webview/webview has no icon option, but it can expose the native window handle (HWND).
// We read the icon out of our own .exe (the one `deno compile --icon` embedded) and send WM_SETICON to the window.
function minimizeWindow(webview: Webview) {
  try { const hwnd = (webview as any).unsafeWindowHandle; if (IS_WIN && hwnd) Deno.dlopen("user32.dll", { ShowWindow: { parameters: ["pointer", "i32"], result: "i32" } }).symbols.ShowWindow(hwnd, 6); } catch (e) { log(`minimize failed: ${e}`); }
}
function setWindowIcon(webview: Webview) {
  if (!IS_WIN) return;
  try {
    const hwnd = (webview as any).unsafeWindowHandle;
    if (!hwnd) { log("window icon: this webview version exposes no native window handle"); return; }
    const shell32 = Deno.dlopen("shell32.dll", { ExtractIconExW: { parameters: ["buffer", "i32", "buffer", "buffer", "u32"], result: "u32" } });
    const user32 = Deno.dlopen("user32.dll", { SendMessageW: { parameters: ["pointer", "u32", "pointer", "pointer"], result: "pointer" } });
    const wide = new Uint16Array([...(Deno.execPath() + "\0")].map((c) => c.charCodeAt(0)));
    const big = new BigUint64Array(1), small = new BigUint64Array(1);
    if (shell32.symbols.ExtractIconExW(wide, 0, big, small, 1) === 0) { log("window icon: the exe has no embedded icon (compile with --icon)"); return; }
    const WM_SETICON = 0x0080;
    user32.symbols.SendMessageW(hwnd, WM_SETICON, Deno.UnsafePointer.create(1n), Deno.UnsafePointer.create(big[0]));   // ICON_BIG: taskbar, Alt+Tab
    user32.symbols.SendMessageW(hwnd, WM_SETICON, Deno.UnsafePointer.create(0n), Deno.UnsafePointer.create(small[0])); // ICON_SMALL: title bar
    log("window icon set");
  } catch (e) { log(`window icon failed: ${e}`); }
}

// CENTER THE WINDOW on the usable screen area (the part not covered by the taskbar / menu bar).
// @webview/webview can't position windows, so we use the native window handle and call the OS directly.
function centerWindow(webview: Webview) {
  try {
    const hwnd = (webview as any).unsafeWindowHandle;
    if (!hwnd) { log("center: no native window handle"); return; }

    if (IS_WIN) {
      const user32 = Deno.dlopen("user32.dll", {
        SystemParametersInfoW: { parameters: ["u32", "u32", "buffer", "u32"], result: "i32" },
        GetWindowRect: { parameters: ["pointer", "buffer"], result: "i32" },
        SetWindowPos: { parameters: ["pointer", "pointer", "i32", "i32", "i32", "i32", "u32"], result: "i32" },
      });
      const work = new Int32Array(4), win = new Int32Array(4);          // RECTs: left, top, right, bottom
      user32.symbols.SystemParametersInfoW(0x0030, 0, work, 0);         // SPI_GETWORKAREA = screen minus taskbar
      user32.symbols.GetWindowRect(hwnd, win);
      const workW = work[2] - work[0], workH = work[3] - work[1];
      const w = Math.min(win[2] - win[0], workW), h = Math.min(win[3] - win[1], workH); // never bigger than the usable area
      const x = work[0] + Math.round((workW - w) / 2), y = work[1] + Math.round((workH - h) / 2);
      user32.symbols.SetWindowPos(hwnd, null, x, y, w, h, 0x0004);      // SWP_NOZORDER
    } else {
      // macOS: hwnd is an NSWindow; send it the "center" message
      const objc = Deno.dlopen("/usr/lib/libobjc.A.dylib", {
        sel_registerName: { parameters: ["buffer"], result: "pointer" },
        objc_msgSend: { parameters: ["pointer", "pointer"], result: "pointer" },
      });
      objc.symbols.objc_msgSend(hwnd, objc.symbols.sel_registerName(new TextEncoder().encode("center\0")));
    }
    log("window centered");
  } catch (e) { log(`center failed: ${e}`); }
}

async function runWindow(forceMinimized = false) {
  hideConsoleOnWindows(); // the server copy we start below inherits this hidden console

  let server: Deno.ChildProcess | null, up: boolean;
  if (IS_MAC) {
    ({ up, server } = await ensureMacEngine());
    if (up) {
      let reg: any = null;
      try { const r = await fetch(`http://127.0.0.1:${PORT}/api/window-open`, { method: "POST", body: JSON.stringify({ pid: Deno.pid }), signal: AbortSignal.timeout(3000) }); reg = await r.json(); } catch { /* engine just went away */ }
      if (reg && reg.ok === false) { log(`another window (pid ${reg.existing}) is already open: this one exits`); Deno.exit(0); }
    }
  } else {
    server = spawnServer();
    up = await serverUp(15000);
  }

  const webview = new Webview();
  webview.title = "Video Downloader";
  webview.size = { width: 1024, height: 768, hint: 0 }; // hint 0 = a normal, resizable window
  setWindowIcon(webview);
  centerWindow(webview);
  let wantMin = forceMinimized; try { wantMin ||= !!JSON.parse(Deno.readTextFileSync(SETTINGS_FILE)).prefs?.minimized; } catch { /* first run */ }
  if (wantMin) minimizeWindow(webview);
  if (up) webview.navigate(`http://localhost:${PORT}/`);
  else webview.navigate(`data:text/html,${encodeURIComponent(`<body style="background:#09090b;color:#e4e4e7;font-family:system-ui;padding:40px"><h2>Video Downloader could not start its engine</h2><p>Port ${PORT} may be in use. Details: ${LOG_FILE}</p></body>`)}`);
  webview.run(); // BLOCKS until the window is closed

  if (IS_MAC) {
    // Window closed. The engine decides what happens next (it also notices on its own if this process dies without getting here, e.g. Cmd+Q).
    const answered = await reportWindowClosed();
    if (!answered && server) await killTree(server, true);   // an engine we started that no longer answers must not be left behind
    Deno.exit(0);
  }

  // Window closed: stop the server and everything it started (yt-dlp, ffmpeg), then quit completely
  let keepRunning = false;   // background mode: leave the engine (and the tray icon) running so downloads continue
  try {
    keepRunning = !!(await (await fetch(`http://127.0.0.1:${PORT}/api/settings`)).json()).prefs?.tray;
    if (keepRunning) await fetch(`http://127.0.0.1:${PORT}/api/window-closed`, { method: "POST" });
  } catch { /* server not ready */ }
  if (!keepRunning) { await killTree(server!); Deno.exit(0); }
  if (!IS_WIN) Deno.exit(0);   // (other unix: same as before)
  // Background mode: stay alive (windowless) as the engine's parent so Windows can't end it with us.
  // If the engine we started already exited, an older background engine owns the tray: just quit this window process.
  try { (webview as any).destroy?.(); } catch { /* already closed */ }
  const ended = await Promise.race([server!.status.then(() => true), new Promise<boolean>((r) => setTimeout(() => r(false), 1500))]);
  if (ended) Deno.exit(0);
  log("window closed: running in the background");
  await new Promise(() => {});
}

// ===============================================================
// ENTRY POINT (keep at the very bottom)
// ===============================================================
const pi = Deno.args.indexOf("--parent"); if (pi >= 0) parentPid = Number(Deno.args[pi + 1]) || 0;
function prefsOnDisk(): Record<string, any> { try { return JSON.parse(Deno.readTextFileSync(SETTINGS_FILE)).prefs ?? {}; } catch { return {}; } }
const startupLaunch = Deno.args.includes("--startup");
if (Deno.args.includes("--server") || (startupLaunch && prefsOnDisk().tray)) {
  try { await runServer(); } catch (e) { log(`SERVER CRASHED: ${e instanceof Error ? e.stack ?? e.message : e}`); Deno.exit(1); }
} else {
  await runWindow(startupLaunch);
}