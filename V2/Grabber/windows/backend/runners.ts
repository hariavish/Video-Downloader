// Job runners for the Direct HLS engine and the Direct Media engine.
// They plug into the SAME job list, queues, priorities, history, notifications and settings as the yt-dlp engine.
import { isAbsolute, join } from "jsr:@std/path@1.1.6";
import type { Job } from "./types.ts";
import { formatEta, formatSpeed, limitStringToBytesPerSec, probeMedia } from "./media.ts";
import { exists } from "./storage.ts";
import {
  buildHlsArgs, canonicalStreamUrl, classifyFfmpegError, estimateHlsBytes, FfProgressParser, hasSegmentFailure, HlsError, inspectHls,
  pickAudioTrack, pickContainer, qualityLabels, readrateForLimit, renderTemplate, sanitizeHeaders, selectVariant, shortId,
} from "./hls.ts";
import { DirectError, downloadDirect, inspectDirect } from "./direct.ts";

export type Runner = Deno.ChildProcess | { abort: () => void };

export type EngineHost = {
  prefs: () => Record<string, any>;
  ffmpeg: string;
  defaultDir: string;
  jobs: Map<string, Job>;
  procs: Map<string, Runner>;
  killTree: (r: Runner) => Promise<void>;
  rateLimitFor: (job: Job, activeCount: number) => string;
  activeCount: () => number;
  save: () => void;
  notify: (type: "done" | "error" | "info" | "duplicate", title: string, message: string, jobId?: string, flag?: string) => void;
  pump: () => void;
  log: (m: string) => void;
};

const clamp = (v: unknown, lo: number, hi: number, d: number) => { const n = Math.round(Number(v)); return Number.isFinite(n) ? Math.min(hi, Math.max(lo, n)) : d; };

