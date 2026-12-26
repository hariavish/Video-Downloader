// server.ts: Grabber v2.0 desktop application (Windows + macOS + Linux).
//
// One executable, two modes:
//   normal      -> reuses a running background server or starts one ("--server"), opens the window
//   "--server"  -> HTTP server + download job manager + queues + scheduler + subscriptions (no window)

import { canonicalStreamUrl, estimateHlsBytes, HlsError, inspectHls, isHlsUrl, qualityLabels, sanitizeHeaders, shortId, titleFromUrl } from "./backend/hls.ts";
import { DirectError, inspectDirect, isDirectMediaUrl } from "./backend/direct.ts";
import { createEngineRunners, type Runner } from "./backend/runners.ts";
import { Webview } from "jsr:@webview/webview@0.9.0";
import { basename, extname, fromFileUrl, isAbsolute, join, resolve } from "jsr:@std/path@1.1.6";
import {
  APP_DIR,
  APP_NAME,
  APP_PREFS,
  AUDIO_EXT,
  BITRATE,
  BROWSERS,
  CHANNEL_RE,
  channelBase,
  DEFAULT_APPEARANCE,
  DEFAULT_DIR,
  DEFAULT_PREFS,
  FFMPEG,
  FFMPEG_PIN_ID,
  FFMPEG_SHA256,
  FFMPEG_ZIP_URL,
  FFPROBE,
  FFPROBE_MAC_URL,
  IS_LINUX,
  IS_MAC,
  IS_WIN,
  LIMIT_RE,
  LOG_FILE,
  MAX_PARALLEL,
  PORT,
  SETTINGS_FILE,
  SPOTDL,
  SPOTDL_ASSET,
  SPOTDL_RELEASE_API,
  SPOTIFY_RE,
  VERSION,
  YTDLP,
  YTDLP_URL,
} from "./backend/constants.ts";
import {
  clearCookiesTxt,
  classifyCookieError,
  getCookiesTxtStatus,
  listBrowserProfiles,
  saveCookiesTxt,
  testCookieExtraction,
} from "./backend/cookies.ts";
import {
  bytesPerSecToLimitString,
  canonicalizeUrl,
  commonArgs,
  effectiveFormatHeight,
  estimateBytes,
  limitStringToBytesPerSec,
  formatEta,
  formatSpeed,
  parseProgress,
  parseProgressTemplate,
  probeMedia,
  verifyAndCleanupThumbnails,
  ytdlpArgs,
} from "./backend/media.ts";
import { fetchSpotifyMetadata, searchYouTubeMatchesForTrack } from "./backend/spotify.ts";
import {
  clampInt,
  cleanupJobTempFiles,
  exists,
  getStorageInfo,
  loadJobsFromDisk,
  loadNotifications,
  loadQueues,
  loadSchedules,
  log,
  readSettingsRaw,
  safeName,
  saveJobsToDisk,
  saveNotifications,
  saveQueues,
  saveSchedules,
  scanMediaFolder,
  writeJsonAtomic,
} from "./backend/storage.ts";
import {
  DownloadQueue,
  Job,
  MetadataResult,
  MetadataVideo,
  NotificationItem,
  Priority,
  ScheduleItem,
  SettingsState,
} from "./backend/types.ts";

// ===============================================================
// STATE
// ===============================================================
const setup = { state: "working" as "working" | "ready" | "error", message: "Starting…", percent: 0, hasSpotdl: false, hasFfprobe: false };

const jobs = new Map<string, Job>();
const procs = new Map<string, Runner>();
let queues: DownloadQueue[] = [];
let schedules: ScheduleItem[] = [];
let notifications: NotificationItem[] = [];
let trayMsg = "";
let lastUiPoll = 0;
let tray: Deno.ChildProcess | null = null;
let parentPid = 0;
let orderCounter = 0;
let saveJobsTimer: ReturnType<typeof setTimeout> | null = null;

const settings: SettingsState = {
  dir: "",
  speed: "unlimited",
  speedMode: "global",
  speedCustom: "5M",
  speedMedium: "2M",
  speedSlow: "500K",
  checkMinutes: 60,
  defaults: { ...DEFAULT_PREFS },
  prefs: { ...APP_PREFS },
  channels: [],
  customPresets: [],
  appearance: structuredClone(DEFAULT_APPEARANCE),
};

const SPLASH_HTML = `<!DOCTYPE html><html><body style="margin:0;background:#09090b;color:#e4e4e7;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh">
<div style="width:390px;text-align:center"><h2 style="margin:0 0 6px;letter-spacing:-0.3px">${APP_NAME} ${VERSION}</h2>
<p id="m" style="color:#a1a1aa;font-size:14px;margin:0 0 16px">Starting…</p>
<div style="height:8px;background:#27272a;border-radius:99px;overflow:hidden"><div id="b" style="height:100%;width:0;background:linear-gradient(90deg,#7c6cff,#25b4d8);transition:width .3s"></div></div>
<p style="color:#71717a;font-size:12px;margin-top:16px">First launch only: preparing yt-dlp and FFmpeg.</p></div>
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

function json(data: unknown, status = 200): Response {
  return new Response(JSON.stringify(data), { status, headers: { "Content-Type": "application/json" } });
}

function scheduleSaveJobs() {
  if (saveJobsTimer !== null) return;
  saveJobsTimer = setTimeout(() => {
    saveJobsTimer = null;
    saveJobsToDisk(jobs, Boolean(settings.prefs.history));
  }, 400);
}

function pushNotification(
  type: NotificationItem["type"],
  title: string,
  message: string,
  jobId?: string,
  osFlag?: string,
) {
  const item: NotificationItem = {
    id: crypto.randomUUID(),
    type,
    title,
    message,
    timestamp: Date.now(),
    read: false,
    jobId,
  };
  notifications.unshift(item);
  if (notifications.length > 200) notifications = notifications.slice(0, 200);
  saveNotifications(notifications);
  if (osFlag) notifyOS(title, message, osFlag);
}

// ===============================================================
// PLATFORM HELPERS
// ===============================================================
function hideConsoleOnWindows() {
  if (!IS_WIN) return;
  try {
    const k32 = Deno.dlopen("kernel32.dll", {
      AllocConsole: { parameters: [], result: "i32" },
      GetConsoleWindow: { parameters: [], result: "pointer" },
    });
    const u32 = Deno.dlopen("user32.dll", { ShowWindow: { parameters: ["pointer", "i32"], result: "i32" } });
    const created = k32.symbols.AllocConsole() !== 0;
    if (created) {
      const hwnd = k32.symbols.GetConsoleWindow();
      if (hwnd) u32.symbols.ShowWindow(hwnd, 0);
    }
    log(`hideConsole: created=${created}`);
  } catch (e) {
    log(`hideConsole failed: ${e}`);
  }
}

const psEncode = (script: string) => {
  const u = new Uint8Array(script.length * 2);
  for (let i = 0; i < script.length; i++) {
    const c = script.charCodeAt(i);
    u[2 * i] = c & 255;
    u[2 * i + 1] = c >> 8;
  }
  let b = "";
  u.forEach((x) => (b += String.fromCharCode(x)));
  return btoa(b);
};

const runPs = (script: string, piped = false) =>
  new Deno.Command("powershell.exe", {
    args: ["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-EncodedCommand", psEncode(script)],
    stdin: "null",
    stdout: "null",
    stderr: piped ? "piped" : "null",
  }).spawn();

function notifyOS(title: string, text: string, flag: string) {
  if (!settings.prefs[flag] || Date.now() - lastUiPoll < 3000) return;
  if (IS_MAC) {
    try {
      const q2 = (x: string) => x.replace(/[\\"]/g, " ").slice(0, 120);
      new Deno.Command("osascript", {
        args: ["-e", `display notification "${q2(text)}" with title "${q2(title)}"${settings.prefs.nSound ? ' sound name "Glass"' : ""}`],
        stdin: "null",
        stdout: "null",
        stderr: "null",
      }).spawn();
    } catch (e) {
      log(`notify failed: ${e}`);
    }
    return;
  }
  if (IS_LINUX) {
    try {
      new Deno.Command("notify-send", {
        args: [title.slice(0, 80), text.slice(0, 160)],
        stdin: "null",
        stdout: "null",
        stderr: "null",
      }).spawn();
    } catch { /* optional */ }
    return;
  }
  const q = (x: string) => x.replace(/'/g, "''").slice(0, 120);
  try {
    runPs(`Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$n=New-Object System.Windows.Forms.NotifyIcon; $n.Icon=[System.Drawing.Icon]::ExtractAssociatedIcon('${q(Deno.execPath())}'); $n.Visible=$true
$n.ShowBalloonTip(6000,'${q(title)}','${q(text)}','Info'); ${settings.prefs.nSound ? "[System.Media.SystemSounds]::Asterisk.Play();" : ""} Start-Sleep 7; $n.Dispose()`);
  } catch (e) {
    log(`notify failed: ${e}`);
  }
}

function startTray() {
  if (!IS_WIN || tray) return;
  try {
    tray = runPs(
      `Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$exe='${Deno.execPath().replace(/'/g, "''")}'
