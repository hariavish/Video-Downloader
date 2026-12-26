# Grabber V3 (`3.0.0`)

A lightweight, reliable Windows 10/11 desktop video and audio downloader built with **Tauri 2**, **Rust**, **React**, **TypeScript**, and **SQLite** (WAL mode), powered by **yt-dlp**, **FFmpeg / FFprobe**, and direct HTTP/HLS engines.

Rust owns the authoritative task state machine, scheduler, queue persistence, Win32 Job Object process trees, and recovery logic; React is strictly the presentation layer over typed Tauri IPC commands and events.

---

## Key Features

### Simple Mode (Default)
- **Home**: Paste or drag-and-drop single URLs, multiple video URLs, or playlist links directly from a browser (`Ctrl+V` or **Paste** begins link checking immediately).
- **Rich Preparation & Playlist Controls**: Per-item thumbnail, duration, resolution options (`144p` to `4320p / 8K` when provided by source, plus `Best available`), container (`MP4`, `MKV`, `WEBM`, `M4A`, `MP3`, `OPUS`, `FLAC`, `WAV`), subtitles toggle, save folder picker, and file-size estimates.
- **Automatic Per-Video Quality Fallback**: Global preferred quality selects the highest available resolution up to your preference for every video independently without failing the whole batch.
- **Downloads Queue**: Virtualized queue (tested responsive at 500+ items), playlist grouping, Pause / Resume / Cancel / Retry, bulk selection, drag-and-drop reordering, Move to Top / Bottom, queue priority, and per-task scheduling.
- **History & Recently Removed**: Search and filter completed or failed downloads, **Open file**, **Show in folder**, **Download again** (creates a new task without altering the original history record), and **30-day Recently Removed** recovery.

### Playlist & Queue Cleanup
- **Keep First Video Only**: Retains the lowest original `playlist_index` entry of each playlist group while preserving standalone downloads and completed media files, with full transactional preview and manual overrides.
- **Remove Duplicates**: Detects duplicates across website media keys, canonicalized URLs, and direct URLs (distinguishing Video vs Audio and different output formats), protecting Completed, Downloading, Processing, Retrying, and Paused items by default.
- **Persistent Undo (`Ctrl+Z`) & 30-Day Recovery**: Queue removals are atomic SQLite transactions that preserve original queue positions, playlist associations, and isolated temporary partial files across restarts for 30 days. Completed media files are never deleted by queue cleanup.

### Advanced Mode & Tools
Toggle **Advanced mode** in **Settings** (switching back to Simple Mode preserves all advanced settings and active downloads):
- **Engine & Concurrency**: Simultaneous download limits (`1–6`), link-check concurrency (`1–4`), global download speed limit (`yt-dlp --limit-rate` and HTTP throttling), retry limits, and retry backoff delay.
- **Templates & Shutdown-When-Done**: Custom output templates (`{title}`, `{uploader}`, `{playlist}`, `{playlist_index}`, `{quality}`, `{ext}`, `{id}`), subtitle/metadata/thumbnail/chapter embedding, font scale (`Normal` / `Large`), high contrast, close confirmation, and cancellable 10-second **Shutdown Grabber when done** countdown (closes Grabber only, never Windows).
- **Network & Auth**: HTTP / HTTPS / SOCKS4 / SOCKS5 proxy configuration (proxy passwords stored in Windows Credential Manager, never plaintext SQLite), connection test, browser cookie import, or validated Netscape `cookies.txt` import stored with restrictive user/SYSTEM Windows DACLs and symlink/reparse checks.
- **Scheduling Window**: Daily/overnight recurring download schedule window (with optional auto-pause outside window) and per-task scheduled start times.
- **FFmpeg Media Converter**: Local video/audio conversion (`MP3`, `M4A`, `FLAC`, `OPUS`, `WAV`, lossless remux to `MP4`/`MKV`, resize `1080p`/`720p`, thumbnail/subtitle extraction) with collision-safe output paths and FFprobe verification.
- **Backup, Diagnostics & Tools**: WAL-safe SQLite online backups, database integrity checks, staged validated backup restore on restart, Settings JSON import/export, SHA-256 manifest-verified `yt-dlp` updates + rollback, redacted diagnostic log viewer & JSON export, and optional read-only **Grabber V2 data importer**.

---

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl + V` | Paste link(s) on Home and start checking automatically |
| `Enter` | Submit link(s) in the URL box |
| `Ctrl + N` | Switch to Home and focus URL input |
| `Ctrl + Z` | Undo last queue removal batch (even after restart) |
| `Ctrl + F` | Focus search box in Downloads or History |
| `Ctrl + A` | Select all items in active list (outside text fields) |
| `Delete` | Remove selected queue entries (recoverable 30 days) |
| `Space` | Pause or resume the selected active/paused download |
| `Escape` | Close dialogs or clear current list selection |

---

## Installation & Windows Integration

- **Installer**: `Grabber-Setup-3.0.0.exe` (Inno Setup 6, per-user `PrivilegesRequired=lowest`, upgrade-safe, preserves downloaded media and SQLite data).
- **WebView2 Requirement**: Grabber V3 requires Microsoft Edge WebView2 Runtime on Windows 10/11. The installer checks for WebView2 (`NeedsWebView2`), runs a local `MicrosoftEdgeWebView2Setup.exe` bootstrapper if staged alongside the installer, or offers an offline confirmation checkbox (`Continue offline installation`) so clean machines are never silently broken.
- **System Tray & Startup**: Optional minimize/close-to-tray behavior and `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\GrabberV3` startup entry (`--minimized`), automatically removed on uninstall.

---

## Troubleshooting & Known Limitations

- **Active HLS stream-copy pause**: Pausing mid-stream is disabled for active FFmpeg HLS copy jobs (`EngineKind::Hls`) to prevent corrupted stream state; **Cancel** and **Retry** remain available.
- **Scheduled downloads & Sleep**: Recurring schedule windows and per-task scheduled start times operate while Grabber is running (either open or minimized to the system tray); Grabber does not register Windows Wake Timers to power on a sleeping PC.
- **DRM & Site Access**: Grabber respects access boundaries and never bypasses DRM or paywalls. Age-gated or login-required public pages supported by `yt-dlp` require valid browser or Netscape cookie configuration in Advanced Settings.
- **Missing Tools on Startup**: If `yt-dlp` or `FFmpeg/FFprobe` are missing or corrupted, Grabber still opens cleanly and provides repair/download prompts verified via SHA-256 before use.
- **Data Safety & Uninstallation**: Uninstalling removes only program binaries, shortcuts, and Grabber's Windows Startup entry; downloaded media files and user SQLite databases remain intact.

---

## Development, Testing & Release Build

```powershell
# Run frontend unit/contract tests + Rust tests + strict Clippy (-D warnings)
.\build.ps1 -Mode test

# Run frontend audit & IPC/event/version contract tests only
npm test

# Build standalone release binary (src-tauri\target\release\grabber-v3.exe)
# and Inno Setup installer (installer\Output\Grabber-Setup-3.0.0.exe)
.\build.ps1 -Mode release
```
