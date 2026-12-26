// Direct HLS engine: inspects .m3u8 playlists and builds SAFE FFmpeg arguments (no shell, no scripts).
// Everything here is pure or network-only, so it can be unit-tested without the rest of the app.

export type HlsErrorKind = "invalid" | "notHls" | "expired" | "unreachable" | "timeout" | "drm" | "live" | "tooLarge" | "blocked";

export class HlsError extends Error {
  kind: HlsErrorKind;
  constructor(kind: HlsErrorKind, message: string) {
    super(message);
    this.kind = kind;
  }
}

export type HlsVariant = {
  index: number;
  url: string;
  bandwidth: number; // bits/s (peak)
  avgBandwidth: number; // bits/s (average) or 0
  width: number;
  height: number;
  fps: number | null;
  codecs: string;
  videoCodec: string; // "" when audio only
  audioCodec: string; // "" when unknown / muxed unknown
  audioGroup: string;
  audioOnly: boolean;
  label: string; // what the UI shows, taken from the playlist (never invented)
};

export type HlsAudioTrack = { groupId: string; name: string; language: string; uri: string | null; isDefault: boolean };

export type HlsEncryption = { method: string; drm: boolean; reason?: string };

export type HlsInfo = {
  url: string;
  kind: "master" | "media";
  variants: HlsVariant[];
  audioTracks: HlsAudioTrack[];
  durationSec: number | null;
  live: boolean;
  segmentCount: number;
  encryption: HlsEncryption | null;
  hasSeparateAudio: boolean;
};

export type StreamHeaders = { referer?: string; userAgent?: string };

// ------------------------------------------------------------------ detection
export function isHlsUrl(u: string): boolean {
  try {
    const p = new URL(u);
    return /^https?:$/.test(p.protocol) && /\.m3u8($|[/;])/i.test(p.pathname);
  } catch {
    return false;
  }
}

// ------------------------------------------------------------------ header safety
export function cleanHeaderValue(v: unknown, max: number): string {
  if (typeof v !== "string") return "";
  const t = v.trim();
  if (!t || t.length > max || /[\r\n\0]/.test(t)) return "";
  return t;
}
export function sanitizeHeaders(h: unknown): StreamHeaders {
  const o = (h && typeof h === "object" ? h : {}) as Record<string, unknown>;
  let referer = cleanHeaderValue(o.referer, 2000);
  if (referer && !/^https?:\/\//i.test(referer)) referer = "";
  const userAgent = cleanHeaderValue(o.userAgent, 300);
  return { ...(referer ? { referer } : {}), ...(userAgent ? { userAgent } : {}) };
}

// ------------------------------------------------------------------ parsing
export function parseAttrList(s: string): Record<string, string> {
  const out: Record<string, string> = {};
  const re = /([A-Z0-9-]+)=("([^"]*)"|[^,]*)/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(s))) out[m[1]] = m[3] !== undefined ? m[3] : m[2];
  return out;
}

const VIDEO_CODEC_RE = /^(avc1|avc3|hvc1|hev1|dvh1|dvhe|av01|vp09|vp9|vp08)/i;
const AUDIO_CODEC_RE = /^(mp4a|ac-3|ec-3|opus|flac|mp3|alac)/i;

function splitCodecs(codecs: string) {
  const parts = codecs.split(",").map((x) => x.trim()).filter(Boolean);
  return { video: parts.find((p) => VIDEO_CODEC_RE.test(p)) ?? "", audio: parts.find((p) => AUDIO_CODEC_RE.test(p)) ?? "" };
}

export function heightLabel(h: number): string {
  if (h >= 4320) return "8K";
  if (h >= 2160) return "4K";
  return `${h}p`;
}

function isDrmKey(attrs: Record<string, string>): { drm: boolean; reason?: string } {
  const method = (attrs.METHOD || "").toUpperCase();
  const fmt = (attrs.KEYFORMAT || "identity").toLowerCase();
  if (method === "NONE") return { drm: false };
  if (method.startsWith("SAMPLE-AES")) return { drm: true, reason: `${method} (DRM) encryption` };
  if (fmt !== "identity") return { drm: true, reason: `a DRM key system (${fmt})` };
  return { drm: false };
}