$n=New-Object System.Windows.Forms.NotifyIcon; $n.Icon=[System.Drawing.Icon]::ExtractAssociatedIcon($exe); $n.Text='${APP_NAME}'; $n.Visible=$true
$m=New-Object System.Windows.Forms.ContextMenuStrip; $open=$m.Items.Add('Open ${APP_NAME}'); $quit=$m.Items.Add('Exit completely')
$open.add_Click({ Start-Process -FilePath $exe }); $n.add_DoubleClick({ Start-Process -FilePath $exe })
$quit.add_Click({ try { Invoke-WebRequest -UseBasicParsing -Method Post -Uri 'http://127.0.0.1:${PORT}/api/quit' | Out-Null } catch {}; $n.Visible=$false; [System.Windows.Forms.Application]::Exit() })
$n.ContextMenuStrip=$m
$script:fails=0; $t=New-Object System.Windows.Forms.Timer; $t.Interval=2000
$t.add_Tick({ try { $r = Invoke-RestMethod -Uri 'http://127.0.0.1:${PORT}/api/tray-msg'; $script:fails=0; if ($r.msg) { $n.ShowBalloonTip(4000,'${APP_NAME}',$r.msg,'Info') } } catch { $script:fails++; if ($script:fails -ge 4) { $n.Visible=$false; [System.Windows.Forms.Application]::Exit() } } })
$t.Start(); [System.Windows.Forms.Application]::Run()`,
      true,
    );
    const t = tray;
    log("tray: started");
    (async () => {
      try {
        for await (const c of t.stderr) log(`tray error: ${new TextDecoder().decode(c).trim()}`);
      } catch { /* closed */ }
    })();
    t.status
      .then((st) => {
        log(`tray: exited (${st.code})`);
        tray = null;
      })
      .catch(() => {
        tray = null;
      });
  } catch (e) {
    log(`tray failed: ${e}`);
    tray = null;
  }
}

async function stopTray() {
  if (tray) {
    const t = tray;
    tray = null;
    await killTree(t);
  }
}

async function setStartup(on: boolean) {
  if (!IS_WIN) return;
  const key = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
  try {
    // Clean up legacy VideoDownloader entry if present
    await new Deno.Command("reg.exe", { args: ["delete", key, "/v", "VideoDownloader", "/f"], stdout: "null", stderr: "null" }).output().catch(() => {});
    const args = on
      ? ["add", key, "/v", APP_NAME, "/t", "REG_SZ", "/d", `"${Deno.execPath()}" --startup`, "/f"]
      : ["delete", key, "/v", APP_NAME, "/f"];
    await new Deno.Command("reg.exe", { args, stdout: "null", stderr: "null" }).output();
  } catch (e) {
    log(`startup setting failed: ${e}`);
  }
}

function openInShell(path: string, reveal: boolean) {
  if (IS_WIN) {
    new Deno.Command("explorer.exe", { args: reveal ? [`/select,${path}`] : [path], stdin: "null", stdout: "null", stderr: "null" }).spawn();
  } else if (IS_MAC) {
    new Deno.Command("open", { args: reveal ? ["-R", path] : [path], stdin: "null", stdout: "null", stderr: "null" }).spawn();
  } else {
    const target = reveal ? resolve(path, "..") : path;
    new Deno.Command("xdg-open", { args: [target], stdin: "null", stdout: "null", stderr: "null" }).spawn();
  }
}

async function readNativeClipboard(): Promise<string> {
  try {
    if (IS_WIN) {
      const r = await new Deno.Command("powershell.exe", {
        args: ["-NoProfile", "-STA", "-Command", "Get-Clipboard -Raw"],
        stdout: "piped",
        stderr: "null",
      }).output();
      return new TextDecoder().decode(r.stdout).trim();
    }
    if (IS_MAC) {
      const r = await new Deno.Command("pbpaste", { stdout: "piped", stderr: "null" }).output();
      return new TextDecoder().decode(r.stdout).trim();
    }
    const r = await new Deno.Command("xclip", { args: ["-o", "-selection", "clipboard"], stdout: "piped", stderr: "null" }).output();
    return new TextDecoder().decode(r.stdout).trim();
  } catch {
    return "";
  }
}

async function killTree(child: Runner) {
  if ("abort" in child) { child.abort(); return; }   // direct-media runner: stop the HTTP transfer
  try {
    if (IS_WIN) {
      await new Deno.Command("taskkill", { args: ["/PID", String(child.pid), "/T", "/F"], stdout: "null", stderr: "null" }).output();
    } else {
      await new Deno.Command("pkill", { args: ["-P", String(child.pid)], stdout: "null", stderr: "null" }).output();
      child.kill("SIGTERM");
    }
    await Promise.race([child.status.catch(() => {}), new Promise((r) => setTimeout(r, 1000))]);
  } catch { /* already gone */ }
}

function saveSettings() {
  writeJsonAtomic(SETTINGS_FILE, settings);
}

function loadSettings() {
  const saved = readSettingsRaw();
  if (saved && typeof saved === "object" && Object.keys(saved).length > 0) {
    Object.assign(settings, saved);
    settings.prefs = { ...APP_PREFS, ...(saved.prefs ?? {}) };
    // Migrate legacy cookies field -> cookiesMode
    if (!saved.prefs?.cookiesMode && BROWSERS.includes(settings.prefs.cookies)) {
      settings.prefs.cookiesMode = "browser";
    }
    settings.defaults = { ...DEFAULT_PREFS, ...(saved.defaults ?? {}) };
    delete (settings.defaults as any).vbitrate;
    settings.appearance = {
      ...structuredClone(DEFAULT_APPEARANCE),
      ...(saved.appearance ?? {}),
      effects: { ...DEFAULT_APPEARANCE.effects, ...(saved.appearance?.effects ?? {}) },
      accessibility: { ...DEFAULT_APPEARANCE.accessibility, ...(saved.appearance?.accessibility ?? {}) },
    };
    if (!Array.isArray(settings.customPresets)) settings.customPresets = [];
    if (!Array.isArray(settings.channels)) settings.channels = [];
  }
}

// ===============================================================
// SETUP: yt-dlp + ffmpeg + ffprobe + optional spotdl
// ===============================================================
function setStatus(message: string, percent = setup.percent) {
  setup.message = message;
  setup.percent = percent;
  try {
    Deno.stdout.writeSync(new TextEncoder().encode(`\r${message}            `));
  } catch { /* no console */ }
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

async function sha256File(path: string): Promise<string> {
  // Web Crypto (no Node compatibility types needed, so `deno compile` keeps working with the project's package.json)
  const digest = await crypto.subtle.digest("SHA-256", await Deno.readFile(path));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

async function findFile(dir: string, name: string): Promise<string | null> {
  for await (const entry of Deno.readDir(dir)) {
    const full = join(dir, entry.name);
    if (entry.isFile && entry.name.toLowerCase() === name) return full;
    if (entry.isDirectory) {
      const f = await findFile(full, name);
      if (f) return f;
    }
  }
  return null;
}

async function ensureTools() {
  await Deno.mkdir(APP_DIR, { recursive: true });

  if (!(await exists(YTDLP))) {
    await downloadFile(YTDLP_URL, YTDLP, "yt-dlp");
    if (!IS_WIN) await Deno.chmod(YTDLP, 0o755);
  }

  // Re-install when a tool is missing, or when an older, unpinned FFmpeg is present and a pinned build is configured.
  const pinFile = join(APP_DIR, "ffmpeg.pin");
  const havePin = FFMPEG_PIN_ID ? (await Deno.readTextFile(pinFile).catch(() => "")).trim() === FFMPEG_PIN_ID : true;
  const missing = !(await exists(FFMPEG)) || !(await exists(FFPROBE));
  if (missing || !havePin) {
   try {
    const archiveExt = IS_LINUX ? "tar.xz" : "zip";
    const zipPath = join(APP_DIR, `ffmpeg.${archiveExt}`);
    const extractDir = join(APP_DIR, "ffmpeg_tmp");
    await downloadFile(FFMPEG_ZIP_URL, zipPath, "FFmpeg + FFprobe");
    if (FFMPEG_SHA256) {
      setStatus("Verifying FFmpeg checksum…", 100);
      const actual = await sha256File(zipPath);
      if (actual.toLowerCase() !== FFMPEG_SHA256) {
        await Deno.remove(zipPath).catch(() => {});
        throw new Error("FFmpeg checksum verification failed. The download was discarded.");
      }
    }
    setStatus("Unpacking FFmpeg & FFprobe…", 100);
    await Deno.mkdir(extractDir, { recursive: true });
    const untar = await new Deno.Command("tar", { args: ["-xf", zipPath, "-C", extractDir], stdout: "null", stderr: "piped" }).output();
    if (!untar.success) throw new Error("Could not unpack ffmpeg: " + new TextDecoder().decode(untar.stderr));
    const foundFfmpeg = await findFile(extractDir, IS_WIN ? "ffmpeg.exe" : "ffmpeg");
    if (!foundFfmpeg) throw new Error("ffmpeg was not found inside the downloaded archive");
    await Deno.copyFile(foundFfmpeg, FFMPEG);
    if (!IS_WIN) await Deno.chmod(FFMPEG, 0o755);

    const foundFfprobe = await findFile(extractDir, IS_WIN ? "ffprobe.exe" : "ffprobe");
    if (foundFfprobe) {
      await Deno.copyFile(foundFfprobe, FFPROBE);
      if (!IS_WIN) await Deno.chmod(FFPROBE, 0o755);
    }
    await Deno.remove(zipPath).catch(() => {});
    await Deno.remove(extractDir, { recursive: true }).catch(() => {});
    if (FFMPEG_PIN_ID) await Deno.writeTextFile(pinFile, FFMPEG_PIN_ID);
   } catch (e) {
    // An upgrade attempt must never break a working install: keep the existing FFmpeg if we have one.
    if (missing) throw e;
    log(`FFmpeg pin upgrade skipped (${e}); continuing with the installed FFmpeg`);
   }

    // macOS separate ffprobe download if martin-riedl ffmpeg.zip didn't include ffprobe
    if (IS_MAC && !(await exists(FFPROBE))) {
      try {
        const pZip = join(APP_DIR, "ffprobe.zip");
        const pDir = join(APP_DIR, "ffprobe_tmp");
        await downloadFile(FFPROBE_MAC_URL, pZip, "FFprobe");
        await Deno.mkdir(pDir, { recursive: true });
        await new Deno.Command("tar", { args: ["-xf", pZip, "-C", pDir], stdout: "null", stderr: "null" }).output();
        const fp = await findFile(pDir, "ffprobe");
        if (fp) {
          await Deno.copyFile(fp, FFPROBE);
          await Deno.chmod(FFPROBE, 0o755);
        }
        await Deno.remove(pZip).catch(() => {});
        await Deno.remove(pDir, { recursive: true }).catch(() => {});
      } catch (e) {
        log(`macOS ffprobe fetch failed: ${e}`);
      }
    }
  }
  setup.hasFfprobe = await exists(FFPROBE);

  // spotdl is OPTIONAL
  try {
    if (!(await exists(SPOTDL))) {
      setStatus("Checking optional spotDL…", 0);
      const rel = await (await fetch(SPOTDL_RELEASE_API, { headers: { "User-Agent": "Grabber" } })).json();
      const asset = rel.assets?.find((a: any) => SPOTDL_ASSET.test(a.name));
      if (!asset) throw new Error("no spotdl build found for this OS");
      await downloadFile(asset.browser_download_url, SPOTDL, "spotDL");
      if (!IS_WIN) await Deno.chmod(SPOTDL, 0o755);
    }
    setup.hasSpotdl = await exists(SPOTDL);
  } catch (e) {
    log(`spotdl unavailable: ${e}`);
    setup.hasSpotdl = false;
  }
}

async function updateYtdlp(): Promise<string> {
  const r = await new Deno.Command(YTDLP, { args: ["-U"], stdout: "piped", stderr: "piped" }).output();
  const out = (new TextDecoder().decode(r.stdout) + new TextDecoder().decode(r.stderr)).trim().split("\n").filter(Boolean);
  return out.at(-1) ?? "Done";
}

// ===============================================================
// METADATA & PLAYLIST DETECTION
// ===============================================================
async function runYtdlp(args: string[]) {
  const r = await new Deno.Command(YTDLP, {
    args: [...commonArgs(settings.prefs), ...args],
    stdout: "piped",
    stderr: "piped",
  }).output();
  return { ok: r.code === 0, out: new TextDecoder().decode(r.stdout), err: new TextDecoder().decode(r.stderr).trim() };
}

function mapVideoEntry(e: any, fallbackUrl: string, playlistName?: string | null): MetadataVideo {
  const rawUrl = e.webpage_url ?? (e.id && (e.ie_key === "Youtube" || !e.url) ? `https://www.youtube.com/watch?v=${e.id}` : e.url) ?? fallbackUrl;
  const canon = canonicalizeUrl(rawUrl);
  const heights: number[] = e.formats
    ? [...new Set<number>(e.formats.map((f: any) => effectiveFormatHeight(f)).filter((h: number) => h >= 144))].sort((a, b) => b - a)
    : [];
  const thumb = e.thumbnail ?? (Array.isArray(e.thumbnails) ? e.thumbnails.at(-1)?.url : null) ?? null;
  return {
    id: String(e.id ?? canon.videoId ?? crypto.randomUUID()),
    title: String(e.title ?? rawUrl),
    uploader: e.uploader ?? e.channel ?? e.playlist_uploader ?? undefined,
    source: "youtube",
    url: rawUrl,
    canonicalUrl: canon.canonicalUrl,
    thumbnail: thumb,
    duration: typeof e.duration === "number" ? e.duration : null,
    playlist: e.playlist_title ?? e.playlist ?? playlistName ?? null,
    heights,
  };
}

