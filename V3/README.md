# Grabber V3 (`3.0.0`)

Grabber V3 is a full architectural rebuild using **Tauri 2**, **Rust**, **React**, **TypeScript**, and **SQLite** (WAL mode) with `yt-dlp`, `FFmpeg`, `FFprobe`, Direct HTTP, and Direct HLS engines.

- [`Windows/`](Windows/README.md) — Certified Windows `3.0.0` source (built from local release `ea2f456` / `v3.0.0-certified`). Includes Win32 Job Objects, Windows Credential Manager + DACL cookie protection, Windows Startup registry/tray integration, and Inno Setup installer.
- `macOS/` — Available on branch `feature/grabber-v3-macos` for Apple Silicon (`arm64`) and Intel (`x86_64`) native macOS builds on a Mac.
