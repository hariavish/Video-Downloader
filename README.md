# Grabber (Video Downloader) Repository

This repository preserves all three generations of the **Grabber** desktop video and audio downloader:

| Version | Directory | Stack | Notes |
| --- | --- | --- | --- |
| **Grabber V3 (Windows)** | [`V3/Windows`](V3/Windows/README.md) | Tauri 2 + Rust + React/TypeScript + SQLite (WAL) | **Certified `3.0.0` Windows release (`ea2f456`)** — production Windows desktop app & Inno Setup installer |
| **Grabber V3 (macOS)** | `V3/macOS` *(on branch `feature/grabber-v3-macos`)* | Tauri 2 + Rust + React/TypeScript + SQLite (WAL) | Native macOS port (Keychain, POSIX process groups, LaunchAgent, `.app`/`.dmg` build scripts & docs) |
| **Grabber V2** | [`V2`](V2/README.md) | Deno + React + WebView | Preserved Grabber 2.0 Windows + macOS source |
| **Video Downloader V1** | [`V1`](V1/README.md) | Deno + React + WebView | Original 1.0 release with preserved Git history |

See [`V3/README.md`](V3/README.md) for V3 architecture and platform instructions.