function toVideos(out: string, fallbackUrl: string): MetadataVideo[] {
  return out
    .split("\n")
    .filter(Boolean)
    .map((line) => {
      try {
        return mapVideoEntry(JSON.parse(line), fallbackUrl);
      } catch {
        return null;
      }
    })
    .filter((v): v is MetadataVideo => v !== null);
}

type ChannelOpts = { content: "videos" | "shorts" | "both"; days: number; limit: number };

async function getMetadata(
  url: string,
  opts?: ChannelOpts,
  playlistMode?: "playlist" | "single",
): Promise<MetadataResult> {
  try {
    if (SPOTIFY_RE.test(url)) {
      const col = await fetchSpotifyMetadata(
        url,
        String(settings.prefs.spotifyClientId || ""),
        String(settings.prefs.spotifyClientSecret || ""),
        setup.hasSpotdl,
      );
      if (col.tracks.length === 0) {
        return {
          url,
          error: col.requiresCredentialsHint || "No tracks found in Spotify link.",
        };
      }
      return {
        url,
        isPlaylist: col.kind !== "track",
        playlistTitle: col.title,
        playlistThumbnail: col.coverUrl,
        playlistCount: col.tracks.length,
        videos: col.tracks.map((t) => ({
          id: t.spotifyId,
          title: t.artists.length ? `${t.artists.join(", ")} - ${t.title}` : t.title,
          uploader: t.artists.join(", "),
          source: "spotify",
          url: t.spotifyUrl,
          canonicalUrl: t.spotifyUrl,
          thumbnail: t.coverUrl,
          duration: t.duration,
          playlist: col.kind !== "track" ? col.title : null,
          heights: [],
        })),
      };
    }

    if (CHANNEL_RE.test(url)) {
      const o = opts ?? { content: "videos", days: 0, limit: 30 };
      const tabs = o.content === "both" ? ["videos", "shorts"] : [o.content];
      let videos: MetadataVideo[] = [];
      let channelTitle = "";
      for (const tab of tabs) {
        const args = [
          "--dump-json",
          "--no-warnings",
          "--playlist-end",
          String(o.limit),
          ...(o.days ? ["--dateafter", `now-${o.days}days`] : ["--flat-playlist"]),
          `${channelBase(url)}/${tab}`,
        ];
        const r = await runYtdlp(args);
        if (!r.ok && !r.out) {
          return {
            url,
            error: r.err || "Could not load channel.",
            errorHint: classifyCookieError(r.err, settings.prefs.cookies) ?? undefined,
          };
        }
        const parsed = toVideos(r.out, url);
        if (!channelTitle && parsed[0]?.uploader) channelTitle = parsed[0].uploader;
        videos = videos.concat(parsed);
      }
      return {
        url,
        isPlaylist: true,
        playlistTitle: channelTitle || "Channel",
        playlistThumbnail: videos[0]?.thumbnail ?? null,
        playlistCount: videos.length,
        uploader: channelTitle || undefined,
        videos,
      };
    }

    const canon = canonicalizeUrl(url);
    const explicitPlaylist = /[?&]list=/.test(url) && !canon.isCombinedVideoPlaylist;

    // Combined video+playlist URL when user requested single video only
    if (canon.isCombinedVideoPlaylist && playlistMode === "single") {
      const r = await runYtdlp(["-J", "--no-playlist", "--no-warnings", "--", url]);
      let j: any = null;
      try { j = JSON.parse(r.out); } catch { /* not JSON */ }
      if (!r.ok || !j || typeof j !== "object") {
        return {
          url,
          error: (r.err || "").trim() || "Could not read this link.",
          errorHint: classifyCookieError(r.err, settings.prefs.cookies) ?? undefined,
        };
      }
      const vid = mapVideoEntry(j, url, null);
      return { url, isPlaylist: false, videos: [vid] };
    }

    // Use --dump-single-json --flat-playlist so playlists return full playlist metadata + entries[]
    // and single videos still return full format heights!
    const targetUrl =
      canon.isCombinedVideoPlaylist && playlistMode === "playlist" && canon.playlistId
        ? `https://www.youtube.com/playlist?list=${canon.playlistId}`
        : url;

    const r = await runYtdlp([
      "--dump-single-json",
      "--flat-playlist",
      "--no-warnings",
      ...(explicitPlaylist || playlistMode === "playlist" ? ["--yes-playlist"] : []),
      "--",
      targetUrl,
    ]);

    // yt-dlp prints the literal text "null" (or nothing / non-JSON) when it cannot read a link
    let parsed: any = null;
    try { parsed = JSON.parse(r.out); } catch { /* not JSON */ }
    if (!parsed || typeof parsed !== "object") {
      const lower = r.err.toLowerCase();
      let hint = classifyCookieError(r.err, settings.prefs.cookies) ?? undefined;
      if (!hint && (lower.includes("private") || lower.includes("unavailable") || lower.includes("does not exist"))) {
        hint = "This video or playlist is private, deleted, or region-restricted. If you own or have access to it, configure browser cookies in Settings -> Authorization.";
      }
      return { url, error: (r.err || "").trim() || "Could not read this link. Check that it is a public, direct video or playlist page.", errorHint: hint };
    }
    if (Array.isArray(parsed.entries)) {
      const validEntries = parsed.entries.filter((e: any) => e && e.title !== "[Private video]" && e.title !== "[Deleted video]");
      const pTitle = parsed.title ?? parsed.playlist_title ?? "Playlist";
      const pThumb = parsed.thumbnails?.at(-1)?.url ?? validEntries[0]?.thumbnail ?? validEntries[0]?.thumbnails?.at(-1)?.url ?? null;
      const videos = validEntries.map((e: any) => mapVideoEntry(e, url, pTitle));
      if (videos.length === 0) {
        return {
          url,
          error: "This playlist is empty, private, or unavailable.",
          errorHint: "If it's a private playlist, enable browser cookies or import cookies.txt in Settings -> Authorization.",
        };
      }
      return {
        url,
        isPlaylist: true,
        isCombinedVideoPlaylist: canon.isCombinedVideoPlaylist,
        playlistTitle: pTitle,
        playlistId: parsed.id ?? canon.playlistId,
        playlistThumbnail: pThumb,
        playlistCount: videos.length,
        uploader: parsed.uploader ?? parsed.channel ?? undefined,
        videos,
      };
    }

    const single = mapVideoEntry(parsed, url, null);
    return {
      url,
      isPlaylist: false,
      isCombinedVideoPlaylist: canon.isCombinedVideoPlaylist,
      playlistId: canon.playlistId || undefined,
      videos: [single],
    };
  } catch (e) {
    return { url, error: String(e) };
  }
}

// ===============================================================
// FILE SIZE ESTIMATE CACHE
// ===============================================================
const infoCache = new Map<string, any>();
const infoWaiters: (() => void)[] = [];
let infoSlots = 0;

function engineHint(kind: string): string {
  if (kind === "expired") return "Open the page that plays the video, copy a fresh .m3u8 link and try again. If the site requires it, type that page's address under Stream options > Referer.";
  if (kind === "drm") return "DRM-protected streams are not supported.";
  if (kind === "live") return "Wait until the stream has finished, then use the final playlist link.";
  if (kind === "notHls") return "The link must point directly to a .m3u8 playlist file, not to a web page.";
  return "Check your internet connection and that the link is correct.";
}

/** Analysis for direct .m3u8 playlists and direct media files (no yt-dlp involved). */
async function getEngineMetadata(url: string, headers: ReturnType<typeof sanitizeHeaders>): Promise<MetadataResult> {
  const canonical = canonicalStreamUrl(url);
  try {
    if (isHlsUrl(url)) {
      const info = await inspectHls(url, headers);
      const variants = info.variants.map((v) => ({
        label: v.label, height: v.height, width: v.width, fps: v.fps, bandwidth: v.bandwidth, videoCodec: v.videoCodec, audioCodec: v.audioCodec, audioOnly: v.audioOnly, estimatedBytes: estimateHlsBytes(info, v),
      }));
      return {
        url,
        videos: [{
          id: shortId(canonical), title: titleFromUrl(url), source: "web", url, canonicalUrl: canonical, thumbnail: null,
          duration: info.durationSec ? Math.round(info.durationSec) : null, playlist: null, heights: info.variants.filter((v) => v.height).map((v) => v.height),
          engine: "hls", qualityOptions: qualityLabels(info),
          stream: { kind: info.kind, segmentCount: info.segmentCount, encryption: info.encryption?.method ?? null, hasSeparateAudio: info.hasSeparateAudio, variants, estimatedBytes: info.kind === "media" ? null : undefined },
        }],
      };
    }
    const d = await inspectDirect(url, headers);
    return {
      url,
      videos: [{
        id: shortId(canonical), title: d.filename.replace(/\.[^.]+$/, ""), source: "web", url, canonicalUrl: canonical, thumbnail: null, duration: null, playlist: null, heights: [],
        engine: "direct", qualityOptions: ["Original file"], stream: { size: d.size, ext: d.ext, rangeSupported: d.rangeSupported, isAudio: d.isAudio, contentType: d.contentType },
      }],
    };
  } catch (e) {
    const kind = e instanceof HlsError || e instanceof DirectError ? e.kind : "unreachable";
    return { url, error: e instanceof Error ? e.message : String(e), errorHint: engineHint(kind) };
  }
}

async function getInfo(url: string) {
  if (infoCache.has(url)) return infoCache.get(url);
  while (infoSlots >= 3) await new Promise<void>((r) => infoWaiters.push(r));
  infoSlots++;
  try {
    if (infoCache.has(url)) return infoCache.get(url);
    const r = await runYtdlp(["-J", "--no-playlist", "--no-warnings", url]);
    let info = null;
    if (r.ok) {
      const j = JSON.parse(r.out);
      info = {
        duration: j.duration ?? 0,
        formats: (j.formats ?? []).map((f: any) => ({
          width: f.width,
          height: f.height,
          tbr: f.tbr,
          vbr: f.vbr,
          abr: f.abr,
          vcodec: f.vcodec,
          acodec: f.acodec,
          ext: f.ext,
          filesize: f.filesize,
          filesize_approx: f.filesize_approx,
        })),
      };
    }
    infoCache.set(url, info);
    return info;
  } finally {
    infoSlots--;
    infoWaiters.shift()?.();
  }
}

// ===============================================================
// SPEED LIMITER + JOB MANAGER + QUEUES
// ===============================================================
const PRIORITY_RANK: Record<Priority, number> = { high: 3, normal: 2, low: 1 };

function globalLimitStr(): string {
  if (settings.speed === "unlimited") return "";
  if (settings.speed === "medium") return settings.speedMedium;
  if (settings.speed === "slow") return settings.speedSlow;
  if (settings.speed === "custom") return settings.speedCustom;
  return "";
}

function getQueue(id: string): DownloadQueue {
  return queues.find((q) => q.id === id) ?? queues[0];
}

function effectiveMaxParallel(): number {
  return clampInt(settings.prefs.parallel, 1, 6, MAX_PARALLEL);
}

