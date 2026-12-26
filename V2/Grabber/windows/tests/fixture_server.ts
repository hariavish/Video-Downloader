import { fromFileUrl } from "jsr:@std/path@1.1.6";
// Tiny static server with Range support for the HLS/direct fixtures.  deno run -A tests/fixture_server.ts [port]
// /slow/... adds a delay to every .ts segment; /expired/... always answers 403.
const root = fromFileUrl(new URL("./hls-fixtures/", import.meta.url)), port = Number(Deno.args[0] ?? 8094);
Deno.serve({ port, hostname: "127.0.0.1", onListen() {} }, async (req) => {
  const u = new URL(req.url); let rel = u.pathname.replace(/^\//, "");
  if (rel.startsWith("expired/")) return new Response("expired", { status: 403 });
  if (rel.startsWith("slow/")) { rel = rel.slice(5); if (rel.endsWith(".ts")) await new Promise((r) => setTimeout(r, 700)); }
  try {
    const data = await Deno.readFile(root + rel), range = req.headers.get("range");
    const ct = rel.endsWith(".m3u8") ? "application/vnd.apple.mpegurl" : rel.endsWith(".mp4") ? "video/mp4" : rel.endsWith(".ts") ? "video/mp2t" : "application/octet-stream";
    if (req.method === "HEAD") return new Response(null, { headers: { "content-type": ct, "content-length": String(data.length), "accept-ranges": "bytes" } });
    if (range) { const m = /bytes=(\d+)-(\d*)/.exec(range)!, s = Number(m[1]), e = m[2] ? Number(m[2]) : data.length - 1; return new Response(data.slice(s, e + 1), { status: 206, headers: { "content-type": ct, "content-range": `bytes ${s}-${e}/${data.length}`, "accept-ranges": "bytes" } }); }
    return new Response(data, { headers: { "content-type": ct, "accept-ranges": "bytes" } });
  } catch { return new Response("not found", { status: 404 }); }
});
