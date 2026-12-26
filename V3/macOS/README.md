# Grabber V3 (`3.0.0`) — macOS Edition

Native macOS Tauri 2 + Rust + React/TypeScript build of **Grabber V3**, providing full feature parity with the certified Windows V3.0.0 release using native Apple/POSIX system integrations instead of Windows APIs.

> **Build status notice:** This macOS implementation has been engineered, formatted, and audited at the source level alongside cross-platform tests, and **must be compiled and verified on an actual Mac** (`Darwin`) using the instructions below before shipping a signed macOS release. See [MACOS_VERIFICATION_CHECKLIST.md](MACOS_VERIFICATION_CHECKLIST.md).

---

## 1–6. System & Toolchain Requirements

1. **Required macOS Version**: macOS **12.0 Monterey** or newer (Apple Silicon `arm64` recommended; Intel `x86_64` supported).
2. **Xcode Command Line Tools**: Required (`xcode-select --install`) for Apple `clang`, SDK headers, `codesign`, `lipo`, and `hdiutil`.
3. **Rust Toolchain**: Stable Rust **>= 1.92** (`rustup`, `rustc`, `cargo`) with `aarch64-apple-darwin` and/or `x86_64-apple-darwin`.
4. **Node.js & npm**: Node.js **>= 20 LTS** and matching `npm`.
5. **Tauri 2 Dependencies**: Bundled in `package.json` (`@tauri-apps/cli` 2.13.1, `@tauri-apps/api` 2.13.0) + macOS WebKit (`WKWebView`, built into macOS).
6. **Optional Homebrew Packages**:
   - `brew install node rustup-init` (if not installed manually)
   - `brew install yt-dlp ffmpeg` *(optional — strongly recommended on Apple Silicon for native `arm64` FFmpeg throughput; otherwise Grabber automatically installs SHA-256-verified `yt-dlp_macos` universal binary plus static FFmpeg/FFprobe `9.1` binaries into `~/Library/Application Support/com.grabber.v3/tools/`)*

---

## 7–8. Installation & Environment Setup on Your Mac

```bash
# 1. Clone the repository and switch to the macOS branch
git clone https://github.com/hariavish/Video-Downloader.git Grabber
cd Grabber
git checkout feature/grabber-v3-macos
cd V3/macOS

# 2. Ensure scripts are executable and run automated prerequisite + npm setup
chmod +x scripts/*.sh
bash scripts/setup-macos.sh
```

If Xcode Command Line Tools or Rust are not yet installed:
```bash
xcode-select --install
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

---

## 9–13. Development, Testing, Production Build & DMG Packaging

### Run Development Mode (Live Vite HMR + Native Window)
```bash
npm run tauri:dev
```

### Run Complete macOS Automated Tests & Clippy
```bash
bash scripts/test-macos.sh
# Optional: include live internet YouTube E2E verification:
bash scripts/test-macos.sh --live-youtube
```

### Build Standalone `.app` Bundle
```bash
# Host architecture (arm64 on Apple Silicon, x86_64 on Intel):
bash scripts/build-macos.sh