function effectiveRateLimitForJob(job: Job, activeCount: number): string {
  const q = getQueue(job.queueId);
  const rawLimit = q.speedLimit?.trim() ? q.speedLimit.trim() : globalLimitStr();
  if (!rawLimit) return "";
  if (settings.speedMode === "per-download") return rawLimit;
  const totalBps = limitStringToBytesPerSec(rawLimit);
  if (!totalBps) return "";
  const divisor = Math.max(1, activeCount);
  return bytesPerSecToLimitString(totalBps / divisor);
}

let engineRunners: ReturnType<typeof createEngineRunners> | null = null;
const getEngines = () =>
  (engineRunners ??= createEngineRunners({
    prefs: () => settings.prefs, ffmpeg: FFMPEG, defaultDir: DEFAULT_DIR, jobs, procs, killTree, rateLimitFor: effectiveRateLimitForJob,
    activeCount: () => [...jobs.values()].filter((j) => j.status === "downloading").length,
    save: scheduleSaveJobs, notify: (t, ti, m, id, f) => pushNotification(t, ti, m, id, f), pump, log,
  }));

async function restartRunning() {
  const toRestart: Job[] = [];
  for (const job of jobs.values()) {
    if (job.status !== "downloading") continue;
    // HLS would restart from zero, and direct downloads already re-read the limit live: neither is restarted.
    if (job.engine === "hls" || job.engine === "direct") continue;
    const c = procs.get(job.id);
    procs.delete(job.id);
    job.status = "queued";
    job.speed = "";
    job.speedBytes = 0;
    job.eta = "";
    toRestart.push(job);
    if (c) await killTree(c);
  }
  if (toRestart.length) {
    scheduleSaveJobs();
    pump();
  }
}

function pump() {
  const maxP = effectiveMaxParallel();
  const activeJobs = [...jobs.values()].filter((j) => j.status === "downloading");
  let active = activeJobs.length;

  const activePerQueue = new Map<string, number>();
  for (const j of activeJobs) {
    activePerQueue.set(j.queueId, (activePerQueue.get(j.queueId) ?? 0) + 1);
  }

  const queued = [...jobs.values()]
    .filter((j) => {
      if (j.status !== "queued") return false;
      const q = getQueue(j.queueId);
      if (q.paused) return false;
      const qMax = clampInt(q.maxParallel, 1, 6, maxP);
      if ((activePerQueue.get(j.queueId) ?? 0) >= qMax) return false;
      return true;
    })
    .sort((a, b) => {
      const pd = PRIORITY_RANK[b.priority] - PRIORITY_RANK[a.priority];
      if (pd !== 0) return pd;
      if (a.order !== b.order) return a.order - b.order;
      return a.createdAt - b.createdAt;
    });

  // Predict final active count for accurate global speed division
  const slotsAvailable = Math.max(0, maxP - active);
  const batchSize = Math.min(slotsAvailable, queued.length);
  const projectedActive = active + batchSize;

  for (let i = 0; i < batchSize; i++) {
    const job = queued[i];
    const q = getQueue(job.queueId);
    const qMax = clampInt(q.maxParallel, 1, 6, maxP);
    const curQ = activePerQueue.get(job.queueId) ?? 0;
    if (curQ >= qMax) continue;
    active++;
    activePerQueue.set(job.queueId, curQ + 1);
    runJob(job, projectedActive);
  }
}

async function runJob(job: Job, activeCount = 1) {
  job.status = "downloading";
  job.error = "";
  job.errorDetails = "";
  if (!job.startedAt) job.startedAt = Date.now();
  scheduleSaveJobs();
  if (job.engine === "hls") return getEngines().runHlsJob(job, activeCount);
  if (job.engine === "direct") return getEngines().runDirectJob(job, activeCount);

  const useSpotdlLegacy = job.source === "spotify" && !job.spotifyMeta?.matchedTitle && setup.hasSpotdl;
  const limitRate = effectiveRateLimitForJob(job, activeCount);

  try {
    if (!isAbsolute(job.dir)) throw new Error(`Save folder must be a full path, e.g. ${DEFAULT_DIR}`);
    const outDir = settings.prefs.subfolders && job.folder ? join(job.dir, job.folder) : job.dir;
    await Deno.mkdir(outDir, { recursive: true });

    const args = useSpotdlLegacy
      ? [
          "download",
          job.url,
          "--output",
          join(outDir, "{artists} - {title}.{output-ext}"),
          "--ffmpeg",
          FFMPEG,
          "--format",
          AUDIO_EXT[job.aformat] ?? "mp3",
          "--bitrate",
          (BITRATE[job.abitrate] ?? "320K").toLowerCase(),
        ]
      : ytdlpArgs(job, settings.prefs, limitRate);

    const child = new Deno.Command(useSpotdlLegacy ? SPOTDL : YTDLP, {
      args,
      stdout: "piped",
      stderr: "piped",
    }).spawn();
    procs.set(job.id, child);

    // ---- Live progress tracking (handles video + audio as two separate streams) ----
    const expectedStreams = job.vformat !== "none" && job.aformat !== "none" && !useSpotdlLegacy ? 2 : 1;
    let lastDl = 0;
    let lastTot = 0;
    let finishedBytes = 0;
    let streamIdx = 0;
    let sawTemplate = false;

    const handleLine = (rawLine: string) => {
      const line = rawLine.trim();
      if (!line) return;
      if (line.startsWith("GRABBER_FILEPATH:")) {
        job.file = line.slice("GRABBER_FILEPATH:".length).trim();
        return;
      }

      const pt = parseProgressTemplate(line);
      if (pt) {
        sawTemplate = true;
        // A new stream started (e.g. audio after video): counter dropped back near zero
        if (lastDl > 0 && pt.downloaded < lastDl * 0.5) {
          finishedBytes += lastTot || lastDl;
          streamIdx++;
        }
        lastDl = pt.downloaded;
        if (pt.total > 0) lastTot = pt.total;

        const cumDone = finishedBytes + pt.downloaded;
        let expected = 0;
        if (expectedStreams === 2 && streamIdx === 0) {
          expected = job.estimatedBytes && job.estimatedBytes > pt.total ? job.estimatedBytes : pt.total * 1.1;
        } else {
          expected = finishedBytes + pt.total;
        }
        if (expected > 0) {
          job.progress = Math.max(job.progress, Math.min(99, (cumDone / expected) * 100));
          job.totalBytes = Math.round(expected);
          job.downloadedBytes = Math.round(Math.min(cumDone, expected));
        }
        job.speedBytes = pt.speedBytes;
        job.speed = formatSpeed(pt.speedBytes);
        job.eta = formatEta(pt.etaSec);
        return;
      }

      const fm =
        line.match(/^\[(?:download|ExtractAudio)\] Destination: (.+)$/) ??
        line.match(/^\[VideoRemuxer\].*Destination: (.+)$/) ??
        line.match(/^\[Merger\] Merging formats into "(.+)"$/) ??
        line.match(/^\[download\] (.+) has already been downloaded$/);
      if (fm) job.file = fm[1].trim();

      // Fallback: classic yt-dlp progress text (only if the template never arrived)
      if (!sawTemplate) {
        const p = parseProgress(line);
        if (p) {
          job.progress = Math.max(job.progress, Math.min(99, p.percent));
          if (p.totalBytes > 0) {
            job.totalBytes = p.totalBytes;
            job.downloadedBytes = Math.round((p.percent / 100) * p.totalBytes);
          }
          job.speed = p.speed;
          job.speedBytes = p.speedBytes;
          job.eta = p.eta;
        }
      }
    };

    // Read stderr line-by-line: progress can arrive on either pipe; keep real errors for failure messages.
    const errTextPromise = (async () => {
      let text = "";
      let buf = "";
      const r = child.stderr.pipeThrough(new TextDecoderStream()).getReader();
      while (true) {
        const { value, done } = await r.read();
        if (done) break;
        buf += value;
        const ls = buf.split(/\r\n|\n|\r/);
        buf = ls.pop() ?? "";
        for (const l of ls) {
          if (l.includes("GRABBER_PROG|") || l.startsWith("[download]")) handleLine(l);
          else text += l + "\n";
        }
      }
      if (buf) text += buf;
      return text;
    })();

    if (useSpotdlLegacy) {
      job.progress = Math.max(job.progress, 30);
      job.speed = "spotDL…";
    }

    const reader = child.stdout.pipeThrough(new TextDecoderStream()).getReader();
    let buffer = "";
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      buffer += value;
      const lines = buffer.split(/\r?\n/);
      buffer = lines.pop() ?? "";
      for (const line of lines) handleLine(line);
    }
    if (buffer) handleLine(buffer);

    const status = await child.status;
    const err = await errTextPromise;
    if (procs.get(job.id) !== child) return;
    procs.delete(job.id);

    if (status.success) {
      // Verify actual output with FFprobe & clean up duplicate thumbnails
      const probe = job.file ? await probeMedia(job.file) : null;
      if (probe) {
        job.actual = probe;
        if (probe.size) {
          job.totalBytes = probe.size;
          job.downloadedBytes = probe.size;
        }
      }
      if (job.file) {
        const thumbRes = await verifyAndCleanupThumbnails(
          job.file,
          Boolean(settings.prefs.thumbs),
          job.vformat === "none",
          probe,
        );
        job.thumbnailStatus = thumbRes.status;
        job.thumbnailSidecar = thumbRes.sidecar;
        // Re-probe size if ffmpeg embedded cover art
        if (thumbRes.status === "embedded" && !probe?.thumbnailEmbedded) {
          const updated = await probeMedia(job.file);
          if (updated) job.actual = updated;
        }
      }

      job.status = "done";
      job.progress = 100;
      job.speed = "";
      job.speedBytes = 0;
      job.eta = "";
      job.completedAt = Date.now();
      job.fileMissing = job.file ? !(await exists(job.file)) : false;
      scheduleSaveJobs();
      pushNotification("done", "Download complete", job.title, job.id, "nDone");
    } else {
      const maxRetries = clampInt(settings.prefs.retries, 0, 10, 3);
      const cookieHint = classifyCookieError(err, settings.prefs.cookies);
      const shortErr = cookieHint || err.trim().split("\n").slice(-2).join(" ") || "Download failed";

      if (!cookieHint && job.retryCount < maxRetries) {
        job.retryCount++;
        job.status = "queued";
        job.speed = "";
        job.speedBytes = 0;
        job.eta = "";
        job.error = `Retrying (${job.retryCount}/${maxRetries})…`;
        job.errorDetails = err.trim();
        scheduleSaveJobs();
        const delayMs = clampInt(settings.prefs.retryDelay, 1, 60, 3) * 1000;
        setTimeout(() => pump(), delayMs);
        return;
      }

      job.status = "error";
      job.speed = "";
      job.speedBytes = 0;
      job.eta = "";
      job.error = shortErr;
      job.errorDetails = err.trim();
      scheduleSaveJobs();
      pushNotification("error", "Download failed", `${job.title}: ${shortErr}`, job.id, "nFail");
    }
  } catch (e) {
    procs.delete(job.id);
    job.status = "error";
    job.speed = "";
    job.speedBytes = 0;
    job.eta = "";
    job.error = e instanceof Error ? e.message : String(e);
    scheduleSaveJobs();
    pushNotification("error", "Download failed", `${job.title}: ${job.error}`, job.id, "nFail");
  }
  pump();
}

