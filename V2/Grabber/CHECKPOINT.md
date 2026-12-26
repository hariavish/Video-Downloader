# Grabber 2.0: checkpoint

Last updated: this file was rewritten after an independent audit. Every claim below is marked **Verified**, **Unverified** or **Not implemented**.
"Verified" means it was run in a Linux test environment (real backend, real FFmpeg/FFprobe, synthetic streams). It does **not** mean it was run on Windows or macOS.

## Paths
| What | Path |
|---|---|
| Current Windows project | `C:\Users\haria\Documents\My Apps\Video Downloader\V2.0\Fixed\Grabber\windows` |
| Current Mac scripts | `C:\Users\haria\Documents\My Apps\Video Downloader\V2.0\Fixed\Mac` |
| Older Antigravity workspace (superseded) | `C:\Users\haria\.gemini\antigravity\scratch\Grabber\windows` (its `server.ts` is older: 71.8 KB vs 75.5 KB) |
| Original test script (was outside the project) | `C:\Users\haria\.gemini\antigravity\brain\87f08bb6-...\scratch\test_backend.ts`, now copied to `windows/tests/test_backend.ts` |

`test_backend.ts` was never inside the project folder. It lived in Antigravity's scratch area and imported `file:///C:/Users/haria/.gemini/...` absolute paths, which is why it looked "missing". It now lives in `windows/tests/` with relative imports.

## Architecture
```
windows/
  server.ts              Deno backend + native window (WebView); routes, job manager, queues, scheduler, tray
  backend/
    constants.ts types.ts storage.ts media.ts cookies.ts spotify.ts   (existing)
    hls.ts               NEW  Direct HLS engine: playlist parsing, inspection, safe FFmpeg arguments, progress
    direct.ts            NEW  Direct Media engine: HTTP download with Range resume + live speed limit
    runners.ts           NEW  glue: runs HLS/Direct jobs inside the existing job manager
  src/                   React UI (built into index.html by build.mjs)
  tests/                 test_backend.ts, test_hls.ts, fixture_server.ts, make_hls_fixtures.sh, e2e_engines.py, api_security.py
```
Three download engines share one `Job` type, queues, priorities, history, notifications and settings:
1. **yt-dlp** (default): websites supported by yt-dlp.
2. **Direct HLS**: links that end in `.m3u8` (FFmpeg stream copy).
3. **Direct Media**: links to a plain `.mp4/.mkv/.webm/.mp3/...` file.
The engine is chosen from the link (`createJob`); yt-dlp is not used for links the other engines can handle better.

## Changes in this update
**Security / correctness fixes** (each has a test in `tests/api_security.py`):
- `/api/jobs` validates input: must be an array of real http(s)/Spotify links; yt-dlp now gets `--` before the URL so a link can never be read as an option.
- Unreadable links show yt-dlp's real message instead of `TypeError ... 'entries'`.
- Media preview streams in 256 KB chunks (it used to load the whole requested range into memory); suffix ranges (`bytes=-N`) work; bad ranges answer 416.
- Allowed-folder check is exact (`Grabber` no longer also allows `Grabber-other`).
- `/api/open` and `/api/library/scan` are limited to the download folders; executable file types cannot be opened.
- Settings are validated and clamped (speed mode, retries, timeout, parallel, ...).
- JSR imports are pinned (`@std/path@1.1.6`, `@webview/webview@0.9.0`, same as `deno.lock`).
- Windows FFmpeg is pinned to **FFmpeg 9.1 essentials** with SHA-256 verification (same file and hash as the verified PowerShell script). An existing unpinned FFmpeg is replaced once; if the download fails the old FFmpeg is kept.
- Free-disk-space works on Windows, macOS and Linux (`df -Pk`, nearest existing folder, drive letter validated); UI says "Not available" instead of "Checking..." forever.
- Temp-file cleanup only deletes files of the job being cleaned (`<stem>.` prefix + temp suffix) and skips files owned by other unfinished jobs.
- Installer removes Version 1 leftovers (`VideoDownloader.exe`, old shortcuts) when upgrading.

**New: Direct HLS + Direct Media engines**: see below.

