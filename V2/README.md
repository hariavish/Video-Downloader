<div align="center">

<img src="assets/logo.png" alt="Grabber logo" width="140" />

# Grabber 2.0

**A premium desktop download manager for Windows and macOS.**
Videos and audio from websites, direct HLS (`.m3u8`) streams and direct media files, in one queue, in one app. Everything runs on your own computer.

![Version](https://img.shields.io/badge/version-2.0-7c6cff?style=for-the-badge)
![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS-24292f?style=for-the-badge)
![Built with](https://img.shields.io/badge/built%20with-Deno%20%2B%20React-3ecf8e?style=for-the-badge)
![Engines](https://img.shields.io/badge/engines-yt--dlp%20%C2%B7%20FFmpeg%20%C2%B7%20native-ff7b54?style=for-the-badge)

<br/>

<img src="assets/v2-home-dark.png" alt="Grabber 2.0 home screen" width="880" />

</div>

---

## Table of contents
- [Highlights](#-highlights)
- [Three download engines](#-three-download-engines)
- [Screenshots](#-screenshots)
- [Install](#-install)
- [Using Grabber](#-using-grabber)
- [Direct HLS streams](#-direct-hls-streams)
- [Settings](#-settings)
- [Build it yourself](#-build-it-yourself)
- [Tests](#-tests)
- [Project structure](#-project-structure)
- [Troubleshooting](#-troubleshooting)
- [Status and limitations](#-status-and-limitations)
- [Legal](#-legal)

---

## ✨ Highlights

| | |
|---|---|
| 🧭 **Real download manager** | Queues, priorities, scheduling, history, duplicate detection, retries, speed limits, storage information. |
| 🎬 **Video and audio** | Quality selection from what the source actually offers, FFprobe verification of the finished file. |
| 🌊 **Direct HLS** | Paste a `.m3u8` link, pick a real quality, Grabber copies the stream with FFmpeg. No scripts, no re-encoding. |
| 📁 **Direct files** | Plain `.mp4`, `.mkv`, `.mp3` and similar links with true pause and resume. |
| 🗂️ **Media library** | Browse the files you downloaded, with details, open file and open folder. |
| 🎨 **Personalization** | Three interface styles, 24 themes, custom colors, density and animation settings, reduced motion. |
| 🔔 **Background mode** | Keep downloads going from the tray when the window is closed (Windows). |
| 🔒 **Private by design** | No account, no tracking, no cloud. |

---

## 🔧 Three download engines

All engines share the same queue, progress display, history, notifications and settings.

| Engine | Used for | Notes |
|---|---|---|
| **yt-dlp** | Websites supported by yt-dlp | Format selection, playlists, thumbnails, subtitles, cookies |
| **Direct HLS** | Links ending in `.m3u8` | FFmpeg stream copy, qualities read from the playlist |
| **Direct Media** | Links to a media file | Native HTTP download, resume, exact speed limit |

Grabber picks the engine from the link. A `.m3u8` link is never sent through yt-dlp.

---

## 🖼️ Screenshots

<table>
  <tr>
    <td width="50%"><img src="assets/v2-hls-analysis.png" alt="Analysing an HLS link" /><br/><sub><b>HLS link analysed:</b> real qualities, estimated size, stream copy</sub></td>
    <td width="50%"><img src="assets/v2-themes.png" alt="Theme gallery" /><br/><sub><b>Themes</b> and appearance settings</sub></td>
  </tr>
  <tr>
    <td colspan="2"><img src="assets/v2-home-light.png" alt="Light mode" /><br/><sub><b>Light mode</b>, or follow your system setting</sub></td>
  </tr>
</table>

---

## 📦 Install

### Windows
1. Download `Grabber-Setup-2.0.exe` from the [Releases](../../releases) page.
2. Run it, choose the install folder and your downloads folder.
3. Keep **Create a desktop shortcut** ticked and click **Install**.

> The installer is not code-signed, so Windows SmartScreen may warn. Click **More info → Run anyway**.
> Installing over Version 1 (Video Downloader) is supported: old shortcuts and the old exe are removed.

### macOS
Build the `.dmg` on a Mac (see [Build it yourself](#-build-it-yourself)). First launch: right-click the app → **Open** → **Open**.

### First launch
The first start downloads **yt-dlp** and **FFmpeg** (needs internet, takes a minute or two). On Windows the FFmpeg download is a pinned version and its SHA-256 checksum is verified before use.

---

## 🚀 Using Grabber

1. Click **Paste Link** (or press `Ctrl+N`, `Cmd+N` on Mac) and paste one or more links.
2. Review each item: quality, format, queue and priority. Duplicates are flagged.
3. Click **Download All**.
4. Watch progress on **Home** or **All Downloads**. Finished items offer **Open file** and **Show in folder**.

The sidebar has Home, All Downloads, Video, Audio, Playlists, Channels, Queues, Scheduled, Spotify DL, Media Library, History and Notifications.

---

## 🌊 Direct HLS streams

Paste a direct link to an HLS playlist (`https://.../master.m3u8`). Grabber:

- reads the playlist and lists **only the qualities it really contains** (for example 1080p, 720p, 360p),
- merges separate audio and video streams when the playlist uses them,
- copies the stream into `.mp4` (or `.mkv` when the codecs need it) without re-encoding,
- shows real progress, speed and time remaining when they can be known,
- checks the finished file with FFprobe (resolution, streams, duration).

**Stream options** (Add Link → Quick Options) let you give a Referer and User-Agent for streams that require them.

What it will **not** do: download DRM-protected streams, record live streams, or bypass logins or paywalls. Only download streams you are allowed to save.

| | HLS engine | Direct Media engine |
|---|---|---|
| Pause / resume | Not possible (hidden). Cancel and retry instead. | Yes |
| Speed limit | Approximate, applied when the download starts | Exact, applies immediately |

---

## ⚙️ Settings

General (background mode, startup, updates) · Appearance (style, theme, colors, density, animations, menu bar) · Downloads · Advanced (speed limits, filename template, temp folder, sleep prevention) · Connection (proxy, timeout, retries) · Notifications · Authorization (browser cookies) · About.

The traditional **File / Edit / View / Tools / Help** menu bar is off by default and can be turned on under **Settings → Appearance → Interface**.

---

## 🛠️ Build it yourself

| Tool | Used for |
|---|---|
| [Deno](https://deno.com) | Compile the app |
| [Node.js](https://nodejs.org) | Build the interface |
| [Inno Setup 6](https://jrsoftware.org/isinfo.php) | Windows installer |

### Windows
```bat
cd windows
npm install
build.bat
```
`build.bat` builds the interface, compiles `Grabber.exe`, and builds `Output\Grabber-Setup-2.0.exe`.

### Run from source
```bash
cd windows
npm install && npm run build
deno run -A server.ts
```

### macOS
Keep the `windows` and `Mac` folders side by side. On the Mac:
```bash
bash Mac/build_mac.sh      # builds the interface, compiles, creates Grabber.app and a .dmg
```
See `Mac/MAC_BUILD_STEPS.md`. On Windows, `Mac/make_zip.ps1` packs both folders into one zip for transfer.

---

## 🧪 Tests

```bash
cd windows
deno run -A tests/test_backend.ts
bash tests/make_hls_fixtures.sh "<path to ffmpeg>"                       # creates synthetic HLS test streams
FFMPEG=<ffmpeg> FFPROBE=<ffprobe> deno test -A tests/test_hls.ts          # 15 engine tests
deno run -A tests/fixture_server.ts 8094 &  deno run -A server.ts --server &
python tests/e2e_engines.py <save folder> <ffprobe>                       # 26 end-to-end checks
python tests/api_security.py <save folder>                                # 21 validation / security checks
```
Test streams are generated with FFmpeg test sources. They are not committed (`tests/hls-fixtures/` is ignored).
Exact results and what is **not** yet verified are listed in [`CHECKPOINT.md`](CHECKPOINT.md).

---

## 🗂️ Project structure

```text
.
├── README.md
├── CHECKPOINT.md            # verified status, test results, limitations
├── assets/                  # README images
├── windows/
│   ├── server.ts            # backend, job manager, native window
│   ├── backend/             # constants, types, storage, media (yt-dlp), cookies, spotify
│   │   ├── hls.ts           #   Direct HLS engine
│   │   ├── direct.ts        #   Direct Media engine
│   │   └── runners.ts       #   plugs the engines into the job manager
│   ├── src/                 # React interface (built into index.html)
│   ├── tests/               # unit, engine, end-to-end and security tests
│   ├── build.mjs  build.bat  installer.iss  package.json  icon.ico
└── Mac/
    ├── build_mac.sh  MAC_BUILD_STEPS.md  make_zip.ps1
```

---

## 🩺 Troubleshooting

| Problem | Try this |
|---|---|
| Stuck on the first-launch screen | Check your connection, close and reopen. It resumes. |
| A website video will not download | **Settings → General → Update now** (yt-dlp changes often). |
| "Could not copy Chrome cookie database" | Set **Authorization** to **none** (public videos need no cookies), or close Chrome completely first, or use Firefox. |
| HLS link says access denied / expired | Copy a fresh `.m3u8` link. If the site needs it, add the page address as **Referer** under Stream options. |
| HLS link refused as DRM or live | These are not supported by design. |
| Windows says the app is unsafe | The installer is not signed. **More info → Run anyway**. |
| Details | `%APPDATA%\GrabberDownloader\grabber.log` (Windows) |

---

## 📋 Status and limitations

Honest summary (full details in [`CHECKPOINT.md`](CHECKPOINT.md)):
- The new HLS and Direct engines, input validation and security checks are covered by automated tests that pass in a Linux test environment.
- Real-website downloads, the Windows tray and installer, and everything on macOS still need confirmation on real machines.
- HLS cannot be paused and its speed limit is approximate. Live streams and DRM are not supported.
- FFmpeg is pinned on Windows. macOS and Linux use the publisher's latest channel.

---

## ⚖️ Legal

Grabber is a personal tool. Only download content you own, have permission to download, or that the site allows you to save. You are responsible for following copyright law and the terms of the sites you use. Grabber does not circumvent DRM.

[yt-dlp](https://github.com/yt-dlp/yt-dlp) and [FFmpeg](https://ffmpeg.org) are separate projects with their own licenses. They are downloaded on first launch and are not part of this repository.

<div align="center"><sub>Grabber 2.0</sub></div>