function createJob(v: Partial<Job> & { url: string }, auto = false): Job {
  const d = settings.defaults;
  const canon = canonicalizeUrl(v.url);
  // pick the engine from the link: .m3u8 -> HLS engine, plain media file -> Direct engine, everything else -> yt-dlp
  const engine: Job["engine"] = v.engine === "hls" || v.engine === "direct" ? v.engine : isHlsUrl(v.url) ? "hls" : isDirectMediaUrl(v.url) ? "direct" : undefined;
  const streamKey = engine ? canonicalStreamUrl(v.url) : "";
  const job: Job = {
    id: crypto.randomUUID(),
    url: v.url,
    canonicalUrl: engine ? streamKey : v.canonicalUrl || canon.canonicalUrl,
    videoId: engine ? v.videoId || shortId(streamKey) : v.videoId || canon.videoId,
    platform: engine ? engine : v.platform || canon.platform,
    engine,
    streamHeaders: engine ? sanitizeHeaders(v.streamHeaders) : undefined,
    container: engine === "hls" && (v.container === "mp4" || v.container === "mkv") ? v.container : engine === "hls" ? "auto" : undefined,
    title: v.title || (engine === "hls" ? titleFromUrl(v.url) : v.url),
    uploader: v.uploader,
    thumbnail: v.thumbnail ?? null,
    duration: v.duration ?? null,
    source: engine ? "web" : v.source === "spotify" ? "spotify" : "youtube",
    vformat: v.vformat || (v.source === "spotify" ? "none" : d.vformat),
    aformat: v.aformat || d.aformat,
    quality: engine === "hls" ? v.quality || "Best available" : v.quality || d.quality,
    abitrate: v.abitrate || d.abitrate,
    dir: v.dir || settings.dir || DEFAULT_DIR,
    folder: safeName(v.folder),
    queueId: v.queueId || "default",
    priority: v.priority || "normal",
    order: typeof v.order === "number" ? v.order : ++orderCounter,
    status: "queued",
    progress: 0,
    speed: "",
    speedBytes: 0,
    downloadedBytes: 0,
    totalBytes: 0,
    estimatedBytes: v.estimatedBytes ?? null,
    eta: "",
    error: "",
    auto,
    file: "",
    retryCount: 0,
    createdAt: Date.now(),
    playlistTitle: v.playlistTitle,
    spotifyMeta: v.spotifyMeta,
  };
  jobs.set(job.id, job);
  scheduleSaveJobs();
  return job;
}

async function jobAction(action: string, ids?: string[], extra?: { priority?: Priority; queueId?: string }) {
  const targets = ids && ids.length > 0 ? ids.map((id) => jobs.get(id)).filter(Boolean) as Job[] : [...jobs.values()];
  for (const job of targets) {
    const child = procs.get(job.id);
    if (action === "pause" && job.engine === "hls" && job.status === "downloading") {
      // FFmpeg cannot resume a partially copied HLS stream, so pausing would silently throw the progress away.
      pushNotification("info", "HLS downloads can't be paused", `${job.title}: let it finish, or cancel it and retry later.`, job.id);
    } else if (action === "pause" && (job.status === "downloading" || job.status === "queued")) {
      job.status = "paused";
      job.speed = "";
      job.speedBytes = 0;
      job.eta = "";
      procs.delete(job.id);
      if (child) await killTree(child);
      pushNotification("paused", "Download paused", job.title, job.id);
    } else if (action === "resume" && job.status === "paused") {
      job.status = "queued";
      job.error = "";
      pushNotification("resumed", "Download resumed", job.title, job.id);
    } else if (action === "retry" && (job.status === "error" || job.status === "paused")) {
      job.status = "queued";
      job.error = "";
      job.retryCount = 0;
    } else if (action === "restart") {
      procs.delete(job.id);
      if (child) await killTree(child);
      await cleanupJobTempFiles(job, [...jobs.values()].filter((o) => o.id !== job.id && o.status !== "done"));
      job.status = "queued";
      job.progress = 0;
      job.downloadedBytes = 0;
      job.speed = "";
      job.speedBytes = 0;
      job.eta = "";
      job.error = "";
      job.retryCount = 0;
    } else if (action === "cancel" || action === "remove") {
      procs.delete(job.id);
      if (child) await killTree(child);
      if (job.status !== "done") {
        await cleanupJobTempFiles(job, [...jobs.values()].filter((o) => o.id !== job.id && o.status !== "done"));
      }
      jobs.delete(job.id);
    } else if (action === "clear-done" && (job.status === "done" || job.status === "error")) {
      jobs.delete(job.id);
    } else if (action === "set-priority" && extra?.priority) {
      job.priority = extra.priority;
    } else if (action === "move-queue" && extra?.queueId) {
      job.queueId = extra.queueId;
    }
  }
  scheduleSaveJobs();
  pump();
}

// ===============================================================
// SCHEDULER
// ===============================================================
function computeNextRun(baseTs: number, recurrence: ScheduleItem["recurrence"]): number {
  const step = recurrence === "daily" ? 86400000 : recurrence === "weekly" ? 7 * 86400000 : 0;
  if (!step) return baseTs;
  let next = baseTs + step;
  while (next <= Date.now()) next += step;
  return next;
}

async function tickSchedules() {
  if (setup.state !== "ready") return;
  const now = Date.now();
  let changed = false;

  for (const s of schedules) {
    if (!s.enabled || !s.nextRun || s.nextRun > now) continue;
    changed = true;
    s.lastRun = now;

    if (s.targetType === "queue" && s.queueId) {
      const q = queues.find((x) => x.id === s.queueId);
      if (q) {
        q.paused = false;
        saveQueues(queues);
        s.lastStatus = `Started queue "${q.name}"`;
        pushNotification("schedule", "Scheduled queue started", `Queue "${q.name}" started by schedule "${s.name}".`, undefined, "nSchedule");
      }
    } else if (s.targetType === "url" && s.url) {
      const meta = await getMetadata(s.url);
      if (meta.videos?.length) {
        for (const v of meta.videos) {
          createJob({
            url: v.url,
            canonicalUrl: v.canonicalUrl,
            videoId: v.id,
            title: v.title,
            uploader: v.uploader,
            thumbnail: v.thumbnail,
            duration: v.duration,
            source: v.source,
            vformat: s.options?.vformat || settings.defaults.vformat,
            aformat: s.options?.aformat || settings.defaults.aformat,
            quality: s.options?.quality || settings.defaults.quality,
            abitrate: s.options?.abitrate || settings.defaults.abitrate,
            dir: s.options?.dir || settings.dir || DEFAULT_DIR,
            folder: meta.isPlaylist ? v.playlist || meta.playlistTitle || "" : "",
          });
        }
        s.lastStatus = `Queued ${meta.videos.length} item(s)`;
        pushNotification("schedule", "Scheduled download started", `"${s.name}" queued ${meta.videos.length} item(s).`, undefined, "nSchedule");
      } else {
        s.lastStatus = meta.error || "Failed to load URL";
        pushNotification("error", "Scheduled download failed", `"${s.name}": ${s.lastStatus}`, undefined, "nFail");
      }
    }

    if (s.recurrence === "once") {
      s.enabled = false;
    } else {
      s.nextRun = computeNextRun(s.nextRun, s.recurrence);
    }
  }

  if (changed) {
    saveSchedules(schedules);
    pump();
  }
}

// ===============================================================
// SUBSCRIPTIONS (followed channels)
// ===============================================================
async function flatList(url: string, n: number) {
  const r = await runYtdlp(["--flat-playlist", "--dump-json", "--no-warnings", "--playlist-end", String(n), url]);
  return r.out
    .split("\n")
    .filter(Boolean)
    .map((l) => {
      try {
        return JSON.parse(l);
      } catch {
        return null;
      }
    })
    .filter(Boolean);
}

async function addChannel(rawUrl: string) {
  const url = channelBase(rawUrl.trim());
  if (!CHANNEL_RE.test(url)) throw new Error("That doesn't look like a YouTube channel link (e.g. https://youtube.com/@name)");
  if (settings.channels.some((c) => c.url === url)) throw new Error("Already following this channel");
  const entries = await flatList(`${url}/videos`, 30);
  if (!entries.length) throw new Error("Could not read that channel");
  settings.channels.push({
    url,
    name: entries[0].channel ?? entries[0].uploader ?? url,
    seen: entries.map((e) => e.id),
    last: Date.now(),
  });
  saveSettings();
}

let polling = false;
async function pollChannels() {
  if (polling || setup.state !== "ready") return;
  polling = true;
  try {
    for (const ch of settings.channels) {
      if (Date.now() - ch.last < settings.checkMinutes * 60000) continue;
      ch.last = Date.now();
      const fresh = (await flatList(`${ch.url}/videos`, 10)).filter((e) => !ch.seen.includes(e.id)).reverse();
      for (const e of fresh) {
        createJob(
          {
            url: e.webpage_url ?? e.url ?? `https://www.youtube.com/watch?v=${e.id}`,
            title: e.title,
            uploader: ch.name,
            thumbnail: e.thumbnails?.at(-1)?.url,
            duration: e.duration,
            folder: settings.prefs.channelFolders ? ch.name : "",
          },
          true,
        );
        ch.seen.push(e.id);
      }
      ch.seen = ch.seen.slice(-500);
      if (fresh.length) {
        log(`Channel ${ch.name}: ${fresh.length} new video(s)`);
        pushNotification("info", "New channel uploads", `${ch.name}: ${fresh.length} new video(s) queued`, undefined, "nSub");
      }
      saveSettings();
      pump();
    }
  } catch (e) {
    log(`poll error: ${e}`);
  } finally {
    polling = false;
  }
}

// ===============================================================
// NATIVE FOLDER PICKER
// ===============================================================
async function browseFolder(): Promise<string | null> {
  const cmd = IS_WIN
    ? new Deno.Command("powershell.exe", { args: ["-NoProfile", "-STA", "-Command", PS_FOLDER_DIALOG], stdout: "piped", stderr: "null" })
    : IS_MAC
    ? new Deno.Command("osascript", { args: ["-e", 'POSIX path of (choose folder with prompt "Choose download folder")'], stdout: "piped", stderr: "null" })
    : new Deno.Command("zenity", { args: ["--file-selection", "--directory", "--title=Choose download folder"], stdout: "piped", stderr: "null" });
  const r = await cmd.output();
  let p = new TextDecoder().decode(r.stdout).trim();
  if (!r.success || !p) return null;
  if (p.length > 3 && /[\\/]$/.test(p)) p = p.slice(0, -1);
  return p;
}

// ===============================================================
// MEDIA STREAMING (Range support for Media Library inline preview)
// ===============================================================
function isPathInsideAllowedRoots(filePath: string): boolean {
  const target = resolve(filePath).toLowerCase();
  const sep = IS_WIN ? "\\" : "/";
  const roots = [settings.dir || DEFAULT_DIR, DEFAULT_DIR].filter(Boolean).map((r) => resolve(r).toLowerCase().replace(/[\\/]+$/, ""));
  // must be the folder itself or inside it (a plain startsWith would also accept "...\\Grabber-other")
  if (roots.some((r) => target === r || target.startsWith(r + sep))) return true;
  for (const j of jobs.values()) {
    if (j.file && resolve(j.file).toLowerCase() === target) return true;
  }
  return false;
}