export function parsePlaylist(text: string, baseUrl: string): Omit<HlsInfo, "url" | "hasSeparateAudio"> & { rawKeys: Record<string, string>[] } {
  const clean = text.replace(/^\uFEFF/, "").trim();
  if (!clean.startsWith("#EXTM3U")) throw new HlsError("notHls", "This link is not an HLS playlist (it does not start with #EXTM3U).");
  const lines = clean.split(/\r?\n/).map((l) => l.trim());
  const resolve = (u: string) => new URL(u, baseUrl).toString();
  const isMaster = lines.some((l) => l.startsWith("#EXT-X-STREAM-INF"));
  const rawKeys: Record<string, string>[] = [];
  let encryption: HlsEncryption | null = null;
  const noteKey = (attrs: Record<string, string>) => {
    rawKeys.push(attrs);
    const d = isDrmKey(attrs);
    const method = (attrs.METHOD || "NONE").toUpperCase();
    if (method === "NONE") return;
    if (!encryption || d.drm) encryption = { method, drm: d.drm, reason: d.reason };
  };

  if (isMaster) {
    const variants: HlsVariant[] = [];
    const audioTracks: HlsAudioTrack[] = [];
    for (let i = 0; i < lines.length; i++) {
      const l = lines[i];
      if (l.startsWith("#EXT-X-MEDIA:")) {
        const a = parseAttrList(l.slice(13));
        if ((a.TYPE || "").toUpperCase() === "AUDIO") {
          audioTracks.push({ groupId: a["GROUP-ID"] || "", name: a.NAME || a.LANGUAGE || "audio", language: a.LANGUAGE || "", uri: a.URI ? resolve(a.URI) : null, isDefault: (a.DEFAULT || "").toUpperCase() === "YES" });
        }
      } else if (l.startsWith("#EXT-X-SESSION-KEY:")) {
        noteKey(parseAttrList(l.slice(19)));
      } else if (l.startsWith("#EXT-X-STREAM-INF:")) {
        const a = parseAttrList(l.slice(18));
        let j = i + 1;
        while (j < lines.length && (lines[j] === "" || lines[j].startsWith("#"))) j++;
        if (j >= lines.length) break;
        const uri = lines[j];
        const res = /^(\d+)x(\d+)$/i.exec(a.RESOLUTION || "");
        const width = res ? Number(res[1]) : 0, height = res ? Number(res[2]) : 0;
        const { video, audio } = splitCodecs(a.CODECS || "");
        const bandwidth = Number(a.BANDWIDTH) || 0;
        const audioOnly = !height && !!audio && !video;
        const fps = a["FRAME-RATE"] ? Math.round(Number(a["FRAME-RATE"])) || null : null;
        let label: string;
        if (height) label = heightLabel(height);
        else if (audioOnly) label = bandwidth ? `Audio only (${Math.round(bandwidth / 1000)} kbps)` : "Audio only";
        else label = bandwidth ? `${Math.round(bandwidth / 1000)} kbps` : "Stream";
        variants.push({
          index: variants.length, url: resolve(uri), bandwidth, avgBandwidth: Number(a["AVERAGE-BANDWIDTH"]) || 0,
          width, height, fps, codecs: a.CODECS || "", videoCodec: video, audioCodec: audio, audioGroup: a.AUDIO || "", audioOnly, label,
        });
        i = j;
      }
    }
    if (variants.length === 0) throw new HlsError("invalid", "The playlist lists no playable streams.");
    return { kind: "master", variants, audioTracks, durationSec: null, live: false, segmentCount: 0, encryption, rawKeys };
  }

  // media playlist
  let dur = 0, segs = 0, ended = false;
  for (const l of lines) {
    if (l.startsWith("#EXTINF:")) { dur += parseFloat(l.slice(8)) || 0; segs++; }
    else if (l.startsWith("#EXT-X-ENDLIST")) ended = true;
    else if (l.startsWith("#EXT-X-KEY:")) noteKey(parseAttrList(l.slice(11)));
  }
  if (segs === 0) throw new HlsError("invalid", "The playlist contains no media segments.");
  return { kind: "media", variants: [], audioTracks: [], durationSec: dur, live: !ended, segmentCount: segs, encryption, rawKeys };
}

// ------------------------------------------------------------------ network
const MAX_PLAYLIST_BYTES = 2 * 1024 * 1024;