export function createEngineRunners(host: EngineHost) {
  const reset = (job: Job) => { job.speed = ""; job.speedBytes = 0; job.eta = ""; };

  async function uniquePath(p: string): Promise<string> {
    const m = /^(.*?)(\.[^./\\]+)?$/.exec(p)!;
    for (let i = 2; i < 1000; i++) {
      const cand = `${m[1]} (${i})${m[2] ?? ""}`;
      if (!(await exists(cand))) return cand;
    }
    return p;
  }

  /** Decides where the file goes, honouring save folder, playlist subfolders, filename template and the duplicate policy. */
  async function prepareOutput(job: Job, ext: string, vars: Record<string, string>): Promise<{ final: string; skip: boolean }> {
    const prefs = host.prefs();
    if (!isAbsolute(job.dir)) throw new Error(`Save folder must be a full path, e.g. ${host.defaultDir}`);
    const outDir = prefs.subfolders && job.folder ? join(job.dir, job.folder) : job.dir;
    await Deno.mkdir(outDir, { recursive: true });
    if (job.file && job.file.toLowerCase().endsWith("." + ext)) return { final: job.file, skip: false }; // resume / retry keeps the same target
    let final = join(outDir, renderTemplate(String(prefs.tmpl || ""), vars, ext));
    // only UNFINISHED jobs reserve a name; a finished file on disk is handled by the duplicate policy below
    const takenByOtherJob = [...host.jobs.values()].some((o) => o.id !== job.id && o.file === final && (o.status === "queued" || o.status === "downloading" || o.status === "paused"));
    if (takenByOtherJob || (await exists(final))) {
      if (prefs.dupes === "overwrite" && !takenByOtherJob) return { final, skip: false };
      if (prefs.dupes === "rename" || takenByOtherJob) final = await uniquePath(final);
      else return { final, skip: true };
    }
    return { final, skip: false };
  }

  function succeed(job: Job) {
    job.status = "done"; job.progress = 100; reset(job); job.completedAt = Date.now(); job.error = ""; job.errorDetails = "";
    job.rateLimit = ""; job.thumbnailStatus = "none";
    host.save();
    host.notify("done", "Download complete", job.title, job.id, "nDone");
  }

  async function fail(job: Job, message: string, details: string, retryable: boolean, part?: string) {
    reset(job);
    const prefs = host.prefs(), max = clamp(prefs.retries, 0, 10, 3);
    if (retryable && job.retryCount < max) {
      job.retryCount++; job.status = "queued"; job.error = `Retrying (${job.retryCount}/${max})…`; job.errorDetails = details;
      host.save();
      setTimeout(() => host.pump(), clamp(prefs.retryDelay, 1, 60, 3) * 1000);
      return;
    }
    if (part && job.engine === "hls") await Deno.remove(part).catch(() => {});   // HLS cannot resume: drop only THIS job's partial file
    job.status = "error"; job.error = message; job.errorDetails = details; job.rateLimit = "";
    host.save();
    host.notify("error", "Download failed", `${job.title}: ${message}`, job.id, "nFail");
  }

  async function finishFile(job: Job, part: string, final: string, expectDuration: number | null, wantVideo: boolean): Promise<string | null> {
    const st = await Deno.stat(part).catch(() => null);
    if (!st || st.size === 0) return "The download finished but the file is empty.";
    const probe = await probeMedia(part);
    if (!probe) return "The downloaded file could not be read as media (it may not be a real video or audio file).";
    if (wantVideo && !probe.height) return "The output has no video stream.";
    if (expectDuration && probe.duration && probe.duration < expectDuration * 0.95) {
      return `The download is incomplete (${Math.round(probe.duration)}s of ${Math.round(expectDuration)}s). Some segments were missing.`;
    }
    if (await exists(final)) await Deno.remove(final).catch(() => {});          // only reached for the "overwrite" policy
    await Deno.rename(part, final);
    job.file = final;
    const actual = await probeMedia(final);
    if (actual) { job.actual = actual; job.totalBytes = actual.size ?? st.size; job.downloadedBytes = job.totalBytes; }
    job.fileMissing = !(await exists(final));
    return null;
  }

  // ------------------------------------------------------------------ Direct HLS engine
  async function runHlsJob(job: Job, activeCount = 1) {
    let part = "";
    try {
      const headers = sanitizeHeaders(job.streamHeaders);
      const info = await inspectHls(job.url, headers);      // fresh read: validates the link, DRM and live status again
      const variant = info.kind === "master" ? selectVariant(info, job.quality) : null;
      if (info.kind === "master" && !variant) {
        throw new HlsError("invalid", `The quality "${job.quality}" is not offered by this stream (available: ${qualityLabels(info).join(", ")}).`);
      }
      const audio = variant ? pickAudioTrack(info, variant) : null;
      const prefersMkv = job.container === "mkv";
      let container = pickContainer(variant, job.container || "auto");
      if (info.durationSec && job.duration == null) job.duration = Math.round(info.durationSec);
      if (job.estimatedBytes == null) job.estimatedBytes = estimateHlsBytes(info, variant);

      const attempt = async (c: typeof container): Promise<{ ok: boolean; stderr: string; aborted: boolean; segFail: boolean }> => {
        const vars = { title: job.title, id: shortId(canonicalStreamUrl(job.url)), uploader: "HLS", resolution: variant ? `${variant.width}x${variant.height}` : "", height: variant ? String(variant.height) : "" };
        const prep = await prepareOutput(job, c, vars);
        if (prep.skip) { job.file = prep.final; job.progress = 100; host.notify("duplicate", "Already downloaded", job.title, job.id, "nDupe"); succeed(job); return { ok: true, stderr: "", aborted: false, segFail: false }; }
        job.file = prep.final; part = `${prep.final}.part`;
        await Deno.remove(part).catch(() => {});             // HLS always restarts clean
        const limit = limitStringToBytesPerSec(host.rateLimitFor(job, activeCount));
        const readrate = variant ? readrateForLimit(limit, variant.bandwidth) : null;
        job.rateLimit = limit ? (readrate ? `≈ ${formatSpeed(limit)}` : "not enforced for this stream") : "";
        const args = buildHlsArgs({ videoUrl: variant ? variant.url : info.url, audioUrl: audio?.uri ?? null, headers, partPath: part, container: c, readrate });
        const child = new Deno.Command(host.ffmpeg, { args, stdout: "piped", stderr: "piped" }).spawn();
        host.procs.set(job.id, child);

        const parser = new FfProgressParser();
        const samples: { t: number; size: number; media: number }[] = [];
        let segFail = false, errText = "";
        const errP = (async () => {
          const r = child.stderr.pipeThrough(new TextDecoderStream()).getReader(); let buf = "";
          while (true) {
            const { value, done } = await r.read(); if (done) break;
            buf += value; const ls = buf.split(/\r?\n/); buf = ls.pop() ?? "";
            for (const l of ls) {
              if (hasSegmentFailure(l) && !segFail) { segFail = true; host.killTree(child).catch(() => {}); }
              if (!/keepalive request failed|retrying with new connection/i.test(l) && errText.length < 4000) errText += l + "\n";
            }
          }
          return errText + buf;
        })();
        const rd = child.stdout.pipeThrough(new TextDecoderStream()).getReader(); let ob = "";
        while (true) {
          const { value, done } = await rd.read(); if (done) break;
          ob += value; const ls = ob.split(/\r?\n/); ob = ls.pop() ?? "";
          for (const l of ls) {
            const s = parser.push(l); if (!s) continue;
            const now = Date.now();
            if (s.totalSize != null) job.downloadedBytes = s.totalSize;
            if (s.outTimeSec != null && s.totalSize != null) {
              samples.push({ t: now, size: s.totalSize, media: s.outTimeSec });
              while (samples.length > 2 && now - samples[0].t > 4000) samples.shift();
              const a = samples[0], b = samples[samples.length - 1], dt = (b.t - a.t) / 1000;
              if (dt >= 1) {
                job.speedBytes = Math.max(0, (b.size - a.size) / dt); job.speed = formatSpeed(job.speedBytes);
                const mediaRate = (b.media - a.media) / dt;
                job.eta = info.durationSec && mediaRate > 0.01 ? formatEta(Math.max(0, (info.durationSec - b.media) / mediaRate)) : "";
              }
              if (info.durationSec) job.progress = Math.max(job.progress, Math.min(99, (s.outTimeSec / info.durationSec) * 100));
            }
          }
        }
        const status = await child.status; const stderr = await errP;
        if (host.procs.get(job.id) !== child) return { ok: false, stderr, aborted: true, segFail };
        host.procs.delete(job.id);
        return { ok: status.success && !segFail, stderr, aborted: false, segFail };
      };

      let r = await attempt(container);
      if (r.aborted) return;
      if (job.status === "done") { host.pump(); return; }
      // "auto" container: if the codecs did not fit MP4, retry once as MKV (still stream copy)
      if (!r.ok && !r.segFail && container === "mp4" && !prefersMkv && /could not write header|not currently supported in container/i.test(r.stderr)) {
        await Deno.remove(part).catch(() => {}); job.file = ""; container = "mkv"; r = await attempt("mkv"); if (r.aborted) return;
      }
      if (!r.ok) {
        const c = classifyFfmpegError(r.stderr || (r.segFail ? "failed to open segment" : ""));
        await fail(job, c.message, r.stderr.trim().slice(-1500), c.retryable, part);
      } else {
        const problem = await finishFile(job, part, job.file, info.durationSec, !variant?.audioOnly);
        if (problem) await fail(job, problem, "", true, part); else succeed(job);
      }
    } catch (e) {
      host.procs.delete(job.id);
      const retry = e instanceof HlsError ? ["unreachable", "timeout"].includes(e.kind) : false;
      const msg = e instanceof Deno.errors.NotFound ? "FFmpeg was not found. Restart Grabber so it can reinstall its tools." : e instanceof Error ? e.message : String(e);
      await fail(job, msg, "", retry, part || undefined);
    }
    host.pump();
  }

  // ------------------------------------------------------------------ Direct Media engine
  async function runDirectJob(job: Job, _activeCount = 1) {
    let part = "";
    const ac = new AbortController();
    const runner: Runner = { abort: () => ac.abort() };
    try {
      const headers = sanitizeHeaders(job.streamHeaders);
      const info = await inspectDirect(job.url, headers);
      if (job.estimatedBytes == null) job.estimatedBytes = info.size;
      const stem = info.filename.replace(/\.[^.]+$/, "");
      const prep = await prepareOutput(job, info.ext, { title: job.title && job.title !== job.url ? job.title : stem, id: shortId(canonicalStreamUrl(job.url)), uploader: "Direct", resolution: "", height: "" });
      job.file = prep.final;
      if (prep.skip) { job.progress = 100; host.notify("duplicate", "Already downloaded", job.title, job.id, "nDupe"); succeed(job); host.pump(); return; }
      part = `${prep.final}.part`;
      host.procs.set(job.id, runner);
      let lim = 0, limAt = 0;
      const getLimit = () => { // re-evaluated live: changing the speed limit applies to a running download at once
        const now = Date.now();
        if (now - limAt > 500) { lim = limitStringToBytesPerSec(host.rateLimitFor(job, Math.max(1, host.activeCount()))); limAt = now; job.rateLimit = lim ? formatSpeed(lim) : ""; }
        return lim;
      };
      await downloadDirect({
        url: info.url, partPath: part, headers, signal: ac.signal, rangeSupported: info.rangeSupported, etag: info.etag, getLimit,
        onProgress: (p) => {
          job.downloadedBytes = p.downloaded;
          if (p.total) { job.totalBytes = p.total; job.progress = Math.max(job.progress, Math.min(99, (p.downloaded / p.total) * 100)); }
          job.speedBytes = p.speedBytes; job.speed = p.speedBytes ? formatSpeed(p.speedBytes) : "";
          job.eta = p.total && p.speedBytes > 0 ? formatEta((p.total - p.downloaded) / p.speedBytes) : "";
        },
      });
      if (host.procs.get(job.id) !== runner) return;
      host.procs.delete(job.id);
      const problem = await finishFile(job, part, job.file, null, false);
      if (problem) await fail(job, problem, "", false); else succeed(job);
    } catch (e) {
      if (host.procs.get(job.id) !== runner && (e as Error)?.name === "AbortError") return; // paused or cancelled by the user: the .part is kept for resume
      host.procs.delete(job.id);
      const retry = e instanceof DirectError ? ["unreachable", "timeout"].includes(e.kind) : (e as Error)?.name !== "AbortError";
      await fail(job, e instanceof Error ? e.message : String(e), "", retry);          // partial file is kept so a retry resumes
    }
    host.pump();
  }

  return { runHlsJob, runDirectJob };
}