const MIME_BY_EXT: Record<string, string> = {
  ".mp4": "video/mp4",
  ".mkv": "video/x-matroska",
  ".webm": "video/webm",
  ".mov": "video/quicktime",
  ".mp3": "audio/mpeg",
  ".m4a": "audio/mp4",
  ".aac": "audio/aac",
  ".opus": "audio/opus",
  ".ogg": "audio/ogg",
  ".flac": "audio/flac",
  ".wav": "audio/wav",
};

// Only real web links (or Spotify links) may become jobs. Anything else is rejected so it can never be treated as a yt-dlp option.
function isDownloadableUrl(u: unknown): boolean {
  if (typeof u !== "string") return false;
  const t = u.trim();
  return /^https?:\/\/\S+$/i.test(t) || /^spotify:(track|playlist|album):[A-Za-z0-9]+$/.test(t);
}
const EXEC_EXTS = new Set([".exe", ".bat", ".cmd", ".com", ".msi", ".ps1", ".psm1", ".vbs", ".vbe", ".js", ".jse", ".wsf", ".lnk", ".scr", ".cpl", ".reg", ".hta", ".jar", ".sh", ".command", ".app", ".dll", ".pif"]);

async function serveMediaFile(req: Request, filePath: string): Promise<Response> {
  if (!isPathInsideAllowedRoots(filePath)) return json({ error: "Access denied" }, 403);
  const st = await Deno.stat(filePath).catch(() => null);
  if (!st || !st.isFile) return json({ error: "File not found" }, 404);
  const mime = MIME_BY_EXT[extname(filePath).toLowerCase()] ?? "application/octet-stream";
  const total = st.size;
  const range = req.headers.get("range");
  if (range) {
    // supports "bytes=START-", "bytes=START-END" and "bytes=-SUFFIX"; streams in chunks (never loads the whole range into memory)
    const m = range.match(/^bytes=(\d*)-(\d*)$/);
    let start = 0, end = total - 1, valid = false;
    if (m && (m[1] || m[2])) {
      if (!m[1]) { const n = Number(m[2]); start = Math.max(0, total - n); end = total - 1; }
      else { start = Number(m[1]); end = m[2] ? Math.min(Number(m[2]), total - 1) : total - 1; }
      valid = Number.isFinite(start) && Number.isFinite(end) && start <= end && start < total;
    }
    if (!valid) return new Response(null, { status: 416, headers: { "Content-Range": `bytes */${total}` } });
    const len = end - start + 1, file = await Deno.open(filePath, { read: true });
    await file.seek(start, Deno.SeekMode.Start);
    let remaining = len;
    const stream = new ReadableStream<Uint8Array>({
      async pull(controller) {
        if (remaining <= 0) { file.close(); controller.close(); return; }
        const buf = new Uint8Array(Math.min(262144, remaining));
        const n = await file.read(buf);
        if (n === null) { file.close(); controller.close(); return; }
        remaining -= n;
        controller.enqueue(buf.subarray(0, n));
      },
      cancel() { try { file.close(); } catch { /* already closed */ } },
    });
    return new Response(stream, {
      status: 206,
      headers: { "Content-Type": mime, "Content-Range": `bytes ${start}-${end}/${total}`, "Accept-Ranges": "bytes", "Content-Length": String(len) },
    });
  }
  const f = await Deno.open(filePath, { read: true });
  return new Response(f.readable, {
    headers: { "Content-Type": mime, "Content-Length": String(total), "Accept-Ranges": "bytes" },
  });
}

