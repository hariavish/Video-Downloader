// Direct Media engine: plain video/audio file URLs (.mp4, .mkv, .mp3 ...), downloaded natively with HTTP range support.
// Supports real pause/resume (HTTP Range), an exact live-adjustable speed limit, and progress from Content-Length.
import { cleanHeaderValue, type StreamHeaders, safeFileStem } from "./hls.ts";

export const DIRECT_EXTS = new Set(["mp4", "m4v", "mkv", "webm", "mov", "avi", "mp3", "m4a", "aac", "opus", "ogg", "oga", "flac", "wav", "wmv", "flv", "ts"]);
const AUDIO_EXTS = new Set(["mp3", "m4a", "aac", "opus", "ogg", "oga", "flac", "wav"]);

export type DirectInfo = {
  url: string;
  filename: string; // sanitized, with extension
  ext: string;
  size: number | null;
  rangeSupported: boolean;
  contentType: string;
  isAudio: boolean;
  etag: string;
};

export class DirectError extends Error {
  kind: "invalid" | "expired" | "unreachable" | "notMedia" | "timeout";
  constructor(kind: DirectError["kind"], message: string) {
    super(message);
    this.kind = kind;
  }
}

export function directExt(u: string): string {
  try {
    const m = /\.([A-Za-z0-9]{2,5})$/.exec(new URL(u).pathname);
    return m ? m[1].toLowerCase() : "";
  } catch {
    return "";
  }
}
export function isDirectMediaUrl(u: string): boolean {
  try {
    const p = new URL(u);
    if (!/^https?:$/.test(p.protocol)) return false;
    if (/\.m3u8($|[/;])/i.test(p.pathname)) return false;
    return DIRECT_EXTS.has(directExt(u));
  } catch {
    return false;
  }
}

function reqHeaders(h: StreamHeaders, extra: Record<string, string> = {}): Record<string, string> {
  return { ...(h.referer ? { Referer: h.referer } : {}), ...(h.userAgent ? { "User-Agent": h.userAgent } : {}), ...extra };
}

function filenameFrom(res: Response, url: string): string {
  const cd = res.headers.get("content-disposition") || "";
  const m = /filename\*=UTF-8''([^;]+)|filename="?([^";]+)"?/i.exec(cd);
  let name = m ? decodeURIComponent((m[1] || m[2] || "").trim()) : "";
  if (!name) { try { name = decodeURIComponent(new URL(url).pathname.split("/").filter(Boolean).at(-1) ?? ""); } catch { /* ignore */ } }
  return safeFileStem(name.replace(/\.[A-Za-z0-9]{2,5}$/, "")) + (directExt(name) ? "." + directExt(name) : "");
}

export async function inspectDirect(url: string, headers: StreamHeaders = {}, timeoutMs = 15000): Promise<DirectInfo> {
  const run = async (method: string, extra: Record<string, string>) => {
    const ac = new AbortController();
    const timer = setTimeout(() => ac.abort(), timeoutMs);
    try {
      return await fetch(url, { method, redirect: "follow", signal: ac.signal, headers: reqHeaders(headers, extra) });
    } finally {
      clearTimeout(timer);
    }
  };
  let res: Response;
  try {
    res = await run("HEAD", {});
    if (res.status === 405 || res.status === 501 || res.status === 403) res = await run("GET", { Range: "bytes=0-0" });
  } catch (e) {
    if ((e as Error)?.name === "AbortError") throw new DirectError("timeout", "The server took too long to answer.");
    throw new DirectError("unreachable", `Could not reach the server: ${(e as Error)?.message ?? e}`);
  }
  try { await res.body?.cancel(); } catch { /* ignore */ }
  if (res.status === 401 || res.status === 403) throw new DirectError("expired", `Access denied (HTTP ${res.status}). The link may have expired, or it needs a Referer.`);
  if (res.status === 404 || res.status === 410) throw new DirectError("expired", `File not found (HTTP ${res.status}). The link may have expired.`);
  if (!res.ok && res.status !== 206) throw new DirectError("unreachable", `The server answered HTTP ${res.status}.`);
  const ct = (res.headers.get("content-type") || "").toLowerCase();
  if (ct.startsWith("text/html") || ct.includes("json") || ct.startsWith("text/plain")) throw new DirectError("notMedia", "That link opens a web page, not a media file.");
  const cr = /\/(\d+)$/.exec(res.headers.get("content-range") || "");
  const size = cr ? Number(cr[1]) : Number(res.headers.get("content-length")) || null;
  const filename = filenameFrom(res, res.url || url) || "download";
  const ext = directExt(filename) || directExt(url) || "mp4";
  return {
    url: res.url || url, filename: /\.[A-Za-z0-9]{2,5}$/.test(filename) ? filename : `${filename}.${ext}`, ext, size,
    rangeSupported: res.status === 206 || /bytes/i.test(res.headers.get("accept-ranges") || ""), contentType: ct,
    isAudio: AUDIO_EXTS.has(ext) || ct.startsWith("audio/"), etag: res.headers.get("etag") || "",
  };
}