export async function fetchPlaylistText(url: string, headers: StreamHeaders = {}, timeoutMs = 15000): Promise<{ text: string; finalUrl: string }> {
  if (!/^https?:\/\//i.test(url)) throw new HlsError("blocked", "Only http(s) playlist links are supported.");
  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), timeoutMs);
  try {
    const res = await fetch(url, {
      redirect: "follow",
      signal: ac.signal,
      headers: { Accept: "application/vnd.apple.mpegurl, application/x-mpegURL, */*", ...(headers.referer ? { Referer: headers.referer } : {}), ...(headers.userAgent ? { "User-Agent": headers.userAgent } : {}) },
    });
    if (res.status === 401 || res.status === 403) throw new HlsError("expired", `Access denied (HTTP ${res.status}). The link may have expired, or the stream needs a Referer.`);
    if (res.status === 404 || res.status === 410) throw new HlsError("expired", `Playlist not found (HTTP ${res.status}). The link may have expired.`);
    if (!res.ok) throw new HlsError("unreachable", `The server answered HTTP ${res.status}.`);
    const reader = res.body?.getReader();
    if (!reader) throw new HlsError("invalid", "The server sent an empty response.");
    const chunks: Uint8Array[] = [];
    let total = 0;
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      total += value.length;
      if (total > MAX_PLAYLIST_BYTES) { ac.abort(); throw new HlsError("tooLarge", "The playlist is unexpectedly large, so it was not read."); }
      chunks.push(value);
    }
    const buf = new Uint8Array(total);
    let o = 0;
    for (const c of chunks) { buf.set(c, o); o += c.length; }
    return { text: new TextDecoder().decode(buf), finalUrl: res.url || url };
  } catch (e) {
    if (e instanceof HlsError) throw e;
    if ((e as Error)?.name === "AbortError") throw new HlsError("timeout", "The server took too long to answer.");
    throw new HlsError("unreachable", `Could not reach the server: ${(e as Error)?.message ?? e}`);
  } finally {
    clearTimeout(timer);
  }
}

/** Reads the playlist (and, for a master playlist, the best stream's playlist for duration / live / encryption). */
export async function inspectHls(url: string, headers: StreamHeaders = {}): Promise<HlsInfo> {
  const first = await fetchPlaylistText(url, headers);
  const top = parsePlaylist(first.text, first.finalUrl);
  let durationSec = top.durationSec, live = top.live, segmentCount = top.segmentCount, encryption = top.encryption;

  if (top.kind === "master") {
    // sort best first: height, then bandwidth
    top.variants.sort((a, b) => (b.height - a.height) || (b.bandwidth - a.bandwidth));
    top.variants.forEach((v, i) => (v.index = i));
    const probe = top.variants[0];
    const sub = await fetchPlaylistText(probe.url, headers);
    const media = parsePlaylist(sub.text, sub.finalUrl);
    if (media.kind !== "media") throw new HlsError("invalid", "A stream entry points to another master playlist, which is not supported.");
    durationSec = media.durationSec; live = media.live; segmentCount = media.segmentCount;
    if (media.encryption && (!encryption || media.encryption.drm)) encryption = media.encryption;
  }
  if (encryption?.drm) throw new HlsError("drm", `This stream uses ${encryption.reason || "DRM protection"}. Grabber does not download DRM-protected streams.`);
  if (live) throw new HlsError("live", "This is a live (or still-growing) stream. Grabber only downloads finished streams.");
  const hasSeparateAudio = top.variants.some((v) => v.audioGroup && top.audioTracks.some((t) => t.groupId === v.audioGroup && t.uri));
  return { url: first.finalUrl, kind: top.kind, variants: top.variants, audioTracks: top.audioTracks, durationSec, live, segmentCount, encryption, hasSeparateAudio };
}

// ------------------------------------------------------------------ choosing
export function qualityLabels(info: HlsInfo): string[] {
  if (info.kind === "media") return ["Best available"];
  const seen: string[] = [];
  for (const v of info.variants) if (!seen.includes(v.label)) seen.push(v.label);
  return seen;
}

export function selectVariant(info: HlsInfo, quality: string): HlsVariant | null {
  if (info.kind === "media") return null;
  const q = (quality || "").trim();
  if (!q || /^(best|best available|best quality)$/i.test(q)) return info.variants[0];
  const matches = info.variants.filter((v) => v.label === q);
  if (matches.length) return matches.sort((a, b) => b.bandwidth - a.bandwidth)[0];
  return null; // never silently pick a different resolution
}

