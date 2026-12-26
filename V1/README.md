<div align="center">

<img src="assets/logo.png" alt="Video Downloader logo" width="140" />

# Video Downloader

**A fast, good-looking desktop video downloader for Windows and macOS.**
Paste a link, pick a quality, and let it do the rest. No browser tab, no ads, everything runs on your own computer.

![Version](https://img.shields.io/badge/version-1.0-7c6cff?style=for-the-badge)
![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS-24292f?style=for-the-badge)
![Built with](https://img.shields.io/badge/built%20with-Deno%20%2B%20React-3ecf8e?style=for-the-badge)
![Engine](https://img.shields.io/badge/engine-yt--dlp%20%2B%20FFmpeg-ff7b54?style=for-the-badge)

<br/>

<img src="assets/screenshot-dark.png" alt="Video Downloader main window (dark theme)" width="880" />

</div>

---

## Table of contents

- [Highlights](#-highlights)
- [Screenshots](#-screenshots)
- [Install](#-install)
- [Using the app](#-using-the-app)
- [Settings](#-settings)
- [Themes](#-themes)
- [Build it yourself](#-build-it-yourself)
- [Project structure](#-project-structure)
- [How it works](#-how-it-works)
- [Troubleshooting](#-troubleshooting)
- [Roadmap](#-roadmap)
- [Legal](#-legal)

---

## ✨ Highlights

| | |
|---|---|
| 🎬 **Video and audio** | MP4, MKV and WebM video. MP3, AAC and Opus audio. Choose quality from 360p up to 4K. |
| 📋 **Paste and go** | Paste one link or a whole list. Playlists and channels are expanded for you. |
| 🔍 **Size preview** | See an estimated file size before you download. |
| ⏯️ **Full control** | Pause, resume, retry and remove. Live progress, speed and time remaining. |
| 🚦 **Real speed limit** | One limit for all downloads combined. Changes apply instantly, even to downloads in progress. |
| 📺 **Followed channels** | Follow a channel and new uploads download automatically. |
| 🎨 **24 themes + builder** | Dark, light and premium presets, plus a custom theme builder with live preview. |
| 🌙 **Runs in the background** | Close the window and downloads keep going from the system tray. |
| 🔔 **Notifications** | Desktop alerts when a download finishes or fails. |
| 🔒 **Private by design** | No account, no tracking, no cloud. Everything stays on your machine. |

---

## 🖼️ Screenshots

<table>
  <tr>
    <td width="50%"><img src="assets/screenshot-themes.png" alt="Theme gallery and custom theme builder" /><br/><sub><b>Theme gallery</b> with 24 presets and a custom builder</sub></td>
    <td width="50%"><img src="assets/screenshot-light.png" alt="Light theme" /><br/><sub><b>Light mode</b>, or follow your system setting</sub></td>
  </tr>
</table>

---

## 📦 Install

### Windows
1. Download **`VideoDownloader-Setup-1.0.exe`** from the [Releases](../../releases) page.
2. Run it and choose where to install and where to save downloads.
3. Keep **Create a desktop shortcut** ticked and click **Install**.

> Windows SmartScreen may warn about an unsigned app. Click **More info → Run anyway**.

The installer adds Start Menu and desktop shortcuts, an uninstaller, and installs Microsoft WebView2 if your PC does not have it yet.

### macOS (Apple silicon and Intel)
1. Download the Mac installer (`.dmg`) from the [Releases](../../releases) page, or [build it yourself](#-build-it-yourself).
2. Drag **Video Downloader.app** into **Applications**.
3. First launch: right-click the app → **Open** → **Open**.

> If macOS says the app is "damaged", run this once in Terminal:
> ```bash
> xattr -dr com.apple.quarantine "/Applications/Video Downloader.app"
> ```

### First launch
The first start downloads the video tools (**yt-dlp** and **FFmpeg**). This needs an internet connection and takes a minute or two. After that the app opens straight to the main window.

---

## 🚀 Using the app

1. Click **Paste Link** (or press `Ctrl+N`) and paste one or more links, one per line.
2. Check each item. Change format and quality per video, or for all at once from the toolbar.
3. Click **Download All**.
4. Watch progress in **All Downloads**. When a download finishes, use the play button to open the file or the folder button to show it.

**Toolbar:** Download (video or audio), Quality, device presets (iPhone, Android, Smart TV, Web, Music player) and the save folder.
**Sidebar:** All Downloads, Video, Audio, Playlists, Channels, Subscriptions and Processed. The sidebar collapses to icons.

### Keyboard shortcuts
| Shortcut | Action |
|---|---|
| `Ctrl` + `N` | Add link |
| `Ctrl` + `,` | Open settings |
| `Enter` | Add links (in the link box) |
| `Shift` + `Enter` | New line (in the link box) |
| `Esc` | Close dialog |

---

## ⚙️ Settings

| Section | What you can do |
|---|---|
| **General** | Launch at startup, start minimized, keep running in the background, auto-update yt-dlp, confirm before delete |
| **Appearance** | Light / Dark / System, 24 presets, custom theme builder, comfortable or compact density |
| **Downloads** | Default quality and formats, simultaneous downloads, playlist subfolders, subtitles, embedded thumbnail and metadata, skip or overwrite duplicates, history |
| **Advanced** | Speed limit, temporary folder, filename template, prevent sleep while downloading, channel check interval |
| **Connection** | Proxy (HTTP, HTTPS, SOCKS5), timeout, retry attempts |
| **Notifications** | Completed, failed, new channel videos, sound |
| **Authorization** | Use your browser's cookies for age-restricted videos |

---

## 🎨 Themes

Every theme restyles the whole app through CSS variables: sidebar, cards, toolbar, buttons, dialogs, inputs and progress bars.

- **Dark:** Midnight Black, Graphite, Charcoal, OLED Black, Deep Ocean, Navy Blue, Emerald Night, Purple Galaxy, Crimson Night, Cyberpunk, Neon Cyan, Forest Night
- **Light:** Pure White, Soft Gray, Arctic Blue, Lavender Mist, Mint Fresh, Rose Quartz, Warm Sand, Peach Cream
- **Premium:** Aurora, Sunset, Nord, Dracula

Build your own in **Settings → Appearance → Custom theme builder**: pick 11 colors, preview, then save it to your gallery.

---

## 🛠️ Build it yourself

### What you need
| Tool | Used for |
|---|---|
| [Deno](https://deno.com) | Compile the app |
| [Node.js](https://nodejs.org) | Rebuild the UI (only if you edit `src/`) |
| [Inno Setup 6](https://jrsoftware.org/isinfo.php) | Windows installer |

### Run from source
```bash
cd windows
deno run -A server.ts
```

### Rebuild the interface (after editing `windows/src/`)
```bash
cd windows
npm install
npm run build        # regenerates index.html (React + CSS inlined, works offline)
# then copy windows/index.html into mac/ as well
```

### Windows installer
```bat
cd windows
build.bat
```
Compiles `VideoDownloader.exe` and builds `Output\VideoDownloader-Setup-1.0.exe`.

### macOS
The Mac version lives in the [`mac/`](mac) folder, with its own `server.ts`. On a Mac, in that folder:
```bash
cd mac
bash make-mac-app.sh   # creates Video Downloader.app and a .dmg
```
You need [Deno](https://deno.com) installed (`brew install deno`). See `mac/START HERE.txt` for the full steps.

---

## 🗂️ Project structure

```text
.
├── README.md
├── assets/                  # README images
├── windows/                 # Windows version
│   ├── server.ts            #   Backend + native window (Deno + WebView)
│   ├── index.html           #   Built UI (generated, self-contained)
│   ├── src/
│   │   ├── app.jsx          #   React interface source
│   │   └── style.css        #   Design system and themes
│   ├── build.mjs            #   Builds index.html from src/
│   ├── package.json
│   ├── installer.iss        #   Inno Setup script (Windows installer)
│   ├── build.bat            #   Compile app + build Windows installer
│   └── icon.ico             #   Windows icon
└── mac/                     # macOS version
    ├── server.ts            #   Mac backend
    ├── index.html           #   Copy of the built UI
    ├── make-mac-app.sh      #   Builds .app and .dmg on a Mac
    ├── icon.icns            #   macOS icon
    └── START HERE.txt       #   Mac build steps
```

---

## 🔧 How it works

```text
┌──────────────────────────── Video Downloader ────────────────────────────┐
│  Native window (WebView)  ──►  React UI (index.html, fully offline)      │
│            │                                                             │
│            ▼  HTTP on 127.0.0.1                                          │
│  Deno backend (server.ts)  ──►  yt-dlp  (download engine)                │
│            │                └─►  FFmpeg  (merge, convert, embed)         │
│            ▼                                                             │
│  Settings, history and logs stored in the app data folder                │
└──────────────────────────────────────────────────────────────────────────┘
```

- The window is a native WebView, not a browser. The UI is bundled, so it works without internet.
- The backend only listens on your own machine and checks the request origin.
- yt-dlp and FFmpeg are downloaded on first launch into the app data folder.
- A speed limit is a total limit: while one is active, downloads run one at a time so the limit is exact.

<details>
<summary><b>Local API (for developers)</b></summary>

| Endpoint | Purpose |
|---|---|
| `GET /api/config` | App info and platform |
| `GET/POST /api/settings` | Read and save settings |
| `POST /api/browse` | Folder picker |
| `POST /api/metadata` | Look up links, playlists and channels |
| `POST /api/estimate` | Estimated file size |
| `GET/POST /api/jobs` | List and start downloads |
| `POST /api/jobs/action` | Pause, resume, remove, clear |
| `POST /api/open` | Open a file or folder |
| `POST /api/channels`, `/api/channels/remove` | Follow or unfollow a channel |
| `POST /api/update-ytdlp` | Update the download engine |
| `POST /api/quit` | Stop the app completely |

</details>

---

## 🩺 Troubleshooting

| Problem | Try this |
|---|---|
| Stuck on the first-launch screen | Check your internet connection, close the app and open it again. It resumes. |
| A video will not download | **Settings → General → Update now**. Sites change often and yt-dlp needs updates. |
| Age-restricted video fails | **Settings → Authorization**, choose the browser you are signed in to. |
| Windows says the app is unsafe | The installer is not code-signed. **More info → Run anyway**. |
| macOS says the app is damaged | Run the `xattr` command in [Install](#-install). |
| Something else | Open the log and look at the last lines: `%APPDATA%\GrabberDownloader\grabber.log` (Windows). |

---

## 🗺️ Roadmap

- [x] Redesigned interface with 24 themes and custom builder
- [x] Real, combined speed limit
- [x] Windows installer with shortcuts
- [x] Background mode and notifications
- [ ] Code signing for Windows and macOS
- [ ] In-app update for the app itself
- [ ] Custom title bar
- [ ] Download scheduler

---

## ⚖️ Legal

Video Downloader is a personal tool. Only download content you own, have permission to download, or that the site allows you to save. You are responsible for following copyright law and the terms of the sites you use.

This project uses [yt-dlp](https://github.com/yt-dlp/yt-dlp) and [FFmpeg](https://ffmpeg.org), which are separate projects with their own licenses. They are downloaded by the app on first launch and are not part of this repository.

<div align="center">

<sub>Made by Hari · Version 1.0</sub>

</div>
