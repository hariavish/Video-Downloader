import { join } from "jsr:@std/path@1.1.6";

export const VERSION = "2.0";
export const APP_NAME = "Grabber";
export const PORT = 8000;
export const IS_WIN = Deno.build.os === "windows";
export const IS_MAC = Deno.build.os === "darwin";
export const IS_LINUX = Deno.build.os === "linux";
export const IS_ARM = Deno.build.arch === "aarch64";

export const HOME = Deno.env.get(IS_WIN ? "USERPROFILE" : "HOME") ?? ".";
export const MAX_PARALLEL = 3;

export const APP_DIR = IS_WIN
  ? join(Deno.env.get("APPDATA") ?? join(HOME, "AppData", "Roaming"), "GrabberDownloader")
  : IS_MAC
  ? join(HOME, "Library", "Application Support", "GrabberDownloader")
  : join(Deno.env.get("XDG_DATA_HOME") ?? join(HOME, ".local", "share"), "GrabberDownloader");

export const YTDLP = join(APP_DIR, IS_WIN ? "yt-dlp.exe" : "yt-dlp");
export const FFMPEG = join(APP_DIR, IS_WIN ? "ffmpeg.exe" : "ffmpeg");
export const FFPROBE = join(APP_DIR, IS_WIN ? "ffprobe.exe" : "ffprobe");
export const SPOTDL = join(APP_DIR, IS_WIN ? "spotdl.exe" : "spotdl");
export const COOKIES_TXT_FILE = join(APP_DIR, "cookies.txt");

export const LOG_FILE = join(APP_DIR, "grabber.log");
export const SETTINGS_FILE = join(APP_DIR, "settings.json");
export const HISTORY_FILE = join(APP_DIR, "history.json");
export const JOBS_FILE = join(APP_DIR, "jobs.json");
export const QUEUES_FILE = join(APP_DIR, "queues.json");
export const SCHEDULES_FILE = join(APP_DIR, "schedules.json");
export const NOTIFICATIONS_FILE = join(APP_DIR, "notifications.json");

export const DEFAULT_DIR = join(
  HOME,
  IS_WIN ? "Videos" : IS_MAC ? "Movies" : "Videos",
  "Grabber",
);

export const YTDLP_URL = IS_WIN
  ? "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
  : IS_MAC
  ? "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos"
  : "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";

// Windows: pinned FFmpeg 9.1 "essentials" build (the same file and SHA-256 as the verified PowerShell script).
// macOS / Linux still use the publisher's "latest" channel: no verified fixed URL + checksum is available for them yet.
export const FFMPEG_PIN_ID = IS_WIN ? "gyan-essentials-9.1" : "";
export const FFMPEG_SHA256 = IS_WIN ? "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd" : "";
export const FFMPEG_ZIP_URL = IS_WIN
  ? "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip"
  : IS_MAC
  ? `https://ffmpeg.martin-riedl.de/redirect/latest/macos/${IS_ARM ? "arm64" : "amd64"}/release/ffmpeg.zip`
  : "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz";

export const FFPROBE_MAC_URL = `https://ffmpeg.martin-riedl.de/redirect/latest/macos/${IS_ARM ? "arm64" : "amd64"}/release/ffprobe.zip`;

export const SPOTDL_RELEASE_API = "https://api.github.com/repos/spotDL/spotify-downloader/releases/latest";
export const SPOTDL_ASSET = IS_WIN ? /win32\.exe$/ : IS_MAC ? /-darwin$/ : /-linux$/;

export const AUDIO_EXT: Record<string, string> = { mp3: "mp3", aac: "m4a", opus: "opus" };
export const BITRATE: Record<string, string> = { high: "320K", medium: "192K", low: "128K" };
export const LIMIT_RE = /^\d+(\.\d+)?[KkMmGg]?$/;
export const BROWSERS = ["chrome", "edge", "firefox", "brave", "opera", "vivaldi"];

export const DEFAULT_PREFS = { vformat: "mp4", aformat: "aac", quality: "1080p", abitrate: "high" };

export const APP_PREFS = {
  parallel: 3,
  subfolders: true,
  channelFolders: false,
  dupes: "skip", // "skip" | "overwrite" | "rename"
  dupeCheck: "ask", // "ask" | "skip" | "allow"
  subs: false,
  embedSubs: false,
  thumbs: true,
  meta: true,
  history: true,
  tmpl: "%(title)s.%(ext)s",
  temp: "",
  vcodecPref: "auto", // "auto" | "h264" | "h265" | "vp9" | "av1"
  sleep: true,
  proxy: false,
  ptype: "http",
  phost: "",
  pport: "",
  puser: "",
  ppass: "",
  timeout: 30,
  retries: 3,
  retryDelay: 3,
  cookiesMode: "none", // "none" | "browser" | "file"
  cookies: "none", // browser name for backwards compatibility
  cookiesProfile: "",
  spotifyClientId: "",
  spotifyClientSecret: "",
  autoUpdate: true,
  startup: false,
  minimized: false,
  tray: false,
  nDone: true,
  nFail: true,
  nSub: true,
  nSchedule: true,
  nDupe: true,
  nSound: false,
  autoDownload: false,
  clipboardMonitor: false,
  confirmDel: true,
  onboarded: false,
  showMenuBar: false,
  interfaceStyle: "compact", // "simple" | "premium" | "compact"
  lang: "en",
};

export const DEFAULT_APPEARANCE = {
  mode: "system",
  darkId: "midnight-black",
  lightId: "pure-white",
  density: "comfortable",
  animationLevel: "balanced", // "off" | "minimal" | "balanced" | "enhanced"
  effects: {
    rounded: true,
    shadows: true,
    gradients: true,
    glass: true,
    hover: true,
    progressAnim: true,
    sidebarAnim: true,
    buttonAnim: true,
    toastAnim: true,
    modalAnim: true,
  },
  accessibility: {
    reduceMotion: false,
    disableTransparency: false,
    respectOsMotion: true,
    lightweightMode: false,
  },
  custom: [],
  profiles: [],
};

export const SPOTIFY_RE = /open\.spotify\.com\/(track|playlist|album)\/([A-Za-z0-9]+)|^spotify:(track|playlist|album):([A-Za-z0-9]+)/;
export const CHANNEL_RE = /youtube\.com\/(@[^/?#]+|channel\/[^/?#]+|c\/[^/?#]+|user\/[^/?#]+)(\/(videos|shorts|streams|featured))?\/?$/;
export const channelBase = (u: string) => u.replace(/[?#].*$/, "").replace(/\/(videos|shorts|streams|featured)\/?$/, "").replace(/\/$/, "");