// ===============================================================
// HTTP SERVER
// ===============================================================
async function runServer() {
  log(`Server starting (${APP_NAME} v${VERSION})`);
  hideConsoleOnWindows();
  loadSettings();
  queues = loadQueues();
  schedules = loadSchedules();
  notifications = loadNotifications();
  const restoredJobs = await loadJobsFromDisk(Boolean(settings.prefs.history));
  for (const j of restoredJobs) {
    jobs.set(j.id, j);
    if (j.order > orderCounter) orderCounter = j.order;
  }

  Deno.serve({
    port: PORT,
    hostname: "127.0.0.1",
    onListen: () => log(`Listening on port ${PORT}`),
    onError: (e) => {
      log(`Request error: ${e}`);
      return json({ error: String(e) }, 500);
    },
  }, async (req) => {
    const url = new URL(req.url);
    const path = url.pathname;

    // Same-origin only
    const origin = req.headers.get("origin");
    if (origin && origin !== `http://localhost:${PORT}` && origin !== `http://127.0.0.1:${PORT}`) {
      return json({ error: "Forbidden" }, 403);
    }

    if (path === "/api/setup-status") return json(setup);
    if (path === "/api/tray-msg") {
      const m = trayMsg;
      trayMsg = "";
      return json({ msg: m });
    }
    if (path === "/api/window-closed" && req.method === "POST") {
      trayMsg = `${APP_NAME} is running in the background. Double-click this icon to open it.`;
      return json({ ok: true });
    }
    if (path === "/api/quit" && req.method === "POST") {
      saveJobsToDisk(jobs, Boolean(settings.prefs.history));
      setTimeout(async () => {
        for (const c of procs.values()) await killTree(c);
        await stopTray();
        if (parentPid && IS_WIN) {
          await new Deno.Command("taskkill", { args: ["/PID", String(parentPid), "/T", "/F"], stdout: "null", stderr: "null" })
            .output()
            .catch(() => {});
        } else if (parentPid && !IS_WIN) {
          // macOS/Linux: also close the window process so "Quit Completely" really quits
          try {
            Deno.kill(parentPid, "SIGTERM");
          } catch { /* already closed */ }
        }
        Deno.exit(0);
      }, 150);
      return json({ ok: true });
    }

    if (path === "/") {
      if (setup.state !== "ready") return new Response(SPLASH_HTML, { headers: { "Content-Type": "text/html; charset=utf-8" } });
      return new Response(await Deno.readTextFile(new URL("./index.html", import.meta.url)), {
        headers: { "Content-Type": "text/html; charset=utf-8" },
      });
    }
    if (setup.state !== "ready") return json({ error: "Still setting up, please wait." }, 503);

    try {
      if (path === "/api/config") {
        return json({
          appName: APP_NAME,
          defaultDir: DEFAULT_DIR,
          appDir: APP_DIR,
          os: Deno.build.os,
          arch: Deno.build.arch,
          hasSpotdl: setup.hasSpotdl,
          hasFfprobe: setup.hasFfprobe,
          version: VERSION,
          canStartup: IS_WIN,
          canTray: IS_WIN,
        });
      }

      if (path === "/api/settings") {
        if (req.method === "POST") {
          const b = await req.json();
          for (const k of ["speedMedium", "speedSlow", "speedCustom"] as const) {
            if (b[k] !== undefined && !LIMIT_RE.test(String(b[k]).trim())) {
              throw new Error("Speed limits should look like 2M, 500K, or 1.5M");
            }
          }
          if (b.speed !== undefined && !["unlimited", "medium", "slow", "custom"].includes(String(b.speed))) throw new Error("Invalid speed mode");
          if (b.speedMode !== undefined && !["global", "per-download"].includes(String(b.speedMode))) throw new Error("Invalid speed scope");
          if (b.speed === "custom" && b.speedCustom === undefined && !LIMIT_RE.test(String(settings.speedCustom ?? ""))) throw new Error("Set a custom speed first (for example 3M)");
          for (const k of ["dir", "speed", "speedMode", "speedCustom", "speedMedium", "speedSlow"] as const) {
            if (b[k] !== undefined) (settings as any)[k] = typeof b[k] === "string" ? b[k].trim() : b[k];
          }
          if (b.checkMinutes !== undefined) settings.checkMinutes = clampInt(b.checkMinutes, 0, 1440, 60);
          if (b.defaults) Object.assign(settings.defaults, b.defaults);
          if (Array.isArray(b.customPresets)) settings.customPresets = b.customPresets;
          if (b.appearance) {
            settings.appearance = {
              ...settings.appearance,
              ...b.appearance,
              effects: { ...(settings.appearance.effects ?? {}), ...(b.appearance.effects ?? {}) },
              accessibility: { ...(settings.appearance.accessibility ?? {}), ...(b.appearance.accessibility ?? {}) },
            };
          }
          const speedChanged = ["speed", "speedMode", "speedCustom", "speedMedium", "speedSlow"].some((k) => b[k] !== undefined);
          if (b.prefs) {
            const old = { ...settings.prefs };
            for (const k of Object.keys(APP_PREFS)) {
              if (b.prefs[k] === undefined) continue;
              const dflt = (APP_PREFS as Record<string, unknown>)[k], v = b.prefs[k];
              if (typeof dflt === "boolean") settings.prefs[k] = v === true || v === "true";
              else if (typeof dflt === "number") settings.prefs[k] = clampInt(v, k === "retries" ? 0 : k === "timeout" ? 5 : 1, k === "timeout" ? 300 : k === "retries" ? 50 : k === "parallel" ? 6 : 100000, Number(dflt));
              else settings.prefs[k] = String(v).slice(0, 500);
            }
            if (old.startup !== settings.prefs.startup) await setStartup(!!settings.prefs.startup);
            if (old.tray !== settings.prefs.tray) {
              if (settings.prefs.tray) startTray();
              else await stopTray();
            }
          }
          saveSettings();
          if (speedChanged) await restartRunning();
          else pump();
        }
        return json({
          ...settings,
          channels: settings.channels.map((c) => ({ url: c.url, name: c.name, last: c.last })),
        });
      }

      // Channels
      if (path === "/api/channels" && req.method === "POST") {
        await addChannel((await req.json()).url);
        return json({ ok: true });
      }
      if (path === "/api/channels/remove" && req.method === "POST") {
        const { url: u } = await req.json();
        settings.channels = settings.channels.filter((c) => c.url !== u);
        saveSettings();
        return json({ ok: true });
      }
      if (path === "/api/channels/check" && req.method === "POST") {
        for (const ch of settings.channels) ch.last = 0;
        await pollChannels();
        return json({ ok: true });
      }

      // Clipboard & Browse
      if (path === "/api/browse") return json({ path: await browseFolder() });
      if (path === "/api/clipboard") return json({ text: await readNativeClipboard() });

      // Storage space
      if (path === "/api/storage") {
        const target = url.searchParams.get("dir") || settings.dir || DEFAULT_DIR;
        return json(await getStorageInfo(target));
      }

      // Cookies & Authorization
      if (path === "/api/cookies/status") {
        const browser = url.searchParams.get("browser") || settings.prefs.cookies || "chrome";
        const [profiles, txt] = await Promise.all([
          BROWSERS.includes(browser) ? listBrowserProfiles(browser) : Promise.resolve([]),
          getCookiesTxtStatus(),
        ]);
        return json({ profiles, txt });
      }
      if (path === "/api/cookies/upload" && req.method === "POST") {
        const { content } = await req.json();
        return json(await saveCookiesTxt(String(content || "")));
      }
      if (path === "/api/cookies/clear" && req.method === "POST") {
        await clearCookiesTxt();
        return json({ ok: true });
      }
      if (path === "/api/cookies/test" && req.method === "POST") {
        const b = await req.json();
        return json(
          await testCookieExtraction(
            b.mode ?? settings.prefs.cookiesMode ?? "none",
            b.browser ?? settings.prefs.cookies ?? "none",
            b.profile ?? settings.prefs.cookiesProfile ?? "",
          ),
        );
      }

      // Estimates & Metadata
      if (path === "/api/hls/inspect" && req.method === "POST") {
        const b = await req.json();
        try {
          const info = await inspectHls(String(b.url || ""), sanitizeHeaders(b));
          return json({
            ...info,
            qualities: qualityLabels(info),
            variants: info.variants.map((v) => ({ ...v, estimatedBytes: estimateHlsBytes(info, v) })),
          });
        } catch (e) {
          const k = e instanceof HlsError ? e.kind : "unreachable";
          return json({ error: e instanceof Error ? e.message : String(e), kind: k, hint: engineHint(k) }, k === "drm" || k === "live" ? 422 : 400);
        }
      }
      if (path === "/api/estimate" && req.method === "POST") {
        const b = await req.json();
        if (isHlsUrl(String(b.url || "")) || isDirectMediaUrl(String(b.url || ""))) {
          return json({ bytes: null, minBytes: null, maxBytes: null, precision: "unknown" }); // engine items carry their own size from analysis
        }
        if (b.source === "spotify") {
          const abr = parseInt(BITRATE[b.abitrate] ?? "320", 10);
          const est = b.duration ? Math.round(abr * 125 * b.duration * 1.02) : null;
          return json({
            bytes: est,
            minBytes: est ? Math.round(est * 0.88) : null,
            maxBytes: est ? Math.round(est * 1.12) : null,
            precision: est ? "bitrate" : "unknown",
          });
        }
        const info = await getInfo(b.url);
        return json(
          info
            ? estimateBytes(info, { ...b, vcodecPref: settings.prefs.vcodecPref })
            : { bytes: null, minBytes: null, maxBytes: null, precision: "unknown" },
        );
      }

      if (path === "/api/metadata" && req.method === "POST") {
        const { urls, channel = {}, playlistMode, streamOptions } = await req.json();
        if (!Array.isArray(urls)) return json({ error: "urls must be an array" }, 400);
        const sHeaders = sanitizeHeaders(streamOptions);
        const results = await Promise.all(
          urls.map((u: string) => (isHlsUrl(u) || isDirectMediaUrl(u) ? getEngineMetadata(u, sHeaders) : getMetadata(u, channel[u], playlistMode))),
        );
        for (const r of results) {
          if (r.isPlaylist && r.videos?.length) {
            pushNotification(
              "playlist",
              "Playlist analyzed",
              `${r.playlistTitle || "Playlist"}: ${r.videos.length} item(s) loaded`,
            );
          }
        }
        return json(results);
      }

      // Spotify DL workflow
      if (path === "/api/spotify/analyze" && req.method === "POST") {
        const { url: spUrl } = await req.json();
        const col = await fetchSpotifyMetadata(
          String(spUrl || ""),
          String(settings.prefs.spotifyClientId || ""),
          String(settings.prefs.spotifyClientSecret || ""),
          setup.hasSpotdl,
        );
        const cArgs = commonArgs(settings.prefs);
        const matches = await Promise.all(col.tracks.slice(0, 50).map((t) => searchYouTubeMatchesForTrack(t, cArgs)));
        return json({ ...col, matches });
      }

      // Jobs CRUD & Actions
      if (path === "/api/jobs" && req.method === "GET") {
        lastUiPoll = Date.now();
        return json([...jobs.values()]);
      }
      if (path === "/api/jobs" && req.method === "POST") {
        const { items: rawItems, dir, queueId, priority, skipDuplicates } = await req.json();
        if (!Array.isArray(rawItems) || rawItems.length === 0) return json({ error: "items must be a non-empty array" }, 400);
        if (rawItems.length > 500) return json({ error: "Too many items in one request (max 500)" }, 400);
        const items = rawItems.filter((it: any) =>
          it && typeof it === "object" && isDownloadableUrl(it.url) &&
          (it.engine !== "hls" || isHlsUrl(it.url)) && (it.engine !== "direct" || isDirectMediaUrl(it.url))
        );
        if (items.length === 0) return json({ error: "No valid http(s) or Spotify links were provided" }, 400);
        const created: Job[] = [];
        const skippedDuplicates: string[] = [];

        const existingKeys = new Set(
          [...jobs.values()].map((j) => `${j.videoId || j.canonicalUrl || j.url}::${j.vformat}::${j.aformat}::${j.quality}`),
        );

        for (const it of items) {
          const canon = canonicalizeUrl(it.url);
          const key = `${it.videoId || canon.videoId || canon.canonicalUrl}::${it.vformat || settings.defaults.vformat}::${it.aformat || settings.defaults.aformat}::${it.quality || settings.defaults.quality}`;
          if (skipDuplicates && existingKeys.has(key)) {
            skippedDuplicates.push(it.title || it.url);
            continue;
          }
          existingKeys.add(key);
          created.push(
            createJob({
              ...it,
              dir: (dir || "").trim(),
              queueId: it.queueId || queueId || "default",
              priority: it.priority || priority || "normal",
            }),
          );
        }
        if (skippedDuplicates.length) {
          pushNotification("duplicate", "Duplicates skipped", `Skipped ${skippedDuplicates.length} duplicate item(s).`, undefined, "nDupe");
        }
        pump();
        return json({ ok: true, count: created.length, skippedDuplicates });
      }
      if (path === "/api/jobs/action" && req.method === "POST") {
        const { action, id, ids, priority, queueId } = await req.json();
        const targetIds = Array.isArray(ids) ? ids : id ? [id] : undefined;
        await jobAction(action, targetIds, { priority, queueId });
        return json({ ok: true });
      }
      if (path === "/api/jobs/reorder" && req.method === "POST") {
        const { id, direction } = await req.json();
        const job = jobs.get(id);
        if (job) {
          const queued = [...jobs.values()]
            .filter((j) => j.queueId === job.queueId && (j.status === "queued" || j.status === "paused"))
            .sort((a, b) => a.order - b.order);
          const idx = queued.findIndex((j) => j.id === id);
          const swapIdx = direction === "up" ? idx - 1 : idx + 1;
          if (idx >= 0 && swapIdx >= 0 && swapIdx < queued.length) {
            const tmp = queued[idx].order;
            queued[idx].order = queued[swapIdx].order;
            queued[swapIdx].order = tmp;
            scheduleSaveJobs();
          }
        }
        return json({ ok: true });
      }
      if (path === "/api/jobs/verify" && req.method === "POST") {
        for (const j of jobs.values()) {
          if (j.status === "done" && j.file) {
            j.fileMissing = !(await exists(j.file));
          }
        }
        scheduleSaveJobs();
        return json([...jobs.values()]);
      }

      // Queues CRUD
      if (path === "/api/queues" && req.method === "GET") return json(queues);
      if (path === "/api/queues" && req.method === "POST") {
        const b = await req.json();
        if (b.action === "create") {
          const q: DownloadQueue = {
            id: crypto.randomUUID(),
            name: String(b.name || "New Queue").trim().slice(0, 40),
            paused: Boolean(b.paused),
            maxParallel: clampInt(b.maxParallel, 1, 6, 3),
            speedLimit: LIMIT_RE.test(String(b.speedLimit || "").trim()) ? String(b.speedLimit).trim() : "",
            createdAt: Date.now(),
          };
          queues.push(q);
        } else if (b.action === "update" && b.id) {
          const q = queues.find((x) => x.id === b.id);
          if (q) {
            if (b.name !== undefined) q.name = String(b.name).trim().slice(0, 40) || q.name;
            if (b.paused !== undefined) q.paused = Boolean(b.paused);
            if (b.maxParallel !== undefined) q.maxParallel = clampInt(b.maxParallel, 1, 6, q.maxParallel);
            if (b.speedLimit !== undefined) {
              const s = String(b.speedLimit).trim();
              if (s && !LIMIT_RE.test(s)) throw new Error("Invalid queue speed limit");
              q.speedLimit = s;
            }
          }
        } else if (b.action === "delete" && b.id && b.id !== "default") {
          queues = queues.filter((x) => x.id !== b.id);
          for (const j of jobs.values()) {
            if (j.queueId === b.id) j.queueId = "default";
          }
          scheduleSaveJobs();
        }
        saveQueues(queues);
        pump();
        return json(queues);
      }

      // Schedules CRUD
      if (path === "/api/schedules" && req.method === "GET") return json(schedules);
      if (path === "/api/schedules" && req.method === "POST") {
        const b = await req.json();
        if (b.action === "create" || b.action === "update") {
          const runAtMs = new Date(b.runAt).getTime();
          if (!Number.isFinite(runAtMs)) throw new Error("Invalid schedule date/time");
          if (b.action === "create") {
            schedules.push({
              id: crypto.randomUUID(),
              name: String(b.name || "Scheduled Download").trim().slice(0, 60),
              targetType: b.targetType === "queue" ? "queue" : "url",
              url: b.url ? String(b.url).trim() : undefined,
              queueId: b.queueId || "default",
              options: b.options || {},
              runAt: new Date(runAtMs).toISOString(),
              recurrence: ["once", "daily", "weekly"].includes(b.recurrence) ? b.recurrence : "once",
              enabled: b.enabled !== false,
              nextRun: runAtMs,
            });
          } else {
            const s = schedules.find((x) => x.id === b.id);
            if (s) {
              if (b.name !== undefined) s.name = String(b.name).trim() || s.name;
              if (b.url !== undefined) s.url = String(b.url).trim();
              if (b.queueId !== undefined) s.queueId = b.queueId;
              if (b.targetType !== undefined) s.targetType = b.targetType;
              if (b.recurrence !== undefined) s.recurrence = b.recurrence;
              if (b.enabled !== undefined) s.enabled = Boolean(b.enabled);
              if (b.runAt !== undefined) {
                s.runAt = new Date(runAtMs).toISOString();
                s.nextRun = runAtMs;
              }
            }
          }
        } else if (b.action === "delete" && b.id) {
          schedules = schedules.filter((x) => x.id !== b.id);
        } else if (b.action === "run-now" && b.id) {
          const s = schedules.find((x) => x.id === b.id);
          if (s) {
            s.enabled = true;
            s.nextRun = Date.now();
            await tickSchedules();
          }
        }
        saveSchedules(schedules);
        return json(schedules);
      }

      // Notifications
      if (path === "/api/notifications" && req.method === "GET") return json(notifications);
      if (path === "/api/notifications" && req.method === "POST") {
        const b = await req.json();
        if (b.action === "mark-read" && b.id) {
          const n = notifications.find((x) => x.id === b.id);
          if (n) n.read = true;
        } else if (b.action === "mark-all-read") {
          for (const n of notifications) n.read = true;
        } else if (b.action === "clear") {
          notifications = [];
        } else if (b.action === "push" && b.title) {
          pushNotification(b.type || "info", b.title, b.message || "");
        }
        saveNotifications(notifications);
        return json(notifications);
      }

      // Media Library & Streaming
      if (path === "/api/library/scan") {
        const dir = url.searchParams.get("dir") || settings.dir || DEFAULT_DIR;
        if (!isPathInsideAllowedRoots(dir)) return json({ error: "Access denied" }, 403);
        return json(await scanMediaFolder(dir));
      }
      if (path === "/api/media" && req.method === "GET") {
        const id = url.searchParams.get("id");
        const fileParam = url.searchParams.get("file");
        const targetFile = id ? jobs.get(id)?.file : fileParam;
        if (!targetFile) return json({ error: "Missing file" }, 400);
        return await serveMediaFile(req, targetFile);
      }

      // Open file / folder
      if (path === "/api/open" && req.method === "POST") {
        const { id, mode, file } = await req.json();
        const job = id ? jobs.get(id) : undefined;
        if (id && !job) return json({ error: "Download not found" }, 404);
        const target = file || job?.file;
        if (target && (!isPathInsideAllowedRoots(String(target)) || EXEC_EXTS.has(extname(String(target)).toLowerCase()))) {
          return json({ error: "That file is outside your download folders or is not a media file." }, 403);
        }
        const dir = job
          ? settings.prefs.subfolders && job.folder
            ? join(job.dir, job.folder)
            : job.dir
          : settings.dir || DEFAULT_DIR;
        if (target && (await exists(target))) openInShell(target, mode !== "file");
        else {
          await Deno.mkdir(dir, { recursive: true });
          openInShell(dir, false);
        }
        return json({ ok: true });
      }

      if (path === "/api/update-ytdlp" && req.method === "POST") {
        if ([...jobs.values()].some((j) => j.status === "downloading")) {
          return json({ error: "Wait until active downloads finish, then update." }, 400);
        }
        return json({ message: await updateYtdlp() });
      }

      if (path === "/api/logs" && req.method === "GET") {
        try {
          const txt = await Deno.readTextFile(LOG_FILE);
          const lines = txt.split(/\r?\n/).slice(-120).join("\n");
          return json({ logFile: LOG_FILE, lines });
        } catch {
          return json({ logFile: LOG_FILE, lines: "" });
        }
      }
    } catch (e) {
      return json({ error: e instanceof Error ? e.message : String(e) }, 400);
    }

    return json({ error: "Not found" }, 404);
  });

  setInterval(pollChannels, 60000);
  setInterval(tickSchedules, 15000);
  if (settings.prefs.tray) startTray();

  try {
    const k32 = IS_WIN
      ? Deno.dlopen("kernel32.dll", { SetThreadExecutionState: { parameters: ["u32"], result: "u32" } })
      : null;
    if (k32) {
      setInterval(
        () =>
          k32.symbols.SetThreadExecutionState(
            settings.prefs.sleep && [...jobs.values()].some((j) => j.status === "downloading") ? 0x80000001 : 0x80000000,
          ),
        15000,
      );
    }
  } catch (e) {
    log(`sleep guard failed: ${e}`);
  }

  // macOS: keep the Mac awake while downloads run (equivalent of Windows SetThreadExecutionState)
  if (IS_MAC) {
    const awake: { p: Deno.ChildProcess | null } = { p: null };
    setInterval(() => {
      const need = Boolean(settings.prefs.sleep) && [...jobs.values()].some((j) => j.status === "downloading");
      if (need && !awake.p) {
        try {
          const p = new Deno.Command("caffeinate", {
            args: ["-i", "-w", String(Deno.pid)],
            stdin: "null",
            stdout: "null",
            stderr: "null",
          }).spawn();
          awake.p = p;
          p.status.then(() => {
            if (awake.p === p) awake.p = null;
          }).catch(() => {
            if (awake.p === p) awake.p = null;
          });
        } catch (e) {
          log(`caffeinate failed: ${e}`);
        }
      } else if (!need && awake.p) {
        try {
          awake.p.kill("SIGTERM");
        } catch { /* already gone */ }
        awake.p = null;
      }
    }, 5000);
  }

  try {
    setStatus("Checking tools…", 0);
    await ensureTools();
    setup.state = "ready";
    setStatus("Ready", 100);
    log("Tools ready");
    pollChannels();
    tickSchedules();
    pump();
    if (settings.prefs.autoUpdate) updateYtdlp().then((m) => log(`yt-dlp update: ${m}`)).catch(() => {});
  } catch (e) {
    setup.state = "error";
    const msg = e instanceof Error ? e.message : String(e);
    setStatus(`Setup failed: ${msg}. Check your internet connection and relaunch.`, 0);
    log(`Setup failed: ${msg}`);
  }
}

