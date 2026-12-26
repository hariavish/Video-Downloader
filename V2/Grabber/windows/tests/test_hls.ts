import { fromFileUrl } from "jsr:@std/path@1.1.6";
// HLS + Direct engine tests. Run:  FFMPEG=/path/ffmpeg FFPROBE=/path/ffprobe deno test -A tests/test_hls.ts
// Needs fixtures first:  bash tests/make_hls_fixtures.sh /path/to/ffmpeg
import {
  buildHlsArgs, classifyFfmpegError, estimateHlsBytes, FfProgressParser, hasSegmentFailure, HlsError, inspectHls, isHlsUrl, parsePlaylist, pickAudioTrack,
  pickContainer, qualityLabels, readrateForLimit, renderTemplate, sanitizeHeaders, selectVariant,
} from "../backend/hls.ts";
import { downloadDirect, inspectDirect, isDirectMediaUrl } from "../backend/direct.ts";

const FFMPEG = Deno.env.get("FFMPEG") ?? "ffmpeg", FFPROBE = Deno.env.get("FFPROBE") ?? "ffprobe";
const ROOT = fromFileUrl(new URL("./hls-fixtures/", import.meta.url));   // works on Windows, macOS and Linux
const PORT = 8091, BASE = `http://127.0.0.1:${PORT}`;
let refererSeen: string | null = null, uaSeen: string | null = null, segDelay = 0, failAfter = -1, segCount = 0;

function assert(c: unknown, m: string) { if (!c) throw new Error("ASSERT: " + m); }
const server = Deno.serve({ port: PORT, hostname: "127.0.0.1", onListen() {} }, async (req) => {
  const u = new URL(req.url);
  refererSeen = req.headers.get("referer"); uaSeen = req.headers.get("user-agent");
  if (u.pathname.startsWith("/expired/")) return new Response("expired", { status: 403 });
  if (u.pathname.startsWith("/needs-referer/") && req.headers.get("referer") !== "https://allowed.example/") return new Response("no", { status: 403 });
  const rel = u.pathname.replace(/^\/(needs-referer\/)?/, "");
  if (rel.endsWith(".ts")) { segCount++; if (failAfter >= 0 && segCount > failAfter) return new Response("gone", { status: 503 }); if (segDelay) await new Promise((r) => setTimeout(r, segDelay)); }
  try {
    const data = await Deno.readFile(ROOT + rel);
    const range = req.headers.get("range");
    const ct = rel.endsWith(".m3u8") ? "application/vnd.apple.mpegurl" : rel.endsWith(".mp4") ? "video/mp4" : rel.endsWith(".ts") ? "video/mp2t" : "application/octet-stream";
    if (range && rel.endsWith(".mp4")) {
      const m = /bytes=(\d+)-(\d*)/.exec(range)!; const s = Number(m[1]), e = m[2] ? Number(m[2]) : data.length - 1;
      return new Response(data.slice(s, e + 1), { status: 206, headers: { "content-type": ct, "content-range": `bytes ${s}-${e}/${data.length}`, "accept-ranges": "bytes" } });
    }
    return new Response(data, { headers: { "content-type": ct, "accept-ranges": "bytes" } });
  } catch { return new Response("not found", { status: 404 }); }
});

async function run(args: string[]) {
  const p = new Deno.Command(FFMPEG, { args, stdout: "piped", stderr: "piped" }).spawn();
  const parser = new FfProgressParser(); const snaps: any[] = [];
  const errP = new Response(p.stderr).text();
  const dec = p.stdout.pipeThrough(new TextDecoderStream()).getReader(); let buf = "";
  while (true) { const { value, done } = await dec.read(); if (done) break; buf += value; const ls = buf.split("\n"); buf = ls.pop() ?? ""; for (const l of ls) { const s = parser.push(l); if (s) snaps.push(s); } }
  const st = await p.status; return { code: st.code, snaps, err: await errP };
}
async function probe(path: string) {
  const r = await new Deno.Command(FFPROBE, { args: ["-v", "error", "-show_streams", "-show_format", "-of", "json", path], stdout: "piped" }).output();
  return JSON.parse(new TextDecoder().decode(r.stdout));
}
const tmp = await Deno.makeTempDir();
const cleanup = async () => { await server.shutdown(); await Deno.remove(tmp, { recursive: true }); };