## Direct HLS engine
- Detects `.m3u8` links (query strings allowed), master vs media playlists, resolutions, codecs, separate audio renditions, VOD vs live, encryption.
- Quality choices come only from the playlist (e.g. `1080p, 720p, 360p`). Nothing is invented; a missing quality is an error, never a silent downgrade.
- FFmpeg is started directly with an argument list (no shell, no PowerShell). Stream copy (`-c copy`) into `.part`, renamed after verification.
- Safety: `-protocol_whitelist http,https,tcp,tls,crypto` (a playlist cannot read local files); only http(s) links; Referer / User-Agent values are validated (no line breaks).
- DRM (SAMPLE-AES, FairPlay/Widevine/PlayReady key formats) and live streams are refused with a clear message. Standard AES-128 with an openly available key is allowed (FFmpeg decrypts it).
- FFmpeg silently skips segments it cannot download and still exits with success; Grabber watches for `Failed to open segment` and also checks the output with FFprobe (resolution, streams, duration >= 95%).
- Progress from `-progress pipe:1`: percent and ETA only when the duration is known; speed from a rolling window; bytes written. Total size is an estimate (bitrate x duration) until the file is finished.
- Pause: **not supported** (FFmpeg cannot resume a partial stream copy). The Pause button is hidden for running HLS jobs and the API explains why. Queued HLS jobs can be paused. Cancel and Retry work.
- Speed limit: **approximate**, using FFmpeg read-rate pacing relative to the stream bitrate (measured 106 kB/s for a 110 kB/s limit). It cannot change while a job runs (it applies when the job starts). It is not enforced for plain media playlists that declare no bitrate.

## Direct Media engine
- HEAD/Range inspection, native streaming download, **real pause/resume** (HTTP Range + `If-Range`), exact speed limit re-read continuously (changes apply immediately), FFprobe verification.

## Verification results (Linux test environment)
| Check | Result |
|---|---|
| Frontend build (`npm run build`) | Verified: OK |
| `deno check` (server, all backend files, tests) | Verified: 0 errors |
| `deno lint` (without style-only rules) | Verified: 0 problems |
| `tests/test_backend.ts` (7 suites) | Verified: 7/7 pass |
| `tests/test_hls.ts` (HLS + direct engines, 15 tests) | Verified: 15/15 pass |
| `tests/e2e_engines.py` (through the real HTTP API, 26 checks) | Verified: 26/26 pass |
| `tests/api_security.py` (validation + security, 21 checks) | Verified: 21/21 pass |
| UI smoke test (12 views, 8 settings tabs, 24 themes, onboarding, Add Link) | Verified: 0 JavaScript errors |

### HLS test matrix (synthetic streams made with FFmpeg)
| Test | Result |
|---|---|
| Valid master playlist, 3 resolutions | Passed |
| Valid media playlist | Passed |
| 1080p / 720p / 360p each downloaded and checked with FFprobe | Passed |
| Separate audio + video merged | Passed |
| Invalid playlist, expired URL (403), missing URL (404), refused connection | Passed (clear errors) |
| DRM-marked playlist, live playlist | Passed (refused) |
| AES-128 stream with open key | Passed |
| Referer / User-Agent sent to playlist and segments | Passed |
| Hostile playlist pointing at a local file | Passed (blocked) |
| Network interruption (segments vanish) | Passed (detected, never reported as success) |
| Cancel mid-download | Passed (job removed, only its `.part` deleted) |
| Missing FFmpeg | Passed (clear error) |
| Unavailable quality (2160p) | Passed (error listing available qualities) |
| Direct file: resume from partial, byte-identical result | Passed |
| Direct file: exact speed limit (400 kB/s target, measured within limit) | Passed |

## NOT verified (needs Windows, macOS, or real websites)
- Real yt-dlp downloads: 1080p, 4K/8K, codecs, MP3, playlists, thumbnail embedding (incl. WebM), pause/resume and speed changes of yt-dlp jobs.
- Browser cookies (Chrome database lock), Spotify (needs credentials and network), lyrics.
- Windows tray / background mode, launch at startup, notifications, `Grabber.exe`, the installer, SmartScreen behaviour.
- Everything on macOS (`build_mac.sh`, the app, the `.dmg`).
- Pinned FFmpeg on a fresh Windows install (hash was verified by downloading the file; the install path itself was not run on Windows).
- Interface styles and animation settings visually; context menus; clipboard/drag-and-drop inside the WebView.

## Known limitations / open items
- macOS and Linux FFmpeg still come from "latest" channels (no verified fixed URL + checksum available).
- `deno compile` does not embed Windows version metadata (File properties show no version).
- Live HLS recording is not supported.
- HLS speed limit is approximate and applies at job start.

## How to run the checks
```
cd windows
npm install && npm run build
deno check server.ts
deno run -A tests/test_backend.ts
bash tests/make_hls_fixtures.sh "<path to ffmpeg>"        # creates tests/hls-fixtures (needs bash: Git Bash or WSL on Windows)
FFMPEG=<ffmpeg> FFPROBE=<ffprobe> deno test -A tests/test_hls.ts
# end-to-end (two terminals):
deno run -A tests/fixture_server.ts 8094
deno run -A server.ts --server
python tests/e2e_engines.py <save folder> <ffprobe>
python tests/api_security.py <save folder>
```