# Explicit architectures:
bash scripts/build-macos.sh --arch arm64
bash scripts/build-macos.sh --arch x86_64
bash scripts/build-macos.sh --arch universal
```
*Note: `--arch universal` requires both `aarch64-apple-darwin` and `x86_64-apple-darwin` targets installed via `rustup target add`.*

### Create Distributable `.dmg` Installer
```bash
bash scripts/package-macos.sh
# Or explicit target:
bash scripts/package-macos.sh --arch arm64
```
Output location:
`src-tauri/target/<target>/release/bundle/dmg/Grabber_3.0.0_<arch>.dmg`

---

## 14. macOS Platform Mapping & Known Differences

| Area | macOS Implementation | Notes |
| --- | --- | --- |
| **Process Trees** | POSIX `process_group(0)` + `libc::killpg(SIGTERM -> SIGKILL)` | Terminates `yt-dlp` and `ffmpeg` descendants safely without Job Objects |
| **Paths & Storage** | `~/Library/Application Support/com.grabber.v3/` (SQLite + tools + protected `secrets/`), `~/Downloads/Grabber` default output | Never stores state inside `Grabber.app` |
| **Credentials & Cookies** | **macOS Keychain** (`security-framework` `SecItem*`) + POSIX `0700`/`0600` `cookies.txt` | Passwords never enter SQLite or logs; Safari browser cookies require macOS Full Disk Access |
| **Finder, Clipboard & Notices** | `open --`, `open -R --`, `/usr/bin/pbpaste`, `/usr/bin/osascript` `on run argv` | Injection-safe argv-only invocation |
| **Menu Bar, Dock & Shortcuts** | Native `Grabber` / `Edit` / `Window` menus, `⌘` shortcuts, Menu Bar icon, Dock reopen (`RunEvent::Reopen`) | Menu Edit items preserve native WKWebView clipboard actions |
| **Startup Login Item** | `~/Library/LaunchAgents/com.grabber.v3.plist` (`--minimized`) | Cleanly removed when toggled off |
| **Binary Verification** | `yt-dlp_macos` verified via official `SHA2-256SUMS`; static FFmpeg/FFprobe `9.1` verified via pinned SHA-256; checks `/opt/homebrew/bin` & `/usr/local/bin` | Homebrew `ffmpeg` preferred automatically when installed |
| **HLS Active Pause** | Disabled during active `ffmpeg` HLS stream-copy jobs | Cancel & Retry remain available |
| **Sleep / Wake Scheduling** | Operates while Grabber is open or hidden in the menu bar | Does not register `pmset` wake timers to power on a sleeping Mac |

---

## 15. Code Signing & Apple Notarization

By default, `build-macos.sh` applies an **ad-hoc signature (`codesign --sign -`)** when `APPLE_SIGNING_IDENTITY` is not set. Do **not** distribute ad-hoc builds without documenting Gatekeeper removal:
- End users opening an ad-hoc build: **Right-click `Grabber.app` -> Open -> Open**, or run `xattr -cr /Applications/Grabber.app`.

For public distribution with **Apple Developer ID Application + Notarization**:
1. Create a Developer ID Application certificate in Apple Developer / Xcode and note its identity string (e.g. `"Developer ID Application: Your Name (TEAMID)"`).
2. Store an App Store Connect API / app-specific password profile cleanly in Keychain:
   ```bash
   xcrun notarytool store-credentials "GrabberNotary" \
     --apple-id "<APPLE_ID_EMAIL>" \
     --team-id "<TEAM_ID>" \
     --password "<APP_SPECIFIC_PASSWORD>"
   ```
3. Run signed & notarized packaging:
   ```bash
   export APPLE_SIGNING_IDENTITY="Developer ID Application: Your Name (TEAMID)"
   export APPLE_NOTARY_PROFILE="GrabberNotary"
   bash scripts/package-macos.sh --arch arm64
   ```
*(No signing identities or Apple credentials are committed to this repository; `src-tauri/entitlements.plist` configures Hardened Runtime cleanly for WKWebView, Keychain, Downloads, and network sockets.)*

---

## 16. How to Verify the Resulting Application

1. Inspect architecture & signature:
   ```bash
   lipo -info src-tauri/target/*/release/bundle/macos/Grabber.app/Contents/MacOS/grabber-v3
   codesign --verify --deep --strict --verbose=2 src-tauri/target/*/release/bundle/macos/Grabber.app
   ```
2. Complete every scenario in [MACOS_VERIFICATION_CHECKLIST.md](MACOS_VERIFICATION_CHECKLIST.md).

---

## 17. Troubleshooting & Reporting Build Failures

- **`xcrun: error: invalid active developer path`**: Run `xcode-select --install`.
- **`ld: framework not found Security` / linking failure**: Ensure Xcode Command Line Tools are up to date (`sudo xcode-select --reset` if multiple Xcode versions exist).
- **`Safari` cookies blocked**: Grant **Full Disk Access** to Grabber (or Terminal in dev mode) in **System Settings -> Privacy & Security -> Full Disk Access**, or import a Netscape `cookies.txt` file instead.
- **Line ending error (`\r: command not found`)**: Run `sed -i '' 's/\r$//' scripts/*.sh`.
- **Reporting a failure**: Include macOS version (`sw_vers`), CPU arch (`uname -m`), `rustc --version`, `node -v`, and redacted logs from **Settings -> Diagnostics & Logs**.
