import { basename, dirname, extname, isAbsolute, join } from "jsr:@std/path@1.1.6";
import { AUDIO_EXT, BITRATE, FFPROBE, FFMPEG, IS_WIN } from "./constants.ts";
import { buildCookieArgs } from "./cookies.ts";
import { ActualMediaInfo, Job, SizeEstimate } from "./types.ts";
import { clampInt, exists, log } from "./storage.ts";

export function qualityToHeight(q?: string): number {
  const s = String(q || "1080p").trim().toLowerCase();
  if (s === "best" || s === "max" || s === "source") return Number.POSITIVE_INFINITY;
  if (s === "8k" || s === "4320p" || s === "4320") return 4320;
  if (s === "4k" || s === "2160p" || s === "2160" || s === "uhd") return 2160;
  if (s === "2k" || s === "1440p" || s === "1440" || s === "qhd") return 1440;
  const n = parseInt(s, 10);
  return Number.isFinite(n) && n >= 144 ? n : 1080;
}

export function heightToLabel(h: number): string {
  if (!Number.isFinite(h) || h <= 0) return "Unknown";
  if (h >= 4320) return "8K";
  if (h >= 2160) return "4K";
  if (h >= 1440) return "1440p";
  return `${h}p`;
}

export function effectiveFormatHeight(f: { width?: number | null; height?: number | null }): number {
  const h = Number(f.height) || 0;
  const w = Number(f.width) || 0;
  if (h > 0 && w > 0) {
    // Portrait videos (e.g. 2160x3840) have resolution tier = min(w, h) = 2160.
    // Ultrawide videos (e.g. 3840x1600) have 4K width so tier ~ round(w * 9 / 16) = 2160.
    if (h > w) return w;
    return Math.max(h, Math.round((w * 9) / 16));
  }
  return h;
}