export function pickAudioTrack(info: HlsInfo, v: HlsVariant): HlsAudioTrack | null {
  if (!v.audioGroup) return null;
  const tracks = info.audioTracks.filter((t) => t.groupId === v.audioGroup && t.uri);
  return tracks.find((t) => t.isDefault) ?? tracks[0] ?? null;
}

export function estimateHlsBytes(info: HlsInfo, v: HlsVariant | null): number | null {
  if (!info.durationSec) return null;
  const bw = v ? (v.avgBandwidth || v.bandwidth) : 0;
  return bw ? Math.round((bw * info.durationSec) / 8) : null;
}

// ------------------------------------------------------------------ container
export type Container = "mp4" | "mkv" | "m4a" | "mka";
const MP4_VIDEO = /^(avc1|avc3|hvc1|hev1|av01|vp09|vp9)/i;
const MP4_AUDIO = /^(mp4a|ac-3|ec-3|opus|flac|mp3)/i;

export function pickContainer(v: HlsVariant | null, preference: string): Container {
  const audioOnly = !!v?.audioOnly;
  if (audioOnly) return !v!.audioCodec || /^mp4a/i.test(v!.audioCodec) ? "m4a" : "mka";
  if (preference === "mkv") return "mkv";
  const vOk = !v?.videoCodec || MP4_VIDEO.test(v.videoCodec);
  const aOk = !v?.audioCodec || MP4_AUDIO.test(v.audioCodec);
  return vOk && aOk ? "mp4" : "mkv";
}
export const muxerFor = (c: Container) => (c === "mp4" || c === "m4a" ? "mp4" : "matroska");

// ------------------------------------------------------------------ ffmpeg
const PROTOCOLS = "http,https,tcp,tls,crypto"; // blocks file:, concat:, etc. coming from a hostile playlist

