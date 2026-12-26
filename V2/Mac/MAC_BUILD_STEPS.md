# Grabber v2.0 - Build a DMG on macOS

## Quick version (Deno + Homebrew already installed)
```bash
cd ~/Downloads/Grabber-Mac        # the unzipped folder
bash Mac/build_mac.sh             # builds frontend, compiles, makes Grabber.app and the DMG
```
The script skips installing anything that is already present. Result: `Mac/output/Grabber-2.0-<arch>.dmg`.

## Mac-specific fixes already applied in this source
- Keyboard shortcuts now accept the Command key (Cmd+V, Cmd+N, Cmd+F, Cmd+A, Cmd+, ...), and labels show the Command symbol on Mac.
- Paste Link reads the clipboard natively on Mac (avoids WebKit's "Paste" popup).
- Closing the window now always quits the app on Mac (the tray option exists only on Windows, so it could not be quit before).
- "Quit Completely" also closes the window process on Mac.
- "Prevent system sleep while downloading" now works on Mac (uses `caffeinate`).
- Windows-only settings (launch at startup, start minimized, tray) are hidden on Mac.
- Download progress / speed fix from the Windows version is included.

A DMG can only be built on a Mac (it needs Apple's `hdiutil`). Everything else is automated by `build_mac.sh`.

## On Windows (once)
1. Open `Fixed\Mac` and run `make_zip.ps1` (right-click -> Run with PowerShell).
2. It creates `Fixed\Mac\Grabber-Mac.zip`. Copy this single zip to your Mac (USB drive, cloud drive, etc.).

## On the Mac
Requirements: macOS 11+, internet connection, and either Homebrew (https://brew.sh) or Node.js + Deno already installed.

1. Double-click `Grabber-Mac.zip` to unzip it. You get a `Grabber-Mac` folder with `windows` and `Mac` inside.
2. Open **Terminal** and run:

```bash
cd ~/Downloads/Grabber-Mac        # adjust to wherever you unzipped it
bash Mac/build_mac.sh
```

(If you see `\r: command not found`, the script got Windows line endings. Fix with:
`sed -i '' 's/\r$//' Mac/build_mac.sh` and run again.)

3. When it finishes, Finder opens `Mac/output` containing:
   - `Grabber.app`
   - `Grabber-2.0-apple-silicon.dmg` (or `-intel.dmg`, depending on your Mac)

The DMG matches the CPU of the Mac you built it on. To support both Apple Silicon and Intel, build once on each type of Mac.

## Manual commands (what the script does)
```bash
brew install node deno
cd Grabber-Mac/windows
npm install
npm run build
deno compile -A --include index.html --output Grabber-bin server.ts
# then wrap Grabber-bin in Grabber.app/Contents/MacOS/Grabber, add Info.plist + icon,
# codesign --force --deep --sign - Grabber.app
# hdiutil create -volname Grabber -srcfolder <folder with Grabber.app + Applications link> -format UDZO Grabber-2.0.dmg
```

## Opening the app (unsigned app warning)
The app is only ad-hoc signed, not Apple-notarized, so macOS may block it the first time:
- Drag Grabber to Applications, then **right-click -> Open -> Open**, or
- System Settings -> Privacy & Security -> **Open Anyway**, or
- Terminal: `xattr -cr /Applications/Grabber.app`

Removing the warning for everyone requires a paid Apple Developer account (code signing + notarization).

## Notes
- First launch needs internet: Grabber downloads yt-dlp and FFmpeg into `~/Library/Application Support/GrabberDownloader`, and the window component may also download on first run.
- Windows-only features (system tray, "start with Windows", sleep guard) do not apply on Mac.
- This Mac build has not been tested. If the build or the app fails, send me the Terminal output (build) or `~/Library/Application Support/GrabberDownloader/grabber.log` (runtime).
