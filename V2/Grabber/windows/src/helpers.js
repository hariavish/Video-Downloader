export const api = async (path, body) => {
  const res = await fetch(
    path,
    body === undefined
      ? undefined
      : { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) },
  );
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || "Request failed");
  return data;
};

export const LS = {
  get: (k, d) => {
    try {
      return { ...d, ...JSON.parse(localStorage.getItem(k)) };
    } catch {
      return d;
    }
  },
  set: (k, v) => {
    try {
      localStorage.setItem(k, JSON.stringify(v));
    } catch {}
  },
};

export const VIDEO_FORMATS = ["mp4", "mkv", "webm"];
export const AUDIO_FORMATS = ["mp3", "aac", "opus"];
export const FORMAT_LABEL = { none: "None", mp4: "MP4", mkv: "MKV", webm: "WebM", mp3: "MP3", aac: "AAC", opus: "Opus" };
export const BITRATES = [
  ["high", "High (320k)"],
  ["medium", "Medium (192k)"],
  ["low", "Low (128k)"],
];
export const QUALITIES = ["Best", "8K", "4K", "1440p", "1080p", "720p", "480p", "360p", "240p", "144p"];
export const TOOLBAR_QUALITIES = [
  ["Best", "Best Quality"],
  ["8K", "8K (4320p)"],
  ["4K", "4K (2160p)"],
  ["1440p", "2K (1440p)"],
  ["1080p", "1080p HD"],
  ["720p", "720p HD"],
  ["480p", "480p"],
  ["360p", "360p"],
  ["240p", "240p"],
  ["144p", "144p"],
  ["audio", "Audio Only"],
];

export const fmtSize = (b) => {
  if (!b || b <= 0) return "0 B";
  if (b >= 1e9) return `${(b / 1e9).toFixed(2)} GB`;
  if (b >= 1e6) return `${(b / 1e6).toFixed(b >= 100e6 ? 0 : 1)} MB`;
  return `${Math.max(1, Math.round(b / 1e3))} KB`;
};

export const fmtSpeed = (bps) => {
  if (!bps || bps <= 0) return "0 KB/s";
  if (bps >= 1048576) return `${(bps / 1048576).toFixed(2)} MB/s`;
  return `${Math.round(bps / 1024)} KB/s`;
};

export const fmtEstimate = (est) => {
  if (!est || !est.bytes) return "Size unavailable";
  if (est.precision === "exact") return `${fmtSize(est.bytes)} (exact stream)`;
  if (est.precision === "approx") return `~${fmtSize(est.bytes)} (approx.)`;
  if (est.precision === "bitrate" && est.minBytes && est.maxBytes) {
    return `${fmtSize(est.minBytes)} – ${fmtSize(est.maxBytes)} (est.)`;
  }
  return `~${fmtSize(est.bytes)} (est.)`;
};

export const ENGINE_LABEL = { hls: "HLS stream", direct: "Direct file" };
export const describe = (j) =>
  j.engine === "hls" ? `HLS stream copy · ${j.quality}${j.container && j.container !== "auto" ? ` · ${j.container.toUpperCase()}` : ""}` :
  j.engine === "direct" ? "Direct file · no conversion" :
  [j.vformat === "none" ? null : `${FORMAT_LABEL[j.vformat] || j.vformat} ${j.quality}`, j.aformat === "none" ? null : FORMAT_LABEL[j.aformat] || j.aformat]
    .filter(Boolean)
    .join(" + ");

export const normalize = (x) => {
  const n = { ...x };
  if (n.source === "spotify") n.vformat = "none";
  if (n.vformat === "none" && n.aformat === "none") n.aformat = "mp3";
  if (n.vformat !== "none" && n.aformat === "mp3") n.aformat = "aac";
  if (n.vformat === "webm" && n.aformat === "aac") n.aformat = "opus";
  return n;
};

export const FALLBACK_Q = ["1080p", "720p", "480p", "360p"];
export const heightOf = (q) => {
  const s = String(q || "").trim().toLowerCase();
  if (s === "best") return 99999;
  if (s === "8k" || s === "4320p") return 4320;
  if (s === "4k" || s === "2160p") return 2160;
  if (s === "2k" || s === "1440p") return 1440;
  return parseInt(s, 10) || 1080;
};

