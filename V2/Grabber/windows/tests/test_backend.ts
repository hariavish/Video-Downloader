import {
  bytesPerSecToLimitString,
  canonicalizeUrl,
  effectiveFormatHeight,
  estimateBytes,
  heightToLabel,
  limitStringToBytesPerSec,
  parseProgress,
  qualityToHeight,
  ytdlpArgs,
} from "../backend/media.ts";
import { classifyCookieError } from "../backend/cookies.ts";
import { parseSpotifyUrl } from "../backend/spotify.ts";

function assert(cond: unknown, msg: string) {
  if (!cond) throw new Error(`ASSERTION FAILED: ${msg}`);
}

// 1. Resolution mapping (must NEVER map 8K to 4K!)
assert(qualityToHeight("8K") === 4320, "8K height must be 4320");
assert(qualityToHeight("4K") === 2160, "4K height must be 2160");
assert(qualityToHeight("1440p") === 1440, "1440p height must be 1440");
assert(qualityToHeight("Best") === Infinity, "Best height must be Infinity");
assert(heightToLabel(4320) === "8K", "4320 label must be 8K");
assert(heightToLabel(2160) === "4K", "2160 label must be 4K");
assert(effectiveFormatHeight({ width: 2160, height: 3840 }) === 2160, "Portrait 4K tier must be 2160");
assert(effectiveFormatHeight({ width: 3840, height: 1600 }) === 2160, "Ultrawide 4K tier must be 2160");

// 2. 4K / 8K format selection must NOT let [vcodec^=avc] block 4K/8K VP9/AV1!
const mockJob4K: any = {
  id: "j1",
  url: "https://www.youtube.com/watch?v=abc12345678",
  title: "4K Test",
  vformat: "mp4",
  aformat: "aac",
  quality: "4K",
  abitrate: "high",
  dir: "C:\\Videos",
  folder: "",
};
const args4K = ytdlpArgs(mockJob4K, { tmpl: "%(title)s.%(ext)s", dupes: "skip", thumbs: true, meta: true, vcodecPref: "auto" }, "");
const fIdx = args4K.indexOf("-f");
const sIdx = args4K.indexOf("-S");
assert(fIdx >= 0 && !args4K[fIdx + 1].includes("vcodec^=avc"), "4K selector must not filter out non-AVC streams");
assert(sIdx >= 0 && args4K[sIdx + 1].startsWith("res:2160,"), "4K sort must rank res:2160 first");
assert(args4K.includes("--embed-thumbnail"), "MP4 should embed thumbnail");

// WebM thumbnail fallback to sidecar
const mockJobWebm: any = { ...mockJob4K, vformat: "webm", aformat: "opus" };
const argsWebm = ytdlpArgs(mockJobWebm, { tmpl: "%(title)s.%(ext)s", dupes: "skip", thumbs: true, meta: true }, "");
assert(!argsWebm.includes("--embed-thumbnail") && argsWebm.includes("--write-thumbnail"), "WebM must use sidecar thumbnail");

// 3. File-size estimation: 4K MP4 must pick 2160p VP9 stream (~300MB) over 1080p AVC (~100MB)!
const mockInfo = {
  duration: 100,
  formats: [
    { width: 1920, height: 1080, vcodec: "avc1.640028", acodec: "none", ext: "mp4", filesize: 100_000_000, tbr: 8000 },
    { width: 3840, height: 2160, vcodec: "vp9", acodec: "none", ext: "webm", filesize: 300_000_000, tbr: 24000 },
    { width: 7680, height: 4320, vcodec: "av01.0.16M.08", acodec: "none", ext: "mp4", filesize: 600_000_000, tbr: 48000 },
    { vcodec: "none", acodec: "mp4a.40.2", ext: "m4a", filesize: 5_000_000, abr: 128 },
  ],
};
const est4K = estimateBytes(mockInfo, { vformat: "mp4", aformat: "aac", quality: "4K" });
assert(est4K.bytes === 305_000_000 && est4K.resolution === "4K" && est4K.precision === "exact", `Expected 4K exact 305MB, got ${JSON.stringify(est4K)}`);

const est8K = estimateBytes(mockInfo, { vformat: "mp4", aformat: "aac", quality: "8K" });
assert(est8K.bytes === 605_000_000 && est8K.resolution === "8K", `Expected 8K exact 605MB, got ${JSON.stringify(est8K)}`);

const estAudio = estimateBytes(mockInfo, { vformat: "none", aformat: "mp3", abitrate: "high" });
assert(estAudio.precision === "bitrate" && estAudio.minBytes! < estAudio.bytes! && estAudio.maxBytes! > estAudio.bytes!, "Audio estimate must provide range");

// 4. URL canonicalization & combined playlist detection
const c1 = canonicalizeUrl("https://youtu.be/dQw4w9WgXcQ?si=tracking123");
assert(c1.videoId === "dQw4w9WgXcQ" && c1.canonicalUrl === "https://www.youtube.com/watch?v=dQw4w9WgXcQ", "youtu.be canonicalization");

const c2 = canonicalizeUrl("https://www.youtube.com/watch?v=abc123&list=PLxyz999&index=3");
assert(c2.isCombinedVideoPlaylist && c2.playlistId === "PLxyz999" && c2.videoId === "abc123", "Combined video+playlist detection");

// 5. Speed limiter & progress parsing
const bps = limitStringToBytesPerSec("2M");
assert(bps === 2 * 1024 * 1024, "2M limit conversion");
assert(bytesPerSecToLimitString(bps / 2) === "1M", "Dividing 2M across 2 jobs -> 1M");

const prog = parseProgress("[download]  45.3% of ~ 120.4MiB at  3.20MiB/s ETA 00:23");
assert(prog && prog.percent === 45.3 && prog.speedBytes > 3_000_000 && prog.totalBytes > 120_000_000, "Progress parser");

// 6. Chrome cookie error classification
const cookieHint = classifyCookieError("ERROR: Could not copy Chrome cookie database", "chrome");
assert(cookieHint && cookieHint.includes("cookies.txt"), "Chrome cookie lock hint must guide user");

// 7. Spotify URL parser
const sp = parseSpotifyUrl("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=123");
assert(sp && sp.kind === "playlist" && sp.id === "37i9dQZF1DXcBWIGoYBM5M", "Spotify playlist parse");

console.log("ALL BACKEND UNIT TESTS PASSED (7/7 suites)");