function inputOptions(headers: StreamHeaders, readrate: number | null): string[] {
  const a = ["-protocol_whitelist", PROTOCOLS, "-rw_timeout", "30000000", "-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "5", "-seg_max_retry", "3"];
  if (headers.userAgent) a.push("-user_agent", headers.userAgent);
  if (headers.referer) a.push("-referer", headers.referer);
  if (readrate) a.push("-readrate", String(readrate));
  return a;
}

export function buildHlsArgs(o: { videoUrl: string; audioUrl?: string | null; headers?: StreamHeaders; partPath: string; container: Container; readrate?: number | null }): string[] {
  const h = o.headers ?? {};
  const args = ["-hide_banner", "-nostdin", "-v", "warning", "-nostats", "-progress", "pipe:1", "-stats_period", "0.5", ...inputOptions(h, o.readrate ?? null), "-i", o.videoUrl];
  if (o.audioUrl) args.push(...inputOptions(h, o.readrate ?? null), "-i", o.audioUrl);
  if (o.container === "m4a" || o.container === "mka") args.push("-map", "0:a:0", "-vn");
  else args.push("-map", "0:v:0?", "-map", o.audioUrl ? "1:a:0?" : "0:a?");
  args.push("-sn", "-dn", "-c", "copy", "-f", muxerFor(o.container), "-y", o.partPath);
  return args;
}

/** Approximate network speed cap for stream copy: FFmpeg can pace reading relative to media time. */
export function readrateForLimit(limitBytesPerSec: number, bandwidthBitsPerSec: number): number | null {
  if (!limitBytesPerSec || !bandwidthBitsPerSec) return null;
  const x = (limitBytesPerSec * 8) / bandwidthBitsPerSec;
  return Math.min(100, Math.max(0.05, Math.round(x * 1000) / 1000));
}

// ------------------------------------------------------------------ progress (-progress pipe:1)
export type FfProgress = { outTimeSec: number | null; totalSize: number | null; end: boolean };

export class FfProgressParser {
  private cur: Record<string, string> = {};
  /** Feed one line; returns a snapshot when a "progress=" line completes a block. */
  push(line: string): FfProgress | null {
    const i = line.indexOf("=");
    if (i < 0) return null;
    const k = line.slice(0, i).trim(), v = line.slice(i + 1).trim();
    this.cur[k] = v;
    if (k !== "progress") return null;
    const us = Number(this.cur.out_time_us ?? this.cur.out_time_ms);
    const size = Number(this.cur.total_size);
    const snap: FfProgress = { outTimeSec: Number.isFinite(us) && us >= 0 ? us / 1_000_000 : null, totalSize: Number.isFinite(size) && size >= 0 ? size : null, end: v === "end" };
    this.cur = {};
    return snap;
  }
}

/** FFmpeg's HLS reader SKIPS a segment it cannot open and still exits with success. We must treat that as a failed download. */
export const hasSegmentFailure = (line: string) => /failed to open segment|error when loading first segment/i.test(line);

export function classifyFfmpegError(stderr: string): { message: string; retryable: boolean } {
  const s = stderr.toLowerCase();
  if (/http error 40[13]|server returned 40[13]/.test(s)) return { message: "Access denied (HTTP 401/403). The link may have expired, or the stream needs a Referer.", retryable: false };
  if (/http error 404|server returned 404|http error 410/.test(s)) return { message: "A playlist or segment was not found (HTTP 404). The link may have expired.", retryable: false };
  if (/protocol not on whitelist/.test(s)) return { message: "The playlist tried to use a blocked protocol, so the download was stopped for safety.", retryable: false };
  if (/unsafe file extension|detected unsafe/.test(s)) return { message: "FFmpeg refused a segment type for safety reasons.", retryable: false };
  if (/invalid data found|no such file|not a valid|moov atom/.test(s)) return { message: "The stream data is invalid or incomplete.", retryable: false };
  if (/could not write header|not currently supported in container|codec.*not supported/.test(s)) return { message: "These codecs cannot be stored in the chosen container.", retryable: false };
  if (/failed to open segment/.test(s)) return { message: "A video segment could not be downloaded (connection lost or the server stopped serving it).", retryable: true };
  if (/timed out|connection reset|connection refused|network is unreachable|failed to resolve|name or service not known|end of file|i\/o error|broken pipe/.test(s)) return { message: "Network problem while downloading (connection lost or timed out).", retryable: true };
  return { message: stderr.trim().split("\n").slice(-2).join(" ").slice(0, 300) || "FFmpeg failed.", retryable: true };
}

// ------------------------------------------------------------------ file naming (shared with the direct engine)
export function safeFileStem(s: string): string {
  return (s || "video").replace(/[<>:"/\\|?*\x00-\x1f]/g, "_").replace(/\s+/g, " ").replace(/[. ]+$/g, "").trim().slice(0, 120) || "video";
}

/** Minimal yt-dlp-style template renderer: %(title)s %(id)s %(uploader)s %(resolution)s %(height)s %(ext)s */
export function renderTemplate(tmpl: string, vars: Record<string, string>, ext: string): string {
  let t = (tmpl || "%(title)s.%(ext)s").trim();
  if (/^[\\/]|\.\.|^[a-zA-Z]:/.test(t)) t = "%(title)s.%(ext)s";
  if (!/%\(ext\)s/.test(t)) t += ".%(ext)s";
  const out = t.replace(/%\((\w+)\)s/g, (_m, k) => (k === "ext" ? ext : safeFileStem(vars[k] ?? "")));
  const base = out.replace(/[\\/]+/g, "_");
  return /\.[A-Za-z0-9]{2,4}$/.test(base) ? base : `${base}.${ext}`;
}

export function shortId(s: string): string {
  let h = 5381;
  for (let i = 0; i < s.length; i++) h = ((h << 5) + h + s.charCodeAt(i)) >>> 0;
  return h.toString(36);
}

/** Canonical form for duplicate detection: ignores expiring query tokens. */
export function canonicalStreamUrl(u: string): string {
  try { const p = new URL(u); return `${p.origin}${p.pathname}`; } catch { return u; }
}

export function titleFromUrl(u: string): string {
  try {
    const parts = new URL(u).pathname.split("/").filter(Boolean).map(decodeURIComponent);
    const last = parts.at(-1) ?? "";
    const stem = last.replace(/\.m3u8$/i, "");
    const generic = /^(index|master|playlist|manifest|main|stream|chunklist|media|video)$/i.test(stem);
    const name = generic ? (parts.at(-2) ?? stem) : stem;
    return name ? name.replace(/[_-]+/g, " ").trim() : "HLS stream";
  } catch {
    return "HLS stream";
  }
}