export type DirectProgress = { downloaded: number; total: number | null; speedBytes: number };

/**
 * Streams `url` into `partPath`. Resumes from the existing .part when the server supports ranges.
 * `getLimit()` is read continuously, so speed-limit changes apply immediately. Resolves with the final byte count.
 */
export async function downloadDirect(o: {
  url: string; partPath: string; headers?: StreamHeaders; signal: AbortSignal; rangeSupported: boolean; etag: string;
  getLimit: () => number; onProgress: (p: DirectProgress) => void;
}): Promise<{ bytes: number; resumedFrom: number }> {
  let start = 0;
  if (o.rangeSupported) { try { start = (await Deno.stat(o.partPath)).size; } catch { start = 0; } }
  const res = await fetch(o.url, { signal: o.signal, redirect: "follow", headers: reqHeaders(o.headers ?? {}, start > 0 ? { Range: `bytes=${start}-`, ...(o.etag ? { "If-Range": o.etag } : {}) } : {}) });
  if (res.status === 401 || res.status === 403) throw new DirectError("expired", `Access denied (HTTP ${res.status}). The link may have expired.`);
  if (res.status === 404 || res.status === 410) throw new DirectError("expired", `File not found (HTTP ${res.status}).`);
  if (res.status === 416) { // our partial is already complete or stale
    const st = await Deno.stat(o.partPath).catch(() => null);
    if (st) return { bytes: st.size, resumedFrom: st.size };
    throw new DirectError("invalid", "The server rejected the resume request.");
  }
  if (!res.ok || !res.body) throw new DirectError("unreachable", `The server answered HTTP ${res.status}.`);
  const resumed = res.status === 206 && start > 0;
  if (!resumed) start = 0; // server ignored the range: begin again from zero
  const cr = /\/(\d+)$/.exec(res.headers.get("content-range") || "");
  const total = resumed ? (cr ? Number(cr[1]) : null) : Number(res.headers.get("content-length")) || null;
  const file = await Deno.open(o.partPath, { write: true, create: true, truncate: !resumed, append: resumed });
  let done = start, windowStart = Date.now(), windowBytes = 0, speed = 0, lastReport = 0;
  try {
    const reader = res.body.getReader();
    while (true) {
      const { value, done: fin } = await reader.read();
      if (fin) break;
      await file.write(value);
      done += value.length; windowBytes += value.length;
      const now = Date.now(), el = now - windowStart;
      const limit = o.getLimit();
      if (limit > 0) { // token-bucket style pacing: sleep until the bytes read so far are "allowed" at this rate
        const due = (windowBytes / limit) * 1000 - el;
        if (due > 5) await new Promise((r) => setTimeout(r, Math.min(due, 2000)));
      }
      const el2 = Date.now() - windowStart;
      if (el2 >= 300) speed = (windowBytes / el2) * 1000;          // live estimate from the current window
      if (el2 >= 1500) { windowStart = Date.now(); windowBytes = 0; } // start a fresh window so the estimate follows changes
      if (now - lastReport >= 400) { lastReport = now; o.onProgress({ downloaded: done, total: total ? (resumed ? total : total) : null, speedBytes: speed }); }
    }
  } finally {
    file.close();
  }
  o.onProgress({ downloaded: done, total: total ?? done, speedBytes: 0 });
  if (total && done < total) throw new DirectError("unreachable", `The connection ended early (${done} of ${total} bytes).`);
  return { bytes: done, resumedFrom: start };
}

export const sanitizeDirectHeaders = (h: unknown): StreamHeaders => {
  const o = (h && typeof h === "object" ? h : {}) as Record<string, unknown>;
  let referer = cleanHeaderValue(o.referer, 2000);
  if (referer && !/^https?:\/\//i.test(referer)) referer = "";
  const userAgent = cleanHeaderValue(o.userAgent, 300);
  return { ...(referer ? { referer } : {}), ...(userAgent ? { userAgent } : {}) };
};
