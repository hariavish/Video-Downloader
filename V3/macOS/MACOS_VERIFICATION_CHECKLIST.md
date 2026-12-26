# Grabber V3 (`3.0.0`) — macOS Physical Verification Checklist

Perform these checks on your Mac after building with `bash scripts/package-macos.sh` before declaring the macOS release finished.

## 1. Bundle, Gatekeeper & Permissions
- [ ] **Fresh Installation**: Open the generated `.dmg`, drag **Grabber.app** to `/Applications`.
- [ ] **Architecture Check**: Run `lipo -info /Applications/Grabber.app/Contents/MacOS/grabber-v3` (confirm `arm64` on Apple Silicon, `x86_64` on Intel, or `arm64 x86_64` if built `--arch universal`).
- [ ] **First Launch**: Launch Grabber (for unsigned/ad-hoc builds: Right-click -> Open, or `xattr -cr /Applications/Grabber.app`). Confirm window opens without Gatekeeper crash or missing assets.
- [ ] **First-Run Tool Bootstrap**: Confirm Grabber downloads SHA-256-verified `yt-dlp` and `FFmpeg`/`FFprobe` (or detects Homebrew tools in `/opt/homebrew/bin` / `/usr/local/bin`), with zero `.exe` files downloaded.
- [ ] **Sandbox / Folder Permissions**: Trigger Save Folder picker and confirm macOS grants access cleanly; check database exists under `~/Library/Application Support/com.grabber.v3/grabber.db` (never inside `Grabber.app`).
- [ ] **Default Download Location**: Confirm default save directory resolves to `~/Downloads/Grabber`.

## 2. Core Download & Quality Workflows
- [ ] **URL Paste & Drag-and-Drop**: Test `⌘ + V`, Paste button, and dragging HTTP/HTTPS links from Safari/Chrome into Grabber.
- [ ] **Video Downloads**: Download a public 1080p MP4 and a 4K/8K source when available; confirm FFprobe/playback succeeds and **"Show in Finder"** (`open -R`) reveals the file.
- [ ] **Audio-Only & MP3 Conversion**: Download audio-only M4A and MP3; confirm clean tagging and playback.
- [ ] **Subtitles & Quality Fallback**: Batch-prepare two 4K links + one 1080p-only link with Global Quality = `2160p (4K)` and verify independent per-video fallback warning without failing the batch.

## 3. Playlists, Queue Management & 30-Day Recovery
- [ ] **Playlists**: Paste a multi-video playlist URL; confirm individual entry selection, quality/format overrides, and removal work before queuing.
- [ ] **Keep First Video Only & Remove Duplicates**: Test preview dialog, transaction application, `⌘ + Z` Undo, and **Recently Removed** 30-day restore / permanent discard without deleting completed media files.
- [ ] **Pause, Resume & Cancel**: Pause an active `yt-dlp` video download, resume it, and confirm completion; cancel another task and confirm its temp dir is removed and child `yt-dlp`/`ffmpeg` processes are gone (`ps aux | grep yt-dlp`).
- [ ] **Retry, Concurrency & Scheduling**: Set concurrent downloads to `1`, verify retries respect limits, test recurring overnight schedule window (`23:00`–`06:00`) and per-task scheduled start time.
- [ ] **Queue Persistence**: Quit with `⌘ + Q`, reopen Grabber, and confirm queue order, Paused states, Recently Removed batches, and history remain intact.

## 4. Security, Integration & Lifecycle
- [ ] **macOS Notifications**: Complete and fail a test task; confirm native macOS Notification Center alerts obey notification cooldown & toggles.
- [ ] **macOS Keychain (Proxy Credentials)**: Save proxy username/password in Advanced Settings -> Network & Auth, quit & reopen Grabber, confirm credentials persist without appearing in `grabber.db` or redacted diagnostic logs, then clear credentials cleanly.
- [ ] **Cookies & Browser Auth**: Import a Netscape `cookies.txt` file and verify `0600` permissions on `~/Library/Application Support/com.grabber.v3/secrets/cookies.txt` (`0700` on `secrets/`). Optionally test Safari/Chrome browser cookies (noting macOS Full Disk Access prompt if Safari is selected).
- [ ] **Login Startup & Menu Bar**: Toggle Close behavior (Hide to menu bar vs Exit), Dock click reopen, and Launch when macOS starts (`~/Library/LaunchAgents/com.grabber.v3.plist`), verifying plist is removed cleanly when toggled off.
- [ ] **Backup, Restore & Converter**: Create WAL-safe backup, run Integrity Check, export redacted diagnostics bundle, test local FFmpeg Media Converter preset, test Settings export/import.
- [ ] **Clean Removal & Upgrade Preservation**: Drag `Grabber.app` to Trash and replace with a rebuilt `Grabber.app`; confirm downloaded media in `~/Downloads/Grabber` and SQLite history/settings are preserved.
