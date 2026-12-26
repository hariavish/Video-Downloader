<div align="center">

<img src="V3/assets/grabber-logo.png" alt="Grabber V3 Logo" width="128" />

# Grabber V3

**A calm, fast, resilient desktop video & audio downloader for Windows and macOS.**  
Paste or drag a link, pick Video or Audio, choose up to **4K / 8K** quality, and let Grabber handle extraction, merging, retries, and crash-safe recovery locally on your computer.

[![Version](https://img.shields.io/badge/version-3.0.0-3451C7?style=for-the-badge)](V3/README.md)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20macOS%2012%2B-181B21?style=for-the-badge)](#build--run)
[![Stack](https://img.shields.io/badge/built%20with-Tauri%202%20%2B%20Rust%20%2B%20React-0E6B64?style=for-the-badge)](#architecture)
[![Database](https://img.shields.io/badge/database-SQLite%20WAL-7A3996?style=for-the-badge)](#reliability--data-safety)
[![Engines](https://img.shields.io/badge/engines-yt--dlp%20%C2%B7%20FFmpeg%20%C2%B7%20HTTP%20%C2%B7%20HLS-B3261E?style=for-the-badge)](#engines--quality)

[Highlights](#-highlights) · [Screenshots](#-screenshots) · [Simple vs Advanced](#-simple--advanced-modes) · [Engines & Quality](#-engines--quality) · [Architecture](#-architecture) · [Build & Run](#-build--run) · [Versions](#-repository-structure)

<br/>

<img src="V3/assets/home-dark.png" alt="Grabber V3 Home — Dark Theme" width="880" />

</div>

---

## ✨ Highlights

| Feature | What Grabber V3 Does |
| :--- | :--- |
| 🎯 **Effortless Capture** | Paste links (`Ctrl+V` / `⌘+V`), click **Paste**, or **drag & drop URLs directly from your browser** into Grabber to inspect them immediately. |
| 🎞️ **True 144p → 8K Quality** | Dynamically lists real formats from `144p` up to `2160p (4K)` and `4320p (8K)` with per-format size estimates (`MP4`, `MKV`, `WEBM`, `M4A`, `MP3`, `OPUS`, `FLAC`, `WAV`). |
| 🧠 **Smart Per-Video Fallback** | Set a global preferred max resolution (e.g. `4K`) on a mixed batch — 4K videos stay 4K while 1080p-only videos automatically fall back to `1080p` without failing the batch. |
| 📋 **Editable Playlists** | Expands playlists into individual preparation cards so you can cherry-pick videos, override per-video quality/format/subtitles/folder, and apply bulk actions before queuing. |
| 🧹 **Keep First & Deduplicate** | **Keep First Video Only** retains the lowest original playlist index per group; **Remove Duplicates** smartly distinguishes Audio vs Video and protects completed/active/paused tasks — both with live transactional preview. |
| ↩️ **Undo & 30-Day Recovery** | Instant **Undo (`Ctrl+Z` / `⌘+Z`)** plus **Recently Removed** 30-day recovery preserves queue positions, playlist groups, and partial files safely across restarts. Never deletes completed media. |
| 🔒 **Security-First Core** | URL scheme & option-injection guards (`--`), DACL / `0600` cookie protection, **Windows Credential Manager** / **macOS Keychain** proxy secrets, and automatic secret redaction in logs & diagnostic bundles. |
| ⚡ **Engineered in Rust** | Authoritative 12-state machine, SQLite WAL online backups & corruption recovery, Win32 Job Objects / POSIX `killpg` process-tree cleanup, virtualized 500+ item queue, and zero localhost HTTP servers. |
| 🎨 **Calm Personalization** | **Light**, **Dark**, or **Match System** themes · **Blue**, **Teal**, **Plum**, and **Graphite** accents · Compact/Comfortable rows · Large text, High Contrast & Reduced Motion support. |

---

## 🖼️ Screenshots

<table>
  <tr>
    <td width="50%" align="center">
      <img src="V3/assets/home-light.png" alt="Grabber V3 Light Theme" />
      <br/><sub><b>Light Mode</b> — Uncluttered Simple Mode default with system/light/dark themes and 4 accent palettes</sub>
    </td>
    <td width="50%" align="center">
      <img src="V3/assets/batch-prep-light.png" alt="Multi-Video Batch Preparation with Automatic 4K Fallback" />
      <br/><sub><b>Multi-Video Preparation</b> — Concurrent independent analysis, live size totals & automatic per-video fallback</sub>
    </td>
  </tr>
  <tr>
    <td colspan="2" align="center">
      <img src="V3/assets/playlist-prep-light.png" alt="Editable Playlist Preparation Cards" width="84%" />
      <br/><sub><b>Editable Playlist Entries</b> — Select individual videos, customize formats/subtitles/subfolders, and merge multiple playlists cleanly</sub>
    </td>
  </tr>
</table>

---

## 🧭 Simple & Advanced Modes

Grabber opens in **Simple Mode** by default so anyone can paste a link and download immediately. Toggle **Advanced mode** anytime in **Settings** — switching back to Simple Mode never resets advanced configuration or interrupts downloads.

<details>
<summary><b>Compare Simple Mode vs Advanced Mode controls</b></summary>

| Area | Simple Mode (Default) | Advanced Mode |
| :--- | :--- | :--- |
| **Destinations** | **Home · Downloads · History · Settings** | Same 4 calm destinations, zero clutter |
| **Media & Formats** | Video / Audio toggle, Best to 8K presets, MP4/MKV/WEBM/M4A/MP3/OPUS/FLAC/WAV, subtitles | Codec details table, custom format expressions (`bv*+ba/b`), audio bitrate, merge container, embed metadata/thumbnails/chapters |
| **Queue & Cleanup** | Pause, Resume, Cancel, Retry, drag reorder, Keep First Video Only, Remove Duplicates, Ctrl+Z Undo | Concurrent downloads (1–6), check workers (1–4), per-task scheduling, daily/overnight schedule windows (`23:00–06:00`), cancellable **Shutdown Grabber when done** |
| **Network & Auth** | Standard safe timeouts and automatic tool bootstrap | HTTP/HTTPS/SOCKS4/SOCKS5 proxy, encrypted Keychain/Credential Manager auth, connection tester, browser & Netscape `cookies.txt` import, global speed limit |
| **Tools & Recovery** | Open file, Show in folder/Finder, Download Again, 30-day Recently Removed restore | FFmpeg local Media Converter presets, SQLite WAL-safe Backup & staged Restore, Integrity check, Settings JSON import/export, SHA-256 `yt-dlp` updater + rollback, redacted Diagnostic bundle export, Read-only V2 Importer |

</details>

---

## ⚙️ Engines & Quality

Grabber V3 routes links transparently across three isolated engines managed inside Rust:

1. **`yt-dlp` Engine** — Extracts metadata, playlists, subtitles, and streams from supported sites using `--` argument isolation, SHA-256-verified tool updates + rollback, and FFmpeg merging for high-resolution 1440p/2160p/4320p downloads.
2. **Direct HTTP Engine** — Byte-range resumption with `ETag` / `Last-Modified` / `Content-Range` consistency checks, HTML/JSON error-page rejection, and real throughput speed limiting.
3. **Direct HLS (`.m3u8`) Engine** — Parses master/media playlists, classifies live & DRM-protected streams honestly, enforces FFmpeg `-protocol_whitelist`, and verifies final outputs with **FFprobe** / container header checks before atomic promotion.

---

## 🏗️ Architecture

```text
┌────────────────────────────── Grabber V3 (Desktop) ──────────────────────────────┐
│  React 18 + TypeScript UI (Vite · Radix UI · Lucide · TanStack Virtual)          │
│     │  Presentation-only layer · Bundled offline assets · Zero localhost server  │
│     ▼  Typed Tauri 2 IPC Commands & Throttled Events (<= 2 updates/sec/item)      │
│  Rust Core (Authoritative Owner)                                                 │
│     ├── Task State Machine · Fair Scheduler · Watchdog · Retry & Undo Engine     │
│     ├── Windows: Win32 Job Objects · Credential Manager + DACL · Tray & Startup  │
│     ├── macOS: POSIX Process Groups (killpg) · Keychain · Menu Bar & LaunchAgent │
│     ├── SQLite WAL Database · Online Backups · Staged Verified Restore           │
│     └── Isolated Engines: yt-dlp · FFmpeg/FFprobe · Direct HTTP · Direct HLS     │
└──────────────────────────────────────────────────────────────────────────────────┘
```

### Reliability & Data Safety

- **No half-written final files**: Every task downloads inside a unique UUID temporary directory and only moves to your save folder after FFprobe / container signature validation passes.
- **Process-tree cleanup**: Cancelling, pausing, timing out, or closing Grabber terminates child `yt-dlp` and `ffmpeg` trees atomically via Win32 Job Objects (`KILL_ON_JOB_CLOSE`) on Windows or dedicated POSIX process groups (`killpg`) on macOS.
- **Zero-overwrites & corruption recovery**: Corrupted SQLite databases are quarantined and restored from WAL-safe online backups automatically rather than wiped. Completed downloaded media files are never deleted by queue cleanup, Uninstall, Clear History, or 30-day recovery expiration.

---

## 🚀 Build & Run

### Windows 10 / 11 (Certified `3.0.0`)

**Prerequisites:** Rust stable (`x86_64-pc-windows-msvc`), Visual Studio C++ Build Tools + Windows 10/11 SDK, Node.js 20+, and optional Inno Setup 6 (for `.exe` installer packaging).

```powershell
git clone https://github.com/hariavish/Video-Downloader.git Grabber
cd Grabber\V3\Windows

npm ci
# Run frontend audit + Rust suites + Clippy (-D warnings)
.\build.ps1 -Mode test

# Launch live development window
.\build.ps1 -Mode dev

# Build standalone release binary + Grabber-Setup-3.0.0.exe
.\build.ps1 -Mode release
```

### macOS 12+ — Apple Silicon & Intel (`V3/macOS`)

**Prerequisites:** macOS 12.0+, Xcode Command Line Tools (`xcode-select --install`), Rust (`>= 1.92`), Node.js 20+, and optional Homebrew `yt-dlp` + `ffmpeg`.

```bash
git clone https://github.com/hariavish/Video-Downloader.git Grabber
cd Grabber/V3/macOS

chmod +x scripts/*.sh
bash scripts/setup-macos.sh
bash scripts/test-macos.sh

# Launch live development app
npm run tauri:dev

# Build native .app bundle & .dmg installer (arm64 / x86_64 / universal)
bash scripts/package-macos.sh
```

> **Note:** Grabber `3.0.0` is certified and installer-tested on Windows (`62/62` offline Rust tests, `3/3` live YouTube E2E tests, `5/5` frontend tests, Clippy `-D warnings`, Inno Setup lifecycle verified). The `V3/macOS` port passes cross-platform tests, formatting, and Clippy checks and is ready to compile and verify natively on a physical Mac using [MACOS_VERIFICATION_CHECKLIST.md](V3/macOS/MACOS_VERIFICATION_CHECKLIST.md).

---

## 📁 Repository Structure

| Generation | Directory | Architecture & Status | Documentation |
| :--- | :--- | :--- | :--- |
| **Grabber V3 (Windows)** | `V3/Windows/` | **Certified `3.0.0`** — Tauri 2, Rust, React/TS, SQLite WAL, Inno Setup | [V3 Windows Guide](V3/Windows/README.md) |
| **Grabber V3 (macOS)** | `V3/macOS/` | Native macOS `3.0.0` port — Keychain, `killpg`, Finder/Notification/Menu Bar, `.app`/`.dmg` scripts | [V3 macOS Guide](V3/macOS/README.md) |
| **Grabber V2** | `V2/` | Clean preserved Grabber 2.0 Windows + macOS Deno backend & React source | [V2 Docs](V2/README.md) |
| **Video Downloader V1** | `V1/` | Original 1.0 release (Git history preserved via `git mv`) | [V1 Docs](V1/README.md) |

---

<div align="center">

<sub>Built with Rust, Tauri 2, React, TypeScript & SQLite · Personal / educational use only — respect site terms and applicable copyright laws.</sub>

</div>