// ===============================================================
// WINDOW MODE
// ===============================================================
async function serverUp(timeoutMs: number): Promise<boolean> {
  const deadline = Date.now() + timeoutMs;
  do {
    try {
      const res = await fetch(`http://127.0.0.1:${PORT}/api/setup-status`);
      await res.body?.cancel();
      if (res.ok) return true;
    } catch { /* not listening yet */ }
    await new Promise((r) => setTimeout(r, 250));
  } while (Date.now() < deadline);
  return false;
}

function minimizeWindow(webview: Webview) {
  try {
    const hwnd = (webview as any).unsafeWindowHandle;
    if (IS_WIN && hwnd) {
      Deno.dlopen("user32.dll", { ShowWindow: { parameters: ["pointer", "i32"], result: "i32" } }).symbols.ShowWindow(hwnd, 6);
    }
  } catch (e) {
    log(`minimize failed: ${e}`);
  }
}

function setWindowIcon(webview: Webview) {
  if (!IS_WIN) return;
  try {
    const hwnd = (webview as any).unsafeWindowHandle;
    if (!hwnd) return;
    const shell32 = Deno.dlopen("shell32.dll", {
      ExtractIconExW: { parameters: ["buffer", "i32", "buffer", "buffer", "u32"], result: "u32" },
    });
    const user32 = Deno.dlopen("user32.dll", {
      SendMessageW: { parameters: ["pointer", "u32", "pointer", "pointer"], result: "pointer" },
    });
    const wide = new Uint16Array([...(Deno.execPath() + "\0")].map((c) => c.charCodeAt(0)));
    const big = new BigUint64Array(1);
    const small = new BigUint64Array(1);
    if (shell32.symbols.ExtractIconExW(wide, 0, big, small, 1) === 0) return;
    const WM_SETICON = 0x0080;
    user32.symbols.SendMessageW(hwnd, WM_SETICON, Deno.UnsafePointer.create(1n), Deno.UnsafePointer.create(big[0]));
    user32.symbols.SendMessageW(hwnd, WM_SETICON, Deno.UnsafePointer.create(0n), Deno.UnsafePointer.create(small[0]));
  } catch (e) {
    log(`window icon failed: ${e}`);
  }
}

function centerWindow(webview: Webview) {
  try {
    const hwnd = (webview as any).unsafeWindowHandle;
    if (!hwnd) return;

    if (IS_WIN) {
      const user32 = Deno.dlopen("user32.dll", {
        SystemParametersInfoW: { parameters: ["u32", "u32", "buffer", "u32"], result: "i32" },
        GetWindowRect: { parameters: ["pointer", "buffer"], result: "i32" },
        SetWindowPos: { parameters: ["pointer", "pointer", "i32", "i32", "i32", "i32", "u32"], result: "i32" },
      });
      const work = new Int32Array(4);
      const win = new Int32Array(4);
      user32.symbols.SystemParametersInfoW(0x0030, 0, work, 0);
      user32.symbols.GetWindowRect(hwnd, win);
      const workW = work[2] - work[0];
      const workH = work[3] - work[1];
      const w = Math.min(win[2] - win[0], workW);
      const h = Math.min(win[3] - win[1], workH);
      const x = work[0] + Math.round((workW - w) / 2);
      const y = work[1] + Math.round((workH - h) / 2);
      user32.symbols.SetWindowPos(hwnd, null, x, y, w, h, 0x0004);
    } else if (IS_MAC) {
      const objc = Deno.dlopen("/usr/lib/libobjc.A.dylib", {
        sel_registerName: { parameters: ["buffer"], result: "pointer" },
        objc_msgSend: { parameters: ["pointer", "pointer"], result: "pointer" },
      });
      objc.symbols.objc_msgSend(hwnd, objc.symbols.sel_registerName(new TextEncoder().encode("center\0")));
    }
  } catch (e) {
    log(`center failed: ${e}`);
  }
}

async function runWindow(forceMinimized = false) {
  hideConsoleOnWindows();

  // Reuse already-running background server if present, avoiding duplicate server spawns
  let alreadyRunning = await serverUp(350);
  let server: Deno.ChildProcess | null = null;

  if (!alreadyRunning) {
    const isDev = /^deno(\.exe)?$/i.test(basename(Deno.execPath()));
    const tail = ["--server", "--parent", String(Deno.pid)];
    const args = isDev ? ["run", "-A", fromFileUrl(import.meta.url), ...tail] : tail;
    server = new Deno.Command(Deno.execPath(), { args, stdin: "null", stdout: "null", stderr: "null" }).spawn();
    alreadyRunning = await serverUp(15000);
  }

  const webview = new Webview();
  webview.title = `${APP_NAME}`;
  webview.size = { width: 1180, height: 800, hint: 0 };
  setWindowIcon(webview);
  centerWindow(webview);

  let wantMin = forceMinimized;
  try {
    wantMin ||= !!JSON.parse(Deno.readTextFileSync(SETTINGS_FILE)).prefs?.minimized;
  } catch { /* first run */ }
  if (wantMin) minimizeWindow(webview);

  if (alreadyRunning) webview.navigate(`http://localhost:${PORT}/`);
  else {
    webview.navigate(
      `data:text/html,${encodeURIComponent(`<body style="background:#09090b;color:#e4e4e7;font-family:system-ui;padding:40px"><h2>${APP_NAME} could not start its engine</h2><p>Port ${PORT} may be in use. Details: ${LOG_FILE}</p></body>`)}`,
    );
  }
  webview.run();

  let keepRunning = false;
  try {
    // The tray exists only on Windows; on macOS/Linux closing the window must always quit the app.
    keepRunning = IS_WIN && !!(await (await fetch(`http://127.0.0.1:${PORT}/api/settings`)).json()).prefs?.tray;
    if (keepRunning) await fetch(`http://127.0.0.1:${PORT}/api/window-closed`, { method: "POST" });
  } catch { /* server not ready */ }

  if (!keepRunning) {
    if (server) await killTree(server);
    Deno.exit(0);
  }

  try {
    (webview as any).destroy?.();
  } catch { /* already closed */ }

  if (!server) Deno.exit(0);
  const ended = await Promise.race([
    server.status.then(() => true),
    new Promise<boolean>((r) => setTimeout(() => r(false), 1500)),
  ]);
  if (ended) Deno.exit(0);
  log("window closed: running in the background");
  await new Promise(() => {});
}

// ===============================================================
// ENTRY POINT
// ===============================================================
const pi = Deno.args.indexOf("--parent");
if (pi >= 0) parentPid = Number(Deno.args[pi + 1]) || 0;

function prefsOnDisk(): Record<string, any> {
  try {
    return JSON.parse(Deno.readTextFileSync(SETTINGS_FILE)).prefs ?? {};
  } catch {
    return {};
  }
}

const startupLaunch = Deno.args.includes("--startup");
if (Deno.args.includes("--server") || (startupLaunch && prefsOnDisk().tray)) {
  try {
    await runServer();
  } catch (e) {
    log(`SERVER CRASHED: ${e instanceof Error ? e.stack ?? e.message : e}`);
    Deno.exit(1);
  }
} else {
  await runWindow(startupLaunch);
}