export function canonicalizeUrl(rawUrl: string): {
  canonicalUrl: string;
  platform: string;
  videoId: string;
  playlistId: string;
  isCombinedVideoPlaylist: boolean;
} {
  try {
    const u = new URL(rawUrl.trim());
    const host = u.hostname.replace(/^www\./, "").toLowerCase();

    if (host === "youtu.be" || host.endsWith("youtube.com") || host.endsWith("youtube-nocookie.com")) {
      let videoId = "";
      if (host === "youtu.be") {
        videoId = u.pathname.replace(/^\//, "").split("/")[0] ?? "";
      } else if (u.pathname === "/watch") {
        videoId = u.searchParams.get("v") ?? "";
      } else {
        const m = u.pathname.match(/^\/(shorts|live|embed|v)\/([A-Za-z0-9_-]{6,})/);
        if (m) videoId = m[2];
      }
      const playlistId = u.searchParams.get("list") ?? "";
      const isCombinedVideoPlaylist = Boolean(videoId && playlistId && !playlistId.startsWith("RD"));
      const canonicalUrl = videoId
        ? `https://www.youtube.com/watch?v=${videoId}`
        : playlistId
        ? `https://www.youtube.com/playlist?list=${playlistId}`
        : `${u.origin}${u.pathname}`;
      return { canonicalUrl, platform: "youtube", videoId, playlistId, isCombinedVideoPlaylist };
    }

    const spMatch = rawUrl.match(/open\.spotify\.com\/(track|playlist|album)\/([A-Za-z0-9]+)|^spotify:(track|playlist|album):([A-Za-z0-9]+)/);
    if (spMatch) {
      const kind = spMatch[1] || spMatch[3];
      const id = spMatch[2] || spMatch[4];
      return {
        canonicalUrl: `https://open.spotify.com/${kind}/${id}`,
        platform: "spotify",
        videoId: id,
        playlistId: kind === "playlist" || kind === "album" ? id : "",
        isCombinedVideoPlaylist: false,
      };
    }

    // Strip common tracking parameters for generic URLs
    for (const k of ["si", "pp", "feature", "utm_source", "utm_medium", "utm_campaign", "utm_content"]) {
      u.searchParams.delete(k);
    }
    const clean = u.toString();
    return {
      canonicalUrl: clean,
      platform: host || "web",
      videoId: clean,
      playlistId: "",
      isCombinedVideoPlaylist: false,
    };
  } catch {
    return { canonicalUrl: rawUrl, platform: "web", videoId: rawUrl, playlistId: "", isCombinedVideoPlaylist: false };
  }
}

export function commonArgs(prefs: Record<string, any>): string[] {
  const a = [
    "--socket-timeout",
    String(clampInt(prefs.timeout, 5, 300, 30)),
    "--retries",
    String(clampInt(prefs.retries, 0, 50, 3)),
  ];
  if (prefs.proxy && String(prefs.phost).trim()) {
    const cred = prefs.puser
      ? `${encodeURIComponent(prefs.puser)}${prefs.ppass ? ":" + encodeURIComponent(prefs.ppass) : ""}@`
      : "";
    const scheme = ["http", "https", "socks5"].includes(String(prefs.ptype).toLowerCase())
      ? String(prefs.ptype).toLowerCase()
      : "http";
    a.push("--proxy", `${scheme}://${cred}${String(prefs.phost).trim()}${prefs.pport ? ":" + String(prefs.pport).trim() : ""}`);
  }
  a.push(...buildCookieArgs(prefs));
  return a;
}

function buildFormatSort(h: number, vformat: string, aformat: string, vcodecPref: string): string {
  const parts: string[] = [];
  if (Number.isFinite(h)) {
    parts.push(`res:${h}`);
  }
  // Codec tie-breaker ONLY after resolution matches: never let H.264 block 4K/8K VP9/AV1!
  const pref = String(vcodecPref || "auto").toLowerCase();
  if (pref === "h264") parts.push("vcodec:h264");
  else if (pref === "h265") parts.push("vcodec:h265");
  else if (pref === "vp9") parts.push("vcodec:vp9");
  else if (pref === "av1") parts.push("vcodec:av01");
  else if (vformat === "mp4") parts.push("vcodec:h264", "vext:mp4");
  else if (vformat === "webm") parts.push("vcodec:vp9", "vext:webm");
  else parts.push("vcodec:av01");

  if (aformat === "aac") parts.push("acodec:aac", "aext:m4a");
  else if (aformat === "opus") parts.push("acodec:opus", "aext:webm");
  else if (aformat === "mp3") parts.push("acodec:mp3");

  return parts.join(",");
}

export function resolveUniquePath(dir: string, filename: string): string {
  const ext = extname(filename);
  const stem = ext ? filename.slice(0, -ext.length) : filename;
  let candidate = join(dir, filename);
  let i = 1;
  while (true) {
    try {
      Deno.statSync(candidate);
      candidate = join(dir, `${stem} (${i})${ext}`);
      i++;
    } catch {
      return candidate;
    }
  }
}

export function ytdlpArgs(job: Job, prefs: Record<string, any>, limitRate: string): string[] {
  let tmpl = String(prefs.tmpl || "%(title)s.%(ext)s").trim();
  if (/^[\\/]|\.\.|^[a-zA-Z]:/.test(tmpl)) tmpl = "%(title)s.%(ext)s";
  if (!/%\(ext\)s/.test(tmpl)) tmpl += ".%(ext)s";

  const outDir = prefs.subfolders && job.folder ? join(job.dir, job.folder) : job.dir;
  if (prefs.dupes === "rename") {
    // Append video ID or autonumber fallback if user wants non-overwriting rename
    if (!/%\((?:id|autonumber)\)s/.test(tmpl)) {
      tmpl = tmpl.replace(/\.%\(ext\)s$/, " [%(id)s].%(ext)s");
    }
  }

  const audioOnly = job.vformat === "none";
  const container = job.vformat === "webm" && job.aformat === "aac" ? "mkv" : job.vformat;
  const supportsEmbedThumb = audioOnly || container !== "webm";

  const subs = (prefs.subs || (prefs.embedSubs && !audioOnly))
    ? [
        "--write-subs",
        "--write-auto-subs",
        "--sub-langs",
        "en.*,en",
        ...(prefs.embedSubs && !audioOnly ? ["--embed-subs"] : []),
      ]
    : [];
  const meta = prefs.meta ? ["--embed-metadata"] : [];
  const thumb = !prefs.thumbs
    ? []
    : supportsEmbedThumb
    ? ["--embed-thumbnail", "--convert-thumbnails", "jpg"]
    : ["--write-thumbnail", "--convert-thumbnails", "jpg"];

  const base = [
    "--newline",
    // IMPORTANT: --print (used below) makes yt-dlp imply --quiet, which silently suppresses ALL
    // progress output. --progress forces it back on, and the template gives us exact byte counters.
    "--progress",
    "--progress-template",
    "download:GRABBER_PROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s",
    "--no-playlist",
    "--ffmpeg-location",
    FFMPEG,
    ...(IS_WIN ? ["--windows-filenames"] : []),
    "--print",
    "after_move:GRABBER_FILEPATH:%(filepath)s",
    "-o",
    join(outDir, tmpl),
    ...commonArgs(prefs),
    ...subs,
    prefs.dupes === "overwrite" ? "--force-overwrites" : "--no-overwrites",
    ...(prefs.temp && isAbsolute(String(prefs.temp)) ? ["--paths", `temp:${prefs.temp}`] : []),
    ...(limitRate ? ["--limit-rate", limitRate] : []),
  ];

  if (audioOnly) {
    return [
      ...base,
      "-f",
      "bestaudio/best",
      "-x",
      "--audio-format",
      AUDIO_EXT[job.aformat] ?? "mp3",
      "--audio-quality",
      BITRATE[job.abitrate] ?? "320K",
      ...thumb,
      ...meta,
      "--",
      job.url,
    ];
  }

  const h = qualityToHeight(job.quality);
  const sort = buildFormatSort(h, job.vformat, job.aformat, prefs.vcodecPref);
  const merge = job.aformat === "none" ? ["--remux-video", container] : ["--merge-output-format", container];

  // Resolution-first selector: always allow VP9/AV1/HEVC/H.264 streams up to requested height
  // and let -S rank exact resolution first, then codec/container compatibility.
  const sel = job.aformat === "none" ? "bv*/b" : "bv*+ba/b";

  return [
    ...base,
    "-f",
    sel,
    "-S",
    sort,
    ...merge,
    ...thumb,
    ...meta,
    "--",
    job.url,
  ];
}

export function parseSpeedToBytesPerSec(speedStr: string): number {
  const m = speedStr.trim().match(/^(\d+(?:\.\d+)?)\s*([KMG]?i?B)\/s$/i);
  if (!m) return 0;
  const val = parseFloat(m[1]);
  const unit = m[2].toUpperCase();
  if (unit.startsWith("K")) return Math.round(val * (unit.includes("I") ? 1024 : 1000));
  if (unit.startsWith("M")) return Math.round(val * (unit.includes("I") ? 1048576 : 1000000));
  if (unit.startsWith("G")) return Math.round(val * (unit.includes("I") ? 1073741824 : 1000000000));
  return Math.round(val);
}

export function parseSizeToBytes(sizeStr: string): number {
  const m = sizeStr.trim().match(/^~?\s*(\d+(?:\.\d+)?)\s*([KMG]?i?B)$/i);
  if (!m) return 0;
  const val = parseFloat(m[1]);
  const unit = m[2].toUpperCase();
  if (unit.startsWith("K")) return Math.round(val * (unit.includes("I") ? 1024 : 1000));
  if (unit.startsWith("M")) return Math.round(val * (unit.includes("I") ? 1048576 : 1000000));
  if (unit.startsWith("G")) return Math.round(val * (unit.includes("I") ? 1073741824 : 1000000000));
  return Math.round(val);
}

// Parses our own --progress-template line:
// GRABBER_PROG|downloaded_bytes|total_bytes|total_bytes_estimate|speed_bytes_per_sec|eta_seconds
export function parseProgressTemplate(line: string) {
  const at = line.indexOf("GRABBER_PROG|");
  if (at < 0) return null;
  const f = line.slice(at).trim().split("|");
  const num = (s?: string) => {
    const n = Number(s);
    return s && s !== "None" && s !== "NA" && Number.isFinite(n) && n > 0 ? n : 0;
  };
  return { downloaded: num(f[1]), total: num(f[2]) || num(f[3]), speedBytes: num(f[4]), etaSec: num(f[5]) };
}

export function formatSpeed(bps: number): string {
  if (!bps || bps <= 0) return "";
  if (bps >= 1048576) return `${(bps / 1048576).toFixed(2)}MiB/s`;
  return `${(bps / 1024).toFixed(1)}KiB/s`;
}

export function formatEta(sec: number): string {
  if (!sec || sec <= 0) return "";
  const s = Math.round(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(r)}` : `${pad(m)}:${pad(r)}`;
}

// "[download]  45.3% of ~ 120.4MiB at  3.20MiB/s ETA 00:23"
export function parseProgress(line: string) {
  const m = line.match(
    /\[download\]\s+(\d+(?:\.\d+)?)%(?:\s+of\s+(~?\s*\d+(?:\.\d+)?\s*[KMG]?i?B))?(?:.*?\sat\s+(\S+))?(?:\s+ETA\s+(\S+))?/,
  );
  if (!m) return null;
  const percent = parseFloat(m[1]);
  const totalBytes = m[2] ? parseSizeToBytes(m[2]) : 0;
  const speed = m[3] && m[3] !== "Unknown" ? m[3] : "";
  const speedBytes = speed ? parseSpeedToBytesPerSec(speed) : 0;
  const eta = m[4] && m[4] !== "Unknown" ? m[4] : "";
  return { percent, totalBytes, speed, speedBytes, eta };
}

export function limitStringToBytesPerSec(limit: string): number {
  const m = String(limit || "").trim().match(/^(\d+(?:\.\d+)?)([KkMmGg]?)$/);
  if (!m) return 0;
  const n = parseFloat(m[1]);
  const u = m[2].toUpperCase();
  if (u === "G") return n * 1024 * 1024 * 1024;
  if (u === "M") return n * 1024 * 1024;
  if (u === "K") return n * 1024;
  return n;
}

export function bytesPerSecToLimitString(bps: number): string {
  if (!bps || bps <= 0) return "";
  if (bps >= 1048576) return `${Math.max(0.1, +(bps / 1048576).toFixed(2))}M`;
  return `${Math.max(32, Math.round(bps / 1024))}K`;
}

// Estimate size using the EXACT same resolution-first + codec-tie-breaker ranking
export function estimateBytes(info: any, o: any): SizeEstimate {
  const dur: number = Number(info?.duration) || 0;
  const fm: any[] = Array.isArray(info?.formats) ? info.formats : [];

  if (o.vformat === "none") {
    const abr = parseInt(BITRATE[o.abitrate] ?? "320", 10);
    if (!dur) return { bytes: null, minBytes: null, maxBytes: null, precision: "unknown" };
    const est = Math.round(abr * 125 * dur * 1.02); // ~2% container/metadata overhead
    return {
      bytes: est,
      minBytes: Math.round(est * 0.88),
      maxBytes: Math.round(est * 1.12),
      precision: "bitrate",
      audioCodec: o.aformat,
    };
  }

  const targetH = qualityToHeight(o.quality);
  const videoOnly = fm.filter((f) => f.vcodec && f.vcodec !== "none" && (!f.acodec || f.acodec === "none"));
  const allVideo = fm.filter((f) => f.vcodec && f.vcodec !== "none");
  let pool = videoOnly.length ? videoOnly : allVideo;
  if (!pool.length) return { bytes: null, minBytes: null, maxBytes: null, precision: "unknown" };

  if (Number.isFinite(targetH)) {
    const fit = pool.filter((f) => effectiveFormatHeight(f) <= targetH);
    if (fit.length) pool = fit;
  }

  const codecRank = (f: any) => {
    const vc = String(f.vcodec || "").toLowerCase();
    const pref = String(o.vcodecPref || "auto").toLowerCase();
    if (pref === "h264" && vc.startsWith("avc")) return 4;
    if (pref === "h265" && (vc.startsWith("hev") || vc.startsWith("hvc") || vc.includes("265"))) return 4;
    if (pref === "vp9" && vc.startsWith("vp9")) return 4;
    if (pref === "av1" && vc.startsWith("av01")) return 4;
    if (o.vformat === "mp4") return vc.startsWith("avc") ? 3 : vc.startsWith("av01") ? 2 : 1;
    if (o.vformat === "webm") return vc.startsWith("vp9") || f.ext === "webm" ? 3 : 1;
    return vc.startsWith("av01") ? 3 : vc.startsWith("vp9") ? 2 : 1;
  };

  // Resolution first, then codec preference, then bitrate
  const video = [...pool].sort((a, b) => {
    const ha = effectiveFormatHeight(a);
    const hb = effectiveFormatHeight(b);
    if (hb !== ha) return hb - ha;
    const ca = codecRank(a);
    const cb = codecRank(b);
    if (cb !== ca) return cb - ca;
    return (b.tbr ?? 0) - (a.tbr ?? 0);
  })[0];

  if (!video) return { bytes: null, minBytes: null, maxBytes: null, precision: "unknown" };

  let total = 0;
  let precision: SizeEstimate["precision"] = "unknown";

  const measureStream = (f: any): { bytes: number; level: SizeEstimate["precision"] } => {
    if (typeof f.filesize === "number" && f.filesize > 0) return { bytes: f.filesize, level: "exact" };
    if (typeof f.filesize_approx === "number" && f.filesize_approx > 0) return { bytes: f.filesize_approx, level: "approx" };
    const br = Number(f.tbr ?? f.vbr ?? f.abr ?? 0);
    if (br > 0 && dur > 0) return { bytes: Math.round(br * 125 * dur), level: "bitrate" };
    return { bytes: 0, level: "unknown" };
  };

  const vm = measureStream(video);
  if (vm.bytes > 0) {
    total += vm.bytes;
    precision = vm.level;
  }
  const hasVideoSize = vm.bytes > 0;
  let audioCodec: string | undefined;

  if (o.aformat !== "none" && (!video.acodec || video.acodec === "none")) {
    let audios = fm.filter((f) => f.acodec && f.acodec !== "none" && (!f.vcodec || f.vcodec === "none"));
    const want = o.aformat === "opus"
      ? audios.filter((f) => String(f.acodec).startsWith("opus"))
      : o.aformat === "aac"
      ? audios.filter((f) => f.ext === "m4a" || String(f.acodec).includes("mp4a"))
      : [];
    if (want.length) audios = want;
    const audio = [...audios].sort((a, b) => (b.abr ?? b.tbr ?? 0) - (a.abr ?? a.tbr ?? 0))[0];
    if (audio) {
      audioCodec = audio.acodec;
      const am = measureStream(audio);
      if (am.bytes > 0) {
        total += am.bytes;
        if (am.level === "bitrate") precision = "bitrate";
        else if (am.level === "approx" && precision === "exact") precision = "approx";
        else if (precision === "unknown") precision = am.level;
      }
    }
  } else {
    audioCodec = video.acodec !== "none" ? video.acodec : undefined;
  }

  if (!hasVideoSize || total <= 0) {
    return {
      bytes: null,
      minBytes: null,
      maxBytes: null,
      precision: "unknown",
      videoCodec: video.vcodec,
      audioCodec,
      resolution: heightToLabel(effectiveFormatHeight(video)),
    };
  }

  const rounded = Math.round(total);
  return {
    bytes: rounded,
    minBytes: precision === "bitrate" ? Math.round(rounded * 0.85) : precision === "approx" ? Math.round(rounded * 0.92) : rounded,
    maxBytes: precision === "bitrate" ? Math.round(rounded * 1.15) : precision === "approx" ? Math.round(rounded * 1.08) : rounded,
    precision,
    videoCodec: video.vcodec,
    audioCodec,
    resolution: heightToLabel(effectiveFormatHeight(video)),
  };
}

export async function probeMedia(filePath: string): Promise<ActualMediaInfo | null> {
  if (!filePath || !(await exists(filePath))) return null;
  const st = await Deno.stat(filePath).catch(() => null);
  const size = st?.size ?? 0;

  if (!(await exists(FFPROBE))) {
    return { size, verifiedAt: Date.now() };
  }

  try {
    const r = await new Deno.Command(FFPROBE, {
      args: ["-v", "quiet", "-print_format", "json", "-show_format", "-show_streams", filePath],
      stdout: "piped",
      stderr: "null",
    }).output();
    if (!r.success) return { size, verifiedAt: Date.now() };

    const data = JSON.parse(new TextDecoder().decode(r.stdout));
    const streams: any[] = data.streams ?? [];
    const videoStreams = streams.filter((s) => s.codec_type === "video" && s.disposition?.attached_pic !== 1);
    const attachedPics = streams.filter(
      (s) =>
        s.disposition?.attached_pic === 1 ||
        (s.codec_type === "video" && ["mjpeg", "png", "webp"].includes(String(s.codec_name || "").toLowerCase()) && videoStreams.length === 0),
    );
    const primaryVideo = videoStreams[0];
    const primaryAudio = streams.find((s) => s.codec_type === "audio");

    const width = primaryVideo?.width ? Number(primaryVideo.width) : undefined;
    const height = primaryVideo?.height ? Number(primaryVideo.height) : undefined;
    const effH = width && height ? effectiveFormatHeight({ width, height }) : height ?? 0;

    return {
      width,
      height,
      resolutionLabel: effH ? heightToLabel(effH) : undefined,
      vcodec: primaryVideo?.codec_name,
      acodec: primaryAudio?.codec_name,
      size: size || (data.format?.size ? Number(data.format.size) : undefined),
      duration: data.format?.duration ? Math.round(Number(data.format.duration)) : undefined,
      thumbnailEmbedded: attachedPics.length > 0,
      verifiedAt: Date.now(),
    };
  } catch (e) {
    log(`probeMedia(${filePath}) failed: ${e}`);
    return { size, verifiedAt: Date.now() };
  }
}

export async function verifyAndCleanupThumbnails(
  filePath: string,
  thumbsEnabled: boolean,
  audioOnly: boolean,
  probe: ActualMediaInfo | null,
): Promise<{ status: "embedded" | "sidecar" | "none" | "failed"; sidecar?: string }> {
  if (!thumbsEnabled || !filePath) return { status: "none" };
  const dir = dirname(filePath);
  const ext = extname(filePath).toLowerCase();
  const stem = filePath.slice(0, filePath.length - ext.length);
  const sidecarCandidates = [`${stem}.jpg`, `${stem}.jpeg`, `${stem}.png`, `${stem}.webp`];

  if (ext === ".webm") {
    for (const c of sidecarCandidates) {
      if (await exists(c)) return { status: "sidecar", sidecar: c };
    }
    return { status: "failed" };
  }

  let embedded = Boolean(probe?.thumbnailEmbedded);
  // Some MKV containers store cover art as an attachment stream (`codec_type: "attachment"`)
  if (!embedded && ext === ".mkv" && (await exists(FFPROBE))) {
    try {
      const r = await new Deno.Command(FFPROBE, {
        args: ["-v", "quiet", "-print_format", "json", "-show_streams", filePath],
        stdout: "piped",
        stderr: "null",
      }).output();
      if (r.success) {
        const d = JSON.parse(new TextDecoder().decode(r.stdout));
        embedded = (d.streams ?? []).some((s: any) => s.codec_type === "attachment" || /cover/i.test(String(s.tags?.filename || "")));
      }
    } catch { /* ignore */ }
  }

  // If yt-dlp embedded the thumbnail, remove any duplicate stray sidecar image left behind
  if (embedded) {
    for (const c of sidecarCandidates) {
      if (await exists(c)) {
        await Deno.remove(c).catch(() => {});
      }
    }
    return { status: "embedded" };
  }

  // Check if a sidecar image was saved instead
  for (const c of sidecarCandidates) {
    if (await exists(c)) {
      // Attempt safe embedding into MP4/M4A/MP3 using ffmpeg if sidecar exists and embed didn't happen
      if ([".mp4", ".m4a", ".mp3"].includes(ext) && (await exists(FFMPEG))) {
        const tmpOut = join(dir, `.thumb_${basename(filePath)}`);
        const args = audioOnly
          ? ["-y", "-i", filePath, "-i", c, "-map", "0:a", "-map", "1:0", "-c", "copy", "-id3v2_version", "3", "-disposition:v:0", "attached_pic", tmpOut]
          : ["-y", "-i", filePath, "-i", c, "-map", "0", "-map", "1", "-c", "copy", "-disposition:v:1", "attached_pic", tmpOut];
        const r = await new Deno.Command(FFMPEG, { args, stdout: "null", stderr: "null" }).output();
        if (r.success && (await exists(tmpOut))) {
          await Deno.rename(tmpOut, filePath).catch(async () => {
            await Deno.remove(tmpOut).catch(() => {});
          });
          await Deno.remove(c).catch(() => {});
          return { status: "embedded" };
        }
        await Deno.remove(tmpOut).catch(() => {});
      }
      return { status: "sidecar", sidecar: c };
    }
  }

  return { status: "failed" };
}