export const labelOf = (h) => (h >= 4320 ? "8K" : h >= 2160 ? "4K" : h >= 1440 ? "1440p" : `${h}p`);

export const buildQualities = (hs) => {
  const l = [...new Set((hs || []).filter((h) => h >= 144).map(labelOf))];
  if (!l.length) return ["Best", ...QUALITIES.slice(1)];
  return ["Best", ...l];
};

export const pickQuality = (qs, t) => {
  if (String(t).toLowerCase() === "best" && qs.includes("Best")) return "Best";
  const th = heightOf(t);
  return qs.filter((q) => q !== "Best").find((q) => heightOf(q) <= th) ?? qs[qs.length - 1];
};

export const fmtDur = (s) => {
  if (!s) return "--:--";
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const x = Math.floor(s % 60);
  const p = (n) => String(n).padStart(2, "0");
  return h ? `${h}:${p(m)}:${p(x)}` : `${m}:${p(x)}`;
};

export const fmtRelTime = (ts) => {
  if (!ts) return "Never";
  const sec = Math.max(0, Math.round((Date.now() - ts) / 1000));
  if (sec < 60) return "Just now";
  if (sec < 3600) return `${Math.floor(sec / 60)}m ago`;
  if (sec < 86400) return `${Math.floor(sec / 3600)}h ago`;
  return new Date(ts).toLocaleDateString();
};

export const CHANNEL_RE = /youtube\.com\/(@[^/?#]+|channel\/[^/?#]+|c\/[^/?#]+|user\/[^/?#]+)(\/(videos|shorts|streams|featured))?\/?$/;
export const SPOTIFY_RE = /open\.spotify\.com\/(track|playlist|album)\/|^spotify:(track|playlist|album):/;

export const isCombinedVideoPlaylistUrl = (raw) => {
  try {
    const u = new URL(raw.trim());
    const host = u.hostname.replace(/^www\./, "").toLowerCase();
    if (!host.endsWith("youtube.com")) return false;
    const v = u.searchParams.get("v");
    const list = u.searchParams.get("list");
    return Boolean(v && list && !list.startsWith("RD"));
  } catch {
    return false;
  }
};

export const isPurePlaylistUrl = (raw) => {
  try {
    const u = new URL(raw.trim());
    const host = u.hostname.replace(/^www\./, "").toLowerCase();
    if (host.endsWith("youtube.com") && u.searchParams.get("list") && !u.searchParams.get("v")) return true;
    if (u.pathname.includes("/playlist")) return true;
    return false;
  } catch {
    return false;
  }
};

export const extractUrls = (text) => {
  if (!text) return [];
  const matches = String(text).match(/https?:\/\/[^\s"'<>]+|spotify:(?:track|playlist|album):[A-Za-z0-9]+/gi);
  return matches ? [...new Set(matches.map((u) => u.trim()))] : [];
};

export const domain = (u) => {
  try {
    return new URL(u).hostname.replace(/^www\./, "");
  } catch {
    return u || "";
  }
};

export const DEVICES = {
  default: ["Default (my settings)"],
  iphone: ["iPhone / iPad", { vformat: "mp4", aformat: "aac", quality: "1080p" }],
  android: ["Android", { vformat: "mp4", aformat: "aac", quality: "720p" }],
  tv: ["Smart TV 4K", { vformat: "mkv", aformat: "aac", quality: "4K" }],
  uhd: ["Archival 8K / Best", { vformat: "mkv", aformat: "opus", quality: "8K" }],
  web: ["Web / WebM", { vformat: "webm", aformat: "opus", quality: "1080p" }],
  music: ["Music player (MP3)", { vformat: "none", aformat: "mp3", abitrate: "high" }],
};

export const STATUS = {
  queued: ["Waiting", "clock", "var(--text-secondary)"],
  downloading: ["Downloading", "download", "var(--accent)"],
  paused: ["Paused", "pause", "var(--warning)"],
  done: ["Completed", "check", "var(--success)"],
  error: ["Failed", "alert", "var(--danger)"],
};

export const PRIORITY_META = {
  high: { label: "High", color: "var(--danger)" },
  normal: { label: "Normal", color: "var(--text-secondary)" },
  low: { label: "Low", color: "var(--accent)" },
};