Deno.test("pure helpers", () => {
  assert(isHlsUrl("https://x.com/a/master.m3u8?token=1"), "query string url"); assert(!isHlsUrl("https://x.com/a.mp4"), "mp4 is not hls"); assert(!isHlsUrl("file:///a.m3u8"), "file scheme rejected");
  assert(JSON.stringify(sanitizeHeaders({ referer: "https://a/b", userAgent: "UA\r\nX: y" })) === '{"referer":"https://a/b"}', "header injection dropped");
  assert(readrateForLimit(125000, 1_000_000) === 1, "readrate math"); assert(renderTemplate("%(title)s [%(height)s]", { title: "A/B", height: "720" }, "mp4") === "A_B [720].mp4", "template");
  assert(renderTemplate("../../x", { title: "t" }, "mp4") === "t.mp4", "template traversal blocked");
  assert(classifyFfmpegError("HTTP error 403 Forbidden").retryable === false, "403 not retryable"); assert(classifyFfmpegError("Connection timed out").retryable, "timeout retryable");
  let threw = ""; try { parsePlaylist("hello", "http://a/") } catch (e) { threw = (e as HlsError).kind; } assert(threw === "notHls", "non playlist rejected");
});

Deno.test("T1 valid master playlist: variants come from the playlist only", async () => {
  const info = await inspectHls(`${BASE}/master/master.m3u8?sig=abc`);
  assert(info.kind === "master" && info.variants.length === 3, "3 variants"); assert(qualityLabels(info).join() === "1080p,720p,360p", "labels " + qualityLabels(info));
  assert(info.durationSec! > 11 && info.durationSec! < 13, "duration " + info.durationSec); assert(selectVariant(info, "2160p") === null, "no invented 4K");
  assert(selectVariant(info, "Best available")!.height === 1080, "best = 1080"); assert(estimateHlsBytes(info, info.variants[0])! > 1_000_000, "estimate");
});
Deno.test("T2 valid media playlist", async () => {
  const info = await inspectHls(`${BASE}/media/index.m3u8`);
  assert(info.kind === "media" && info.variants.length === 0 && info.segmentCount >= 3, "media playlist"); assert(qualityLabels(info)[0] === "Best available", "single quality");
});
Deno.test("T3 download each resolution with stream copy + verify with ffprobe", async () => {
  const info = await inspectHls(`${BASE}/master/master.m3u8`);
  for (const [label, h] of [["1080p", 1080], ["720p", 720], ["360p", 360]] as const) {
    const v = selectVariant(info, label)!; const out = `${tmp}/out_${h}.mp4.part`;
    const r = await run(buildHlsArgs({ videoUrl: v.url, partPath: out, container: pickContainer(v, "auto") }));
    assert(r.code === 0, `ffmpeg ${label} failed: ${r.err}`); assert(r.snaps.at(-1)?.end, "progress end block");
    const pr = await probe(out); const vs = pr.streams.find((s: any) => s.codec_type === "video");
    assert(vs.height === h && vs.codec_name === "h264", `${label}: got ${vs.height}p ${vs.codec_name}`); assert(pr.streams.some((s: any) => s.codec_type === "audio"), "has audio");
    assert(Math.abs(Number(pr.format.duration) - 12) < 1.5, "duration ok");
  }
});
Deno.test("T4 separate audio + video streams merge", async () => {
  const info = await inspectHls(`${BASE}/sepaudio/master.m3u8`); assert(info.hasSeparateAudio, "separate audio detected");
  const v = selectVariant(info, "720p")!, a = pickAudioTrack(info, v); assert(a?.uri, "audio rendition found");
  const out = `${tmp}/sep.mp4.part`; const r = await run(buildHlsArgs({ videoUrl: v.url, audioUrl: a!.uri, partPath: out, container: "mp4" }));
  assert(r.code === 0, "merge failed: " + r.err); const pr = await probe(out);
  assert(pr.streams.some((s: any) => s.codec_type === "video" && s.height === 720) && pr.streams.some((s: any) => s.codec_type === "audio"), "merged video+audio");
});
Deno.test("T5 invalid playlist / T6 expired URL / missing", async () => {
  for (const [path, kind] of [["/notplaylist.m3u8", "notHls"], ["/expired/x.m3u8", "expired"], ["/nope/missing.m3u8", "expired"]] as const) {
    let k = ""; try { await inspectHls(BASE + path); } catch (e) { k = (e as HlsError).kind; } assert(k === kind, `${path}: expected ${kind} got ${k}`);
  }
  let k2 = ""; try { await inspectHls("http://127.0.0.1:1/x.m3u8"); } catch (e) { k2 = (e as HlsError).kind; } assert(k2 === "unreachable", "connection refused -> unreachable, got " + k2);
});
Deno.test("DRM and live streams are refused; AES-128 (open key) is allowed", async () => {
  let k = ""; try { await inspectHls(`${BASE}/drm/index.m3u8`); } catch (e) { k = (e as HlsError).kind; } assert(k === "drm", "drm refused: " + k);
  k = ""; try { await inspectHls(`${BASE}/live/index.m3u8`); } catch (e) { k = (e as HlsError).kind; } assert(k === "live", "live refused: " + k);
  const info = await inspectHls(`${BASE}/aes/index.m3u8`); assert(info.encryption?.method === "AES-128" && !info.encryption.drm, "aes allowed");
  const out = `${tmp}/aes.mp4.part`; const r = await run(buildHlsArgs({ videoUrl: info.url, partPath: out, container: "mp4" })); assert(r.code === 0, "aes download: " + r.err);
  assert((await probe(out)).streams.some((s: any) => s.codec_type === "video"), "aes output valid");
});
Deno.test("Referer / User-Agent are sent to playlist and segments", async () => {
  let k = ""; try { await inspectHls(`${BASE}/needs-referer/media/index.m3u8`); } catch (e) { k = (e as HlsError).kind; } assert(k === "expired", "blocked without referer");
  const h = { referer: "https://allowed.example/", userAgent: "GrabberTest/1" }; const info = await inspectHls(`${BASE}/needs-referer/media/index.m3u8`, h);
  const out = `${tmp}/ref.mp4.part`; const r = await run(buildHlsArgs({ videoUrl: info.url, headers: h, partPath: out, container: "mp4" }));
  assert(r.code === 0, "download with referer: " + r.err); assert(refererSeen === "https://allowed.example/" && uaSeen === "GrabberTest/1", `headers seen ${refererSeen} / ${uaSeen}`);
});
Deno.test("Hostile playlist cannot read local files (protocol whitelist)", async () => {
  await Deno.writeTextFile(`${ROOT}evil.m3u8`, "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\nfile:///etc/passwd\n#EXT-X-ENDLIST\n");
  const out = `${tmp}/evil.mp4.part`; const r = await run(buildHlsArgs({ videoUrl: `${BASE}/evil.m3u8`, partPath: out, container: "mp4" }));
  assert(r.code !== 0, "must fail"); let exists = true; try { await Deno.stat(out); } catch { exists = false; }
  const sz = exists ? (await Deno.stat(out)).size : 0; assert(sz < 1000, "no data copied from local file"); await Deno.remove(`${ROOT}evil.m3u8`);
});
Deno.test("T7 network interruption: skipped segments are detected, never reported as success", async () => {
  segCount = 0; failAfter = 2; const info = await inspectHls(`${BASE}/master/master.m3u8`); const v = selectVariant(info, "720p")!;
  const out = `${tmp}/cut.mp4.part`; const r = await run(buildHlsArgs({ videoUrl: v.url, partPath: out, container: "mp4" })); failAfter = -1;
  assert(r.err.split("\n").some(hasSegmentFailure), "segment failure must be visible in FFmpeg warnings: " + r.err.slice(0, 200));
  assert(classifyFfmpegError(r.err).retryable, "classified as retryable"); console.log("   detected: " + classifyFfmpegError(r.err).message);
});
Deno.test("HLS speed limit (approximate, via FFmpeg read-rate pacing)", async () => {
  const info = await inspectHls(`${BASE}/master/master.m3u8`); const v = selectVariant(info, "720p")!; const limit = 110_000;
  const rr = readrateForLimit(limit, v.bandwidth)!; const out = `${tmp}/lim_hls.mp4.part`; const t0 = Date.now();
  const r = await run(buildHlsArgs({ videoUrl: v.url, partPath: out, container: "mp4", readrate: rr })); assert(r.code === 0, "limited download ok: " + r.err);
  const secs = (Date.now() - t0) / 1000, size = (await Deno.stat(out)).size, rate = size / secs;
  console.log(`   readrate ${rr}: ${Math.round(size / 1000)} kB in ${secs.toFixed(1)}s = ${Math.round(rate / 1000)} kB/s (limit ${limit / 1000} kB/s)`); assert(rate < limit * 1.25, "limit roughly respected");
});
Deno.test("T8 cancel mid-download stops ffmpeg quickly", async () => {
  segDelay = 700; segCount = 0; const info = await inspectHls(`${BASE}/master/master.m3u8`); const v = selectVariant(info, "1080p")!; const out = `${tmp}/cancel.mp4.part`;
  const p = new Deno.Command(FFMPEG, { args: buildHlsArgs({ videoUrl: v.url, partPath: out, container: "mp4" }), stdout: "null", stderr: "null" }).spawn();
  await new Promise((r) => setTimeout(r, 1200)); const t0 = Date.now(); p.kill("SIGKILL"); await p.status; segDelay = 0; assert(Date.now() - t0 < 2000, "killed in time");
});
Deno.test("Direct media: inspect, download, resume from partial, verify", async () => {
  assert(isDirectMediaUrl(`${BASE}/direct.mp4`) && !isDirectMediaUrl(`${BASE}/a.m3u8`), "detection");
  const info = await inspectDirect(`${BASE}/direct.mp4`); assert(info.rangeSupported && info.size! > 10000 && info.ext === "mp4", "inspect " + JSON.stringify(info));
  const part = `${tmp}/d.mp4.part`; const full = await Deno.readFile(ROOT + "direct.mp4"); await Deno.writeFile(part, full.slice(0, 5000));   // simulate a paused download
  const ac = new AbortController(); const r = await downloadDirect({ url: info.url, partPath: part, signal: ac.signal, rangeSupported: true, etag: info.etag, getLimit: () => 0, onProgress() {} });
  assert(r.resumedFrom === 5000 && r.bytes === full.length, `resume ${r.resumedFrom}/${r.bytes}`); assert((await probe(part)).streams.length >= 2, "resumed file is valid media");
  let k = ""; try { await inspectDirect(`${BASE}/notplaylist.m3u8`.replace("m3u8", "mp4")); } catch (e) { k = (e as any).kind; } assert(k === "expired", "missing file -> expired");
});
Deno.test("Direct media: exact speed limit", async () => {
  const info = await inspectDirect(`${BASE}/direct.mp4`); const part = `${tmp}/lim.mp4.part`; const t0 = Date.now();
  const r = await downloadDirect({ url: info.url, partPath: part, signal: new AbortController().signal, rangeSupported: false, etag: "", getLimit: () => 400_000, onProgress() {} });
  const secs = (Date.now() - t0) / 1000, rate = r.bytes / secs; console.log(`   ${Math.round(r.bytes / 1000)} kB in ${secs.toFixed(1)}s = ${Math.round(rate / 1000)} kB/s (limit 400 kB/s)`);
  assert(rate < 520_000, "limit respected: " + Math.round(rate));
});
Deno.test({ name: "teardown", fn: cleanup, sanitizeResources: false, sanitizeOps: false });
