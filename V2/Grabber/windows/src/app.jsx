import {
  AudioSelect,
  ContextMenu,
  Empty,
  JobRow,
  Modal,
  QueueRow,
  TS,
  Toggle,
  VideoSelect,
} from "./components.jsx";
import {
  AUDIO_FORMATS,
  CHANNEL_RE,
  DEVICES,
  FORMAT_LABEL,
  LS,
  PRIORITY_META,
  SPOTIFY_RE,
  STATUS,
  TOOLBAR_QUALITIES,
  VIDEO_FORMATS,
  api,
  buildQualities,
  describe,
  domain,
  extractUrls,
  fmtRelTime,
  fmtSize,
  fmtSpeed,
  isCombinedVideoPlaylistUrl,
  isPurePlaylistUrl,
  normalize,
  pickQuality,
} from "./helpers.js";
import { I, Logo } from "./icons.jsx";
import { OnboardingModal } from "./onboarding.jsx";
import { SettingsModal } from "./settings.jsx";
import { SpotifyView } from "./spotify.jsx";
import {
  DEFAULT_THEME_STATE,
  PRESETS,
  applyColors,
  applyVisualSettings,
} from "./themes.js";
import {
  DashboardPanel,
  HistoryView,
  MediaLibraryView,
  NotificationsView,
  QueuesView,
  SchedulerView,
} from "./views.jsx";

const { useState, useEffect, useRef, useMemo } = React;

const MENUS = ["File", "Edit", "View", "Tools", "Help"];
const NAV = [
  ["home", "Home", "home"],
  ["all", "All Downloads", "download"],
  ["video", "Video", "film"],
  ["audio", "Audio", "music"],
  ["playlists", "Playlists", "list"],
  "-",
  ["channels", "Channels", "users"],
  ["queues", "Queues", "layers"],
  ["scheduled", "Scheduled", "calendar"],
  ["spotify", "Spotify DL", "disc"],
  "-",
  ["library", "Media Library", "library"],
  ["history", "History", "history"],
  ["notifications", "Notifications", "bell"],
];

const TIPS = [
  "Tip: Click Paste Link (or press Ctrl+V) to analyze clipboard URLs immediately",
  "Tip: Drag & drop any link directly onto Grabber without opening a browser",
  "Tip: Switch between Compact Manager, Premium & Simple layouts in Settings -> Appearance",
  "Tip: Schedule downloads or organize queues in the sidebar",
];

// Shows "Ctrl+X" as "⌘X" on macOS
const kbd = (s, mac) => (mac ? String(s).replace("Ctrl+Shift+", "⌘⇧").replace("Ctrl+", "⌘") : s);

let nextLocalId = 1;

function App() {
  const [text, setText] = useState("");
  const [streamOpts, setStreamOpts] = useState({ referer: "", userAgent: "" });
  const [items, setItems] = useState([]);
  const [jobs, setJobs] = useState([]);
  const [queues, setQueues] = useState([{ id: "default", name: "Main Queue", paused: false, maxParallel: 3, speedLimit: "" }]);
  const [schedules, setSchedules] = useState([]);
  const [notifications, setNotifications] = useState([]);
  const [storage, setStorage] = useState(null);
  const [speedHistory, setSpeedHistory] = useState(() => Array(30).fill(0));

  const [parsing, setParsing] = useState(false);
  const [errors, setErrors] = useState([]);
  const [saveDir, setSaveDir] = useState("");
  const [cfg, setCfg] = useState({ appName: "Grabber", defaultDir: "", appDir: "", os: "windows", version: "2.0" });
  const [settings, setSettings] = useState(null);
  const [online, setOnline] = useState(true);

  const [view, setView] = useState("home");
  const [col, setCol] = useState(false);
  const [modal, setModal] = useState(null);
  const [tab, setTab] = useState("general");
  const [menu, setMenu] = useState(null);
  const [ctxMenu, setCtxMenu] = useState(null);
  const [dev, setDev] = useState("default");

  const [pending, setPending] = useState(null); // channel load options
  const [combinedPrompt, setCombinedPrompt] = useState(null); // watch?v=...&list=...
  const [dupeModal, setDupeModal] = useState(null);
  const [clipboardBanner, setClipboardBanner] = useState(null);
  const [draggingOver, setDraggingOver] = useState(false);

  const [chanUrl, setChanUrl] = useState("");
  const [chanBusy, setChanBusy] = useState(false);

  // Search, Filters, Sorting, Bulk Selection
  const [filter, setFilter] = useState("");
  const [statusFilter, setStatusFilter] = useState("all");
  const [dateFilter, setDateFilter] = useState("all");
  const [sortBy, setSortBy] = useState("newest");
  const [selectedJobs, setSelectedJobs] = useState(() => new Set());
  const [selectedStage, setSelectedStage] = useState(() => new Set());

  const [advOpen, setAdvOpen] = useState(false);
  const [vErr, setVErr] = useState("");
  const [toasts, setToasts] = useState([]);
  const [tip, setTip] = useState(0);
  const [confirm, setConfirm] = useState(null);

  const [th, setTh] = useState(() => LS.get("grabber.theme.v2", DEFAULT_THEME_STATE));
  const [prev, setPrev] = useState(null);

  const mqDark = useRef(window.matchMedia ? matchMedia("(prefers-color-scheme: dark)") : null);
  const mqMotion = useRef(window.matchMedia ? matchMedia("(prefers-reduced-motion: reduce)") : null);
  const [osDark, setOsDark] = useState(!!mqDark.current?.matches);
  const [osReducedMotion, setOsReducedMotion] = useState(!!mqMotion.current?.matches);

  const taRef = useRef();
  const searchRef = useRef();
  const lastClipSeen = useRef("");
  const prevStatus = useRef({});
  const prefsRef = useRef({});

  const prefs = settings?.prefs || {
    confirmDel: true,
    nDone: true,
    nFail: true,
    autoDownload: false,
    subfolders: true,
    dupes: "skip",
    dupeCheck: "ask",
    thumbs: true,
    meta: true,
    sleep: true,
    parallel: 3,
    cookiesMode: "none",
    cookies: "none",
    showMenuBar: false,
    interfaceStyle: "compact",
    onboarded: true,
  };
  prefsRef.current = prefs;
  const isMac = cfg.os === "darwin";
  const K = (s) => kbd(s, isMac);

  useEffect(() => {
    const md = mqDark.current;
    const mm = mqMotion.current;
    const fd = (e) => setOsDark(e.matches);
    const fm = (e) => setOsReducedMotion(e.matches);
    md?.addEventListener?.("change", fd);
    mm?.addEventListener?.("change", fm);
    return () => {
      md?.removeEventListener?.("change", fd);
      mm?.removeEventListener?.("change", fm);
    };
  }, []);

  const allThemes = [...PRESETS, ...(th.custom || [])];
  const dark = th.mode === "system" ? osDark : th.mode === "dark";
  const curTheme = allThemes.find((t) => t.id === (dark ? th.darkId : th.lightId)) || PRESETS[dark ? 0 : 12];
  const colors = prev || curTheme.c;

  useEffect(() => {
    applyColors(colors);
    applyVisualSettings(th, prefs.interfaceStyle || "compact", osReducedMotion);
    LS.set("grabber.theme.v2", th);
  }, [colors, th, prefs.interfaceStyle, osReducedMotion]);

  // Persist appearance changes to backend settings so they survive across restarts/profiles
  const appearanceSyncTimer = useRef(null);
  useEffect(() => {
    if (!settings) return;
    clearTimeout(appearanceSyncTimer.current);
    appearanceSyncTimer.current = setTimeout(() => {
      api("/api/settings", { appearance: th }).catch(() => {});
    }, 500);
    return () => clearTimeout(appearanceSyncTimer.current);
  }, [th]);

  const pick = (t) => {
    setPrev(null);
    setTh((x) => ({
      ...x,
      mode: x.mode === "system" && (t.k === "dark") === osDark ? "system" : t.k,
      [t.k === "dark" ? "darkId" : "lightId"]: t.id,
    }));
  };

  const toast = (msg, c) => {
    const id = nextLocalId++;
    setToasts((t) => [...t, { id, msg, c }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), 3400);
  };

  const ask = (msg, onYes) => (prefs.confirmDel ? setConfirm({ msg, onYes }) : onYes());

  const saveSetting = (patch) => api("/api/settings", patch).then(setSettings).catch((e) => setErrors([e.message]));
  const setPref = (k, v) => saveSetting({ prefs: { [k]: v } });

  const refreshSettings = () =>
    api("/api/settings").then((s) => {
      setSettings(s);
      if (s.appearance && Object.keys(s.appearance).length) {
        setTh((local) => ({ ...DEFAULT_THEME_STATE, ...s.appearance, ...local }));
      }
      if (s.prefs && s.prefs.onboarded === false) {
        setModal((m) => m || "onboarding");
      }
      return s;
    });

  const refreshAuxiliary = () => {
    api("/api/queues").then(setQueues).catch(() => {});
    api("/api/schedules").then(setSchedules).catch(() => {});
    api("/api/notifications").then(setNotifications).catch(() => {});
  };

  const refreshStorage = (dir) => {
    api(`/api/storage?dir=${encodeURIComponent(dir || "")}`).then(setStorage).catch(() => {});
  };

  useEffect(() => {
    api("/api/config").then((c) => { setCfg(c); setOnline(true); }).catch(() => setOnline(false));
    refreshSettings().then((s) => {
      setSaveDir(s.dir || "");
      refreshStorage(s.dir || "");
    }).catch(() => {});
    refreshAuxiliary();

    const t = setInterval(() => {
      api("/api/jobs")
        .then((js) => {
          setJobs(js);
          setOnline(true);
          const totalSpd = js.filter((j) => j.status === "downloading").reduce((a, b) => a + (b.speedBytes || 0), 0);
          setSpeedHistory((hist) => [...hist.slice(1), totalSpd]);
          let statusChanged = false;
          js.forEach((j) => {
            const p = prevStatus.current[j.id];
            if (p && p !== j.status) {
              statusChanged = true;
              if (j.status === "done" && prefsRef.current.nDone) toast(`Completed: ${j.title}`, "var(--success)");
              if (j.status === "error" && prefsRef.current.nFail) toast(`Failed: ${j.title}`, "var(--danger)");
            }
            prevStatus.current[j.id] = j.status;
          });
          if (statusChanged) {
            api("/api/notifications").then(setNotifications).catch(() => {});
            refreshStorage(saveDir);
          }
        })
        .catch(() => setOnline(false));
    }, 800);

    const auxTimer = setInterval(() => {
      refreshAuxiliary();
      refreshStorage(saveDir);
    }, 8000);

    const tipTimer = setInterval(() => setTip((x) => x + 1), 9000);
    return () => {
      clearInterval(t);
      clearInterval(auxTimer);
      clearInterval(tipTimer);
    };
  }, []);

  // Optional Clipboard Monitor
  useEffect(() => {
    if (!prefs.clipboardMonitor) return;
    const id = setInterval(async () => {
      if (document.hidden) return;
      try {
        const { text: clip } = await api("/api/clipboard");
        if (!clip || clip === lastClipSeen.current) return;
        const found = extractUrls(clip);
        if (found.length > 0 && (found[0].includes("youtu") || found[0].includes("spotify") || found[0].includes("vimeo") || found[0].includes("twitch") || /^https?:\/\//i.test(found[0]))) {
          lastClipSeen.current = clip;
          setClipboardBanner(found);
        }
      } catch {}
    }, 2600);
    return () => clearInterval(id);
  }, [prefs.clipboardMonitor]);

  // Global Drag-and-Drop URL interception (prevents browser/webview navigation)
  useEffect(() => {
    let dragCounter = 0;
    const onDragEnter = (e) => {
      e.preventDefault();
      e.stopPropagation();
      dragCounter++;
      setDraggingOver(true);
    };
    const onDragOver = (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
    };
    const onDragLeave = (e) => {
      e.preventDefault();
      e.stopPropagation();
      dragCounter = Math.max(0, dragCounter - 1);
      if (dragCounter === 0) setDraggingOver(false);
    };
    const onDrop = (e) => {
      e.preventDefault();
      e.stopPropagation();
      dragCounter = 0;
      setDraggingOver(false);
      const dt = e.dataTransfer;
      if (!dt) return;
      const raw = dt.getData("text/uri-list") || dt.getData("text/plain") || dt.getData("text/html") || "";
      const urls = extractUrls(raw);
      if (urls.length > 0) {
        analyzeUrls(urls);
      } else {
        toast("Dropped content did not contain a supported URL", "var(--warning)");
      }
    };
    window.addEventListener("dragenter", onDragEnter);
    window.addEventListener("dragover", onDragOver);
    window.addEventListener("dragleave", onDragLeave);
    window.addEventListener("drop", onDrop);
    return () => {
      window.removeEventListener("dragenter", onDragEnter);
      window.removeEventListener("dragover", onDragOver);
      window.removeEventListener("dragleave", onDragLeave);
      window.removeEventListener("drop", onDrop);
    };
  }, [settings, saveDir]);

  const update = (id, patch) => setItems((xs) => xs.map((x) => (x.id === id ? { ...x, ...patch } : x)));
  const remove = (id) => {
    setItems((xs) => xs.filter((x) => x.id !== id));
    setSelectedStage((s) => { const n = new Set(s); n.delete(id); return n; });
  };

  const analyzeUrls = (urls, playlistModeOverride) => {
    if (!urls.length || parsing) return;
    if (urls.length === 1 && SPOTIFY_RE.test(urls[0])) {
      setView("spotify");
      toast("Spotify link detected — open Spotify DL to review matches");
      return;
    }
    if (!playlistModeOverride) {
      const combined = urls.find((u) => isCombinedVideoPlaylistUrl(u));
      if (combined) {
        setCombinedPrompt({ urls, combinedUrl: combined });
        return;
      }
    }
    const channels = urls.filter((u) => CHANNEL_RE.test(u));
    if (channels.length) {
      setPending({ urls, channels, idx: 0, opts: {}, cur: { content: "videos", days: 0, limit: 30 }, playlistMode: playlistModeOverride });
    } else {
      runParse(urls, {}, playlistModeOverride);
    }
  };

  const startParse = () => {
    const urls = extractUrls(text);
    if (!urls.length || parsing) {
      if (text.trim()) setVErr("Enter valid http(s):// or Spotify links.");
      return;
    }
    setVErr("");
    setModal(null);
    analyzeUrls(urls);
  };

  const confirmChannel = () => {
    const opts = { ...pending.opts, [pending.channels[pending.idx]]: pending.cur };
    if (pending.idx + 1 < pending.channels.length) {
      setPending({ ...pending, idx: pending.idx + 1, opts, cur: { content: "videos", days: 0, limit: 30 } });
    } else {
      const { urls, playlistMode } = pending;
      setPending(null);
      runParse(urls, opts, playlistMode);
    }
  };

  const existingIdSet = useMemo(() => {
    const s = new Set();
    jobs.forEach((j) => s.add(j.videoId || j.canonicalUrl || j.url));
    items.forEach((it) => s.add(it.videoId || it.canonicalUrl || it.url));
    return s;
  }, [jobs, items]);

  const runParse = async (urls, channel, playlistMode) => {
    setParsing(true);
    setErrors([]);
    try {
      const results = await api("/api/metadata", { urls, channel, playlistMode, streamOptions: streamOpts });
      const fresh = [];
      const errs = [];
      let sawPlaylist = false;

      results.forEach((r) => {
        if (r.error) {
          errs.push(r.errorHint ? `${r.url}: ${r.error} — ${r.errorHint}` : `${r.url}: ${r.error}`);
          return;
        }
        if (r.isPlaylist) sawPlaylist = true;
        const group = {
          id: `g${nextLocalId++}`,
          isPlaylist: !!r.isPlaylist,
          playlistTitle: r.playlistTitle || "Playlist",
          playlistThumbnail: r.playlistThumbnail || null,
          playlistCount: r.playlistCount || r.videos?.length || 0,
          uploader: r.uploader || "",
        };
        (r.videos || []).forEach((v) => {
          const isEngine = v.engine === "hls" || v.engine === "direct";
          // streams list ONLY the qualities found in their playlist; nothing is invented
          const qualities = isEngine ? v.qualityOptions || ["Best available"] : buildQualities(v.heights);
          const d = settings?.defaults || {};
          const sp = v.source === "spotify";
          const engineQuality = isEngine ? (qualities.includes(d.quality) ? d.quality : qualities[0]) : null;
          fresh.push(
            normalize({
              ...(isEngine ? { engine: v.engine, streamInfo: v.stream, container: "auto", streamHeaders: { referer: streamOpts.referer.trim(), userAgent: streamOpts.userAgent.trim() } } : {}),
              id: nextLocalId++,
              group,
              videoId: v.id,
              canonicalUrl: v.canonicalUrl || v.url,
              url: v.url,
              title: v.title || v.url,
              uploader: v.uploader || r.uploader,
              thumbnail: v.thumbnail,
              duration: v.duration,
              source: v.source,
              qualities,
              quality: isEngine ? engineQuality : pickQuality(qualities, d.quality || "1080p"),
              vformat: sp ? "none" : d.vformat || "mp4",
              aformat: d.aformat || "aac",
              abitrate: d.abitrate || "high",
              folder: r.isPlaylist ? v.playlist || r.playlistTitle || "" : "",
              playlistTitle: r.isPlaylist ? r.playlistTitle || v.playlist || "" : undefined,
              queueId: "default",
              priority: "normal",
            }),
          );
        });
      });

      if (sawPlaylist || urls.some(isPurePlaylistUrl)) {
        setView("playlists");
      }

      if (fresh.length) {
        const dupeCount = fresh.filter((f) => existingIdSet.has(f.videoId || f.canonicalUrl || f.url)).length;
        if (prefs.autoDownload) {
          const r = await api("/api/jobs", {
            items: send(fresh),
            dir: saveDir,
            skipDuplicates: prefs.dupeCheck === "skip",
          });
          toast(`Started ${r.count} download(s)${r.skippedDuplicates?.length ? ` (${r.skippedDuplicates.length} duplicate skipped)` : ""}`, "var(--success)");
        } else {
          const toAdd =
            prefs.dupeCheck === "skip"
              ? fresh.filter((f) => !existingIdSet.has(f.videoId || f.canonicalUrl || f.url))
              : fresh;
          setItems((xs) => [...xs, ...toAdd]);
          if (dupeCount > 0 && prefs.dupeCheck === "ask") {
            toast(`Added ${toAdd.length} item(s). ${dupeCount} duplicate(s) detected — use Remove Duplicates to review.`, "var(--warning)");
          } else {
            toast(`Loaded ${toAdd.length} item${toAdd.length > 1 ? "s" : ""}`, "var(--success)");
          }
        }
      }
      setErrors(errs);
      if (!errs.length) setText("");
    } catch (e) {
      setErrors([`Could not reach Grabber backend: ${e.message}`]);
    } finally {
      setParsing(false);
    }
  };

  const browse = async () => {
    try {
      const { path } = await api("/api/browse", {});
      if (path) {
        setSaveDir(path);
        saveSetting({ dir: path });
        refreshStorage(path);
      }
    } catch (e) {
      setErrors([e.message]);
    }
  };

  const setAll = (patch) =>
    setItems((xs) =>
      xs.map((x) => {
        const p = { ...patch };
        if (x.engine) return x; // streams keep the qualities their playlist really offers
        if (p.quality) p.quality = pickQuality(x.qualities, p.quality);
        if (x.source === "spotify") {
          delete p.vformat;
          delete p.quality;
        }
        return normalize({ ...x, ...p });
      }),
    );

  const send = (list) =>
    list.map(({ url, canonicalUrl, videoId, title, uploader, thumbnail, duration, source, vformat, aformat, quality, abitrate, folder, playlistTitle, queueId, priority, estimatedBytes, engine, container, streamHeaders }) => ({
      url,
      canonicalUrl,
      videoId,
      title,
      uploader,
      thumbnail,
      duration,
      source,
      vformat,
      aformat,
      quality,
      abitrate,
      folder,
      playlistTitle,
      queueId,
      priority,
      estimatedBytes,
      engine,
      container,
      streamHeaders,
    }));

  const downloadAll = async () => {
    try {
      const r = await api("/api/jobs", {
        items: send(items),
        dir: saveDir,
        skipDuplicates: prefs.dupeCheck === "skip",
      });
      setItems([]);
      setSelectedStage(new Set());
      toast(`Queued ${r.count} download(s)`, "var(--success)");
    } catch (e) {
      setErrors([e.message]);
    }
  };

  const retry = async (j) => {
    try {
      await api("/api/jobs/action", { action: "retry", id: j.id });
      toast("Retrying download…");
    } catch (e) {
      setErrors([e.message]);
    }
  };

  const openJob = (j, mode) => api("/api/open", { id: j.id, mode }).catch((e) => toast(e.message, "var(--danger)"));
  const bulk = (action, ids, extra = {}) => api("/api/jobs/action", { action, ids, ...extra }).catch(() => {});

  const addChannel = async () => {
    setChanBusy(true);
    setErrors([]);
    try {
      await api("/api/channels", { url: chanUrl });
      setChanUrl("");
      await refreshSettings();
      toast("Channel followed", "var(--success)");
    } catch (e) {
      setErrors([e.message]);
    }
    setChanBusy(false);
  };

  // Smart Paste Link: automatically reads clipboard and analyzes supported URLs!
  const smartPasteLink = async (forceOpenModal = false) => {
    if (forceOpenModal) {
      setModal("add");
      setTimeout(() => taRef.current?.focus(), 50);
      return;
    }
    let clip = "";
    // WKWebView (macOS) shows a "Paste" popup for navigator.clipboard, so use the native clipboard there.
    if (!isMac) {
      try {
        clip = await navigator.clipboard.readText();
      } catch {}
    }
    if (!clip) {
      try {
        clip = (await api("/api/clipboard")).text || "";
      } catch {}
    }
    const urls = extractUrls(clip);
    if (urls.length > 0) {
      lastClipSeen.current = clip.trim();
      toast(`Found ${urls.length} link(s) in clipboard — analyzing…`);
      analyzeUrls(urls);
    } else {
      toast("No valid link in clipboard — paste or enter a URL below", "var(--warning)");
      setModal("add");
      setTimeout(() => taRef.current?.focus(), 50);
    }
  };

  const setFormatMode = (m) => {
    if (m === "playlist") return setView("playlists");
    const d = settings?.defaults || {};
    const patch =
      m === "audio"
        ? { vformat: "none", aformat: d.aformat === "none" ? "mp3" : d.aformat }
        : { vformat: d.vformat === "none" ? "mp4" : d.vformat, aformat: d.aformat === "mp3" ? "aac" : d.aformat };
    saveSetting({ defaults: patch });
    setAll(patch);
  };

  const setVideoFmt = (vf) => {
    const d = settings?.defaults || {};
    const af = vf !== "none" && d.aformat === "mp3" ? "aac" : vf === "webm" && d.aformat === "aac" ? "opus" : d.aformat;
    saveSetting({ defaults: { vformat: vf, aformat: af } });
    setAll({ vformat: vf, aformat: af });
  };

  const setQuality = (q) => {
    if (q === "audio") return setFormatMode("audio");
    saveSetting({ defaults: { quality: q } });
    setAll({ quality: q });
  };

  const setDevice = (k) => {
    setDev(k);
    if (k.startsWith("cp_")) {
      const cp = (settings?.customPresets || []).find((x) => x.id === k);
      if (cp) {
        const p = { vformat: cp.vformat, aformat: cp.aformat, quality: cp.quality, abitrate: cp.abitrate };
        saveSetting({ defaults: p });
        setAll(p);
        toast(`Preset: ${cp.name}`);
      }
      return;
    }
    const p = DEVICES[k]?.[1];
    if (p) {
      saveSetting({ defaults: p });
      setAll(p);
      toast(`Preset: ${DEVICES[k][0]}`);
    }
  };

  // Duplicate Finder for Staging + Jobs
  const findDuplicates = () => {
    const map = new Map();
    const pushEntry = (kind, obj) => {
      const key = obj.videoId || obj.canonicalUrl || obj.url;
      if (!map.has(key)) map.set(key, []);
      map.get(key).push({ kind, item: obj });
    };
    items.forEach((x) => pushEntry("staged", x));
    jobs.forEach((j) => pushEntry("job", j));
    return [...map.entries()].filter(([, arr]) => arr.length > 1).map(([key, entries]) => ({ key, entries }));
  };

  const openDuplicateReview = () => {
    const groups = findDuplicates();
    if (!groups.length) {
      toast("No duplicate links or downloads found", "var(--success)");
      return;
    }
    // Pre-select the first entry to keep per group
    const keepMap = {};
    groups.forEach((g) => {
      const preferred = g.entries.find((e) => e.kind === "job" && e.item.status === "done") || g.entries[0];
      keepMap[g.key] = `${preferred.kind}:${preferred.item.id}`;
    });
    setDupeModal({ groups, keepMap });
  };

  const applyDuplicateCleanup = async () => {
    if (!dupeModal) return;
    const removeStageIds = new Set();
    const removeJobIds = [];
    dupeModal.groups.forEach((g) => {
      const keepKey = dupeModal.keepMap[g.key];
      g.entries.forEach((e) => {
        if (`${e.kind}:${e.item.id}` !== keepKey) {
          if (e.kind === "staged") removeStageIds.add(e.item.id);
          else if (e.item.status !== "done") removeJobIds.push(e.item.id);
          else {
            // For completed jobs, remove only the job record, NEVER delete files on disk
            removeJobIds.push(e.item.id);
          }
        }
      });
    });
    if (removeStageIds.size) setItems((xs) => xs.filter((x) => !removeStageIds.has(x.id)));
    if (removeJobIds.length) await bulk("remove", removeJobIds);
    setDupeModal(null);
    toast("Duplicates cleaned up (existing files on disk preserved)", "var(--success)");
  };

  // Filtered + Sorted Jobs & Staged Items
  const lc = filter.toLowerCase();
  const match = (x) =>
    !lc ||
    (x.title || "").toLowerCase().includes(lc) ||
    (x.uploader || "").toLowerCase().includes(lc) ||
    (x.url || "").toLowerCase().includes(lc);

  const hasV = (x) => x.vformat !== "none";
  const hasA = (x) => x.aformat !== "none" && x.vformat === "none";
  const isPlaylistItem = (x) => Boolean(x.group?.isPlaylist || x.playlistTitle || x.folder);

  const vis = {
    home: () => true,
    all: () => true,
    video: hasV,
    audio: hasA,
    playlists: isPlaylistItem,
  };

  const qItems = items.filter((x) => (vis[view] ? vis[view](x) : false) && match(x));
  const jItems = useMemo(() => {
    const now = Date.now();
    const list = jobs.filter((j) => {
      if (!(vis[view] ? vis[view](j) : false)) return false;
      if (!match(j)) return false;
      if (statusFilter !== "all" && j.status !== statusFilter) return false;
      if (dateFilter === "today" && now - (j.createdAt || 0) > 86400000) return false;
      if (dateFilter === "7d" && now - (j.createdAt || 0) > 7 * 86400000) return false;
      if (dateFilter === "30d" && now - (j.createdAt || 0) > 30 * 86400000) return false;
      return true;
    });
    return [...list].sort((a, b) => {
      if (sortBy === "name") return (a.title || "").localeCompare(b.title || "");
      if (sortBy === "size") return (b.actual?.size || b.totalBytes || b.estimatedBytes || 0) - (a.actual?.size || a.totalBytes || a.estimatedBytes || 0);
      if (sortBy === "status") return (a.status || "").localeCompare(b.status || "");
      if (sortBy === "priority") {
        const r = { high: 3, normal: 2, low: 1 };
        return (r[b.priority] || 2) - (r[a.priority] || 2);
      }
      return (b.createdAt || 0) - (a.createdAt || 0);
    });
  }, [jobs, view, filter, statusFilter, dateFilter, sortBy]);

  // Keyboard shortcuts
  useEffect(() => {
    const onKey = (e) => {
      const tag = document.activeElement?.tagName;
      const typing = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";

      if (e.key === "Escape") {
        setModal(null);
        setMenu(null);
        setCtxMenu(null);
        setCombinedPrompt(null);
        setDupeModal(null);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") {
        e.preventDefault();
        smartPasteLink(true);
      } else if ((e.ctrlKey || e.metaKey) && e.key === ",") {
        e.preventDefault();
        setTab("general");
        setModal("settings");
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        searchRef.current?.focus();
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "v" && !typing) {
        e.preventDefault();
        smartPasteLink(false);
      } else if ((e.ctrlKey || e.metaKey) && e.key === "Enter" && items.length > 0 && !typing) {
        e.preventDefault();
        downloadAll();
      } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        if (selectedJobs.size) bulk("pause", [...selectedJobs]);
        else bulk("pause");
      } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "r") {
        e.preventDefault();
        if (selectedJobs.size) bulk("resume", [...selectedJobs]);
        else bulk("resume");
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a" && !typing && jItems.length > 0) {
        e.preventDefault();
        setSelectedJobs(new Set(jItems.map((j) => j.id)));
      } else if (e.key === "Delete" && !typing && selectedJobs.size > 0) {
        e.preventDefault();
        const ids = [...selectedJobs];
        ask(`Remove ${ids.length} selected download(s)?`, () => {
          bulk("remove", ids);
          setSelectedJobs(new Set());
        });
      }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [items, jItems, selectedJobs, prefs.confirmDel]);

  const unreadNotifs = notifications.filter((n) => !n.read).length;
  const counts = {
    all: items.length + jobs.length,
    video: items.filter(hasV).length + jobs.filter(hasV).length,
    audio: items.filter(hasA).length + jobs.filter(hasA).length,
    playlists: items.filter(isPlaylistItem).length + jobs.filter(isPlaylistItem).length,
    channels: settings?.channels.length || 0,
    queues: queues.length,
    scheduled: schedules.filter((s) => s.enabled).length,
    history: jobs.filter((j) => j.status === "done").length,
    notifications: unreadNotifs,
  };

  const groups = [];
  qItems.forEach((v) => {
    const l = groups[groups.length - 1];
    l && l.g.id === v.group.id ? l.vs.push(v) : groups.push({ g: v.group, vs: [v] });
  });

  const running = jobs.some((j) => j.status === "downloading" || j.status === "queued");
  const anyPaused = jobs.some((j) => j.status === "paused");
  const anyDone = jobs.some((j) => j.status === "done" || j.status === "error");
  const activeCount = jobs.filter((j) => j.status === "downloading").length;
  const combinedSpeedBps = jobs.filter((j) => j.status === "downloading").reduce((a, b) => a + (b.speedBytes || 0), 0);

  const openRowContextMenu = (e, j) => {
    const itemsList = [];
    if (j.status === "downloading" || j.status === "queued") {
      itemsList.push({ label: "Pause", icon: "pause", onClick: () => bulk("pause", [j.id]) });
    }
    if (j.status === "paused") {
      itemsList.push({ label: "Resume", icon: "play", onClick: () => bulk("resume", [j.id]) });
    }
    if (j.status === "error") {
      itemsList.push({ label: "Retry Download", icon: "retry", onClick: () => retry(j) });
    }
    if (j.status === "done" && !j.fileMissing) {
      itemsList.push({ label: "Open File", icon: "play", onClick: () => openJob(j, "file") });
      itemsList.push({ label: "Open Containing Folder", icon: "folder", onClick: () => openJob(j, "folder") });
    }
    itemsList.push("-");
    itemsList.push({ label: "Priority: High", icon: "flag", onClick: () => bulk("set-priority", [j.id], { priority: "high" }) });
    itemsList.push({ label: "Priority: Normal", icon: "flag", onClick: () => bulk("set-priority", [j.id], { priority: "normal" }) });
    itemsList.push({ label: "Priority: Low", icon: "flag", onClick: () => bulk("set-priority", [j.id], { priority: "low" }) });
    itemsList.push("-");
    itemsList.push({ label: "Copy Source URL", icon: "copy", onClick: () => navigator.clipboard?.writeText(j.url).then(() => toast("URL copied")) });
    itemsList.push({ label: "Download Details", icon: "info", onClick: () => setModal({ detail: j }) });
    itemsList.push({
      label: j.status === "done" ? "Remove from List" : "Cancel & Remove",
      icon: "trash",
      danger: true,
      onClick: () => ask("Remove this download?", () => bulk("remove", [j.id])),
    });
    setCtxMenu({ x: e.clientX, y: e.clientY, items: itemsList });
  };

  const act = (k) => {
    setMenu(null);
    ({
      pasteAnalyze: () => smartPasteLink(false),
      add: () => smartPasteLink(true),
      folder: () => api("/api/open", { mode: "folder" }).catch((e) => toast(e.message, "var(--danger)")),
      settings: () => { setTab("general"); setModal("settings"); },
      quit: () =>
        setConfirm({
          msg: "Quit Grabber completely? Active downloads will stop.",
          onYes: () =>
            api("/api/quit", {}).catch(() => {}).finally(() => {
              document.body.innerHTML = '<div style="height:100%;display:grid;place-items:center;font:16px system-ui;color:#999;background:#111">Grabber has exited. You can close this window.</div>';
            }),
        }),
      selAll: () => setSelectedJobs(new Set(jItems.map((j) => j.id))),
      pauseSel: () => (selectedJobs.size ? bulk("pause", [...selectedJobs]) : bulk("pause")),
      resumeSel: () => (selectedJobs.size ? bulk("resume", [...selectedJobs]) : bulk("resume")),
      dupes: openDuplicateReview,
      clearDone: () => bulk("clear-done"),
      side: () => setCol((c) => !c),
      styleSimple: () => setPref("interfaceStyle", "simple"),
      stylePremium: () => setPref("interfaceStyle", "premium"),
      styleCompact: () => setPref("interfaceStyle", "compact"),
      theme: () => { setTab("appearance"); setModal("settings"); },
      compact: () => setTh((x) => ({ ...x, density: x.density === "compact" ? "comfortable" : "compact" })),
      refresh: () => { refreshSettings(); refreshAuxiliary(); refreshStorage(saveDir); toast("Refreshed"); },
      queues: () => setView("queues"),
      scheduled: () => setView("scheduled"),
      library: () => setView("library"),
      spotify: () => setView("spotify"),
      chans: () => setView("channels"),
      notifs: () => setView("notifications"),
      docs: () => setModal("docs"),
      keys: () => setModal("keys"),
      onboard: () => setModal("onboarding"),
      about: () => setModal("about"),
    })[k]?.();
  };

  const M = {
    File: [
      ["Paste & Analyze Link", "pasteAnalyze", "Ctrl+V"],
      ["Add URL(s)…", "add", "Ctrl+N"],
      ["Open Downloads Folder", "folder"],
      "-",
      ["Settings", "settings", "Ctrl+,"],
      "-",
      ["Quit Completely", "quit"],
    ],
    Edit: [
      ["Select All Downloads", "selAll", "Ctrl+A"],
      ["Pause Selected / All", "pauseSel", "Ctrl+Shift+P"],
      ["Resume Selected / All", "resumeSel", "Ctrl+Shift+R"],
      "-",
      ["Remove Duplicates…", "dupes"],
      ["Clear Finished", "clearDone"],
    ],
    View: [
      ["Toggle Sidebar", "side"],
      "-",
      [`${prefs.interfaceStyle === "compact" ? "✓ " : ""}Compact Manager`, "styleCompact"],
      [`${prefs.interfaceStyle === "premium" ? "✓ " : ""}Premium & Elegant`, "stylePremium"],
      [`${prefs.interfaceStyle === "simple" ? "✓ " : ""}Simple & Clean`, "styleSimple"],
      "-",
      ["Appearance & Themes…", "theme"],
      [`${th.density === "compact" ? "✓ " : ""}Compact Density`, "compact"],
      ["Refresh", "refresh"],
    ],
    Tools: [
      ["Download Queues", "queues"],
      ["Download Scheduler", "scheduled"],
      ["Media Library", "library"],
      ["Spotify DL", "spotify"],
      ["Channels & Subscriptions", "chans"],
      ["Notification Center", "notifs"],
    ],
    Help: [
      ["Grabber Quick Guide", "docs"],
      ["Keyboard Shortcuts", "keys"],
      ["First-Launch Setup Wizard", "onboard"],
      "-",
      ["About Grabber", "about"],
    ],
  };

  const title = (NAV.find((n) => n[0] === view) || [])[1] || "Grabber";
  const themeProps = { th, setTh, all: allThemes, cur: curTheme, colors, pick, prev, setPrev, toast, osDark };
  const isCompactStyle = (prefs.interfaceStyle || "compact") === "compact";
  const isListView = ["home", "all", "video", "audio", "playlists"].includes(view);

  const EMPTY = {
    home: ["download", "Ready to grab", "Click Paste Link, press Ctrl+V, or drop any video/playlist link anywhere in Grabber.", "Paste Link", () => smartPasteLink(false)],
    all: ["download", "No downloads yet", "Paste a video, playlist, or channel link to get started.", "Paste Link", () => smartPasteLink(false)],
    video: ["film", "No video downloads", "Video downloads will appear here.", "Add Link", () => smartPasteLink(true)],
    audio: ["music", "No audio downloads", "Choose an audio format or use Spotify DL to queue audio.", "Add Link", () => smartPasteLink(true)],
    playlists: ["list", "No playlists", "Paste a playlist URL to load its title, thumbnail, and tracks.", "Add Playlist Link", () => smartPasteLink(true)],
  };

  const allVisibleSelected = jItems.length > 0 && jItems.every((j) => selectedJobs.has(j.id));
  const toggleSelectAll = () => {
    if (allVisibleSelected) setSelectedJobs(new Set());
    else setSelectedJobs(new Set(jItems.map((j) => j.id)));
  };

  const dupeCountTotal = findDuplicates().length;

  return (
    <div className={"app" + (prefs.showMenuBar ? " has-menubar" : "")} onMouseDown={() => setMenu(null)}>
      {prefs.showMenuBar && (
        <div className="menubar" onMouseDown={(e) => e.stopPropagation()}>
          <div className="brand">
            <span style={{ width: 20, height: 20, display: "inline-block" }}><Logo /></span>
            Grabber <small>v{cfg.version || "2.0"}</small>
          </div>
          {MENUS.map((m) => (
            <div key={m} style={{ position: "relative" }}>
              <button type="button" className={"mb" + (menu === m ? " on" : "")} onClick={() => setMenu(menu === m ? null : m)} onMouseEnter={() => menu && setMenu(m)}>
                {m}
              </button>
              {menu === m && (
                <div className="dd">
                  {M[m].map((it, k) =>
                    it === "-" ? (
                      <div key={k} className="dsep" />
                    ) : (
                      <button key={k} type="button" className="di" onClick={() => act(it[1])}>
                        <span>{it[0]}</span>
                        {it[2] && <i>{K(it[2])}</i>}
                      </button>
                    ),
                  )}
                </div>
              )}
            </div>
          ))}
        </div>
      )}

      <div className="toolbar">
        {!prefs.showMenuBar && (
          <div className="brand" style={{ marginRight: 4 }} title="Grabber 2.0">
            <span style={{ width: 22, height: 22, display: "inline-block" }}><Logo /></span>
            <span>Grabber</span>
          </div>
        )}

        <button type="button" className="btn pri" onClick={() => smartPasteLink(false)} title={K("Read clipboard & analyze URL (Ctrl+V)")}>
          <I n="clip" s={15} /> Paste Link
        </button>

        {!isCompactStyle && (
          <button type="button" className="btn" onClick={() => smartPasteLink(true)} title={K("Open URL input dialog (Ctrl+N)")}>
            <I n="plus" s={15} /> Add URL
          </button>
        )}

        <TS l="Mode">
          <select
            className="tsel"
            value={settings?.defaults.vformat === "none" ? "audio" : "video"}
            onChange={(e) => setFormatMode(e.target.value)}
          >
            <option value="video">Video</option>
            <option value="audio">Audio</option>
            <option value="playlist">Playlist</option>
          </select>
        </TS>

        <TS l="Quality">
          <select
            className="tsel"
            value={settings?.defaults.vformat === "none" ? "audio" : settings?.defaults.quality || "1080p"}
            onChange={(e) => setQuality(e.target.value)}
          >
            {TOOLBAR_QUALITIES.map(([k, l]) => <option key={k} value={k}>{l}</option>)}
          </select>
        </TS>

        <TS l="Format">
          {settings?.defaults.vformat === "none" ? (
            <select
              className="tsel"
              value={settings?.defaults.aformat || "mp3"}
              onChange={(e) => {
                saveSetting({ defaults: { aformat: e.target.value } });
                setAll({ aformat: e.target.value });
              }}
            >
              {AUDIO_FORMATS.map((f) => <option key={f} value={f}>{FORMAT_LABEL[f]}</option>)}
            </select>
          ) : (
            <select
              className="tsel"
              value={settings?.defaults.vformat || "mp4"}
              onChange={(e) => setVideoFmt(e.target.value)}
            >
              {VIDEO_FORMATS.map((f) => <option key={f} value={f}>{FORMAT_LABEL[f]}</option>)}
            </select>
          )}
        </TS>

        {!isCompactStyle && (
          <TS l="Preset">
            <select className="tsel" value={dev} onChange={(e) => setDevice(e.target.value)}>
              {Object.entries(DEVICES).map(([k, [l]]) => <option key={k} value={k}>{l}</option>)}
              {(settings?.customPresets || []).map((cp) => <option key={cp.id} value={cp.id}>{cp.name}</option>)}
            </select>
          </TS>
        )}

        <div className="path" title={saveDir || cfg.defaultDir}>
          <span className="pl">Save to</span>
          <span><bdi>{saveDir || cfg.defaultDir || "Default folder"}</bdi></span>
          <button type="button" className="btn gh" style={{ height: 24, padding: "0 8px" }} onClick={browse}>
            <I n="folder" s={14} /> Browse
          </button>
        </div>

        <Toggle
          on={!!prefs.autoDownload}
          set={(v) => setPref("autoDownload", v)}
          label={isCompactStyle ? "Auto" : "Auto Download"}
          title="Automatically start downloading links after analysis"
        />

        <button type="button" className="btn gh ib" title="Notifications" onClick={() => setView("notifications")} style={{ position: "relative" }}>
          <I n="bell" />
          {unreadNotifs > 0 && <span className="badge-dot">{unreadNotifs}</span>}
        </button>

        <button type="button" className="btn ib" title={K("Settings (Ctrl+,)")} onClick={() => { setTab("general"); setModal("settings"); }}>
          <I n="gear" />
        </button>
      </div>

      <div className="body">
        <aside className={"side" + (col ? " col" : "")}>
          <button type="button" className="ni" title="Collapse/Expand sidebar" onClick={() => setCol(!col)}>
            <I n="panel" />
            <span>Collapse</span>
          </button>
          <div className="nsep" />
          {NAV.map((n, i) =>
            n === "-" ? (
              <div className="nsep" key={i} />
            ) : (
              <button
                key={n[0]}
                type="button"
                className={"ni" + (view === n[0] ? " on" : "")}
                title={col ? n[1] : ""}
                onClick={() => setView(n[0])}
              >
                <I n={n[2]} />
                <span>{n[1]}</span>
                {counts[n[0]] > 0 && <b>{counts[n[0]]}</b>}
              </button>
            ),
          )}
          <div className="grow" />
          <button type="button" className="ni" title="Settings" onClick={() => { setTab("general"); setModal("settings"); }}>
            <I n="gear" />
            <span>Settings</span>
          </button>
        </aside>

        <main className="main">
          <div className="head">
            <h1>{title}</h1>

            {isListView && (
              <>
                <label className="search">
                  <I n="search" s={14} />
                  <input ref={searchRef} placeholder="Search title, channel…" value={filter} onChange={(e) => setFilter(e.target.value)} />
                </label>

                <select className="sel" value={statusFilter} onChange={(e) => setStatusFilter(e.target.value)} title="Filter by status">
                  <option value="all">All statuses</option>
                  <option value="downloading">Downloading</option>
                  <option value="queued">Waiting</option>
                  <option value="paused">Paused</option>
                  <option value="done">Completed</option>
                  <option value="error">Failed</option>
                </select>

                {!isCompactStyle && (
                  <select className="sel" value={dateFilter} onChange={(e) => setDateFilter(e.target.value)} title="Filter by date">
                    <option value="all">All dates</option>
                    <option value="today">Today</option>
                    <option value="7d">Last 7 days</option>
                    <option value="30d">Last 30 days</option>
                  </select>
                )}

                <select className="sel" value={sortBy} onChange={(e) => setSortBy(e.target.value)} title="Sort downloads">
                  <option value="newest">Sort: Newest</option>
                  <option value="name">Sort: Name</option>
                  <option value="size">Sort: Size</option>
                  <option value="status">Sort: Status</option>
                  <option value="priority">Sort: Priority</option>
                </select>

                {dupeCountTotal > 0 && (
                  <button type="button" className="btn" onClick={openDuplicateReview} title="Review and clean duplicate entries">
                    <I n="shield" s={14} /> Remove Duplicates ({dupeCountTotal})
                  </button>
                )}

                {running && <button type="button" className="btn" onClick={() => bulk("pause")}><I n="pause" /> Pause All</button>}
                {anyPaused && <button type="button" className="btn" onClick={() => bulk("resume")}><I n="play" /> Resume All</button>}
                {anyDone && <button type="button" className="btn" onClick={() => bulk("clear-done")}>Clear Finished</button>}
              </>
            )}
          </div>

          <div className="scroll pg" key={view}>
            {clipboardBanner && (
              <div className="notice-box info-box" style={{ display: "flex", alignItems: "center", gap: 10, marginBottom: 10 }}>
                <I n="clip" />
                <div style={{ flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  <b>Link detected in clipboard:</b> {clipboardBanner[0]}
                </div>
                <button
                  type="button"
                  className="btn pri"
                  onClick={() => {
                    const u = clipboardBanner;
                    setClipboardBanner(null);
                    analyzeUrls(u);
                  }}
                >
                  Analyze
                </button>
                <button type="button" className="btn gh ib" onClick={() => setClipboardBanner(null)}>
                  <I n="x" />
                </button>
              </div>
            )}

            {errors.length > 0 && (
              <div className="row" style={{ gridTemplateColumns: "auto 1fr auto", borderColor: "var(--danger)", color: "var(--danger)" }}>
                <I n="alert" />
                <div style={{ wordBreak: "break-word" }}>{errors.map((e, i) => <div key={i}>{e}</div>)}</div>
                <button type="button" className="btn gh ib" onClick={() => setErrors([])}><I n="x" /></button>
              </div>
            )}

            {parsing && (
              <div className="row" style={{ gridTemplateColumns: "auto 1fr" }}>
                <I n="loader" className="spin" />
                <span>Analyzing link & retrieving metadata…</span>
              </div>
            )}

            {view === "home" && (
              <DashboardPanel
                jobs={jobs}
                queues={queues}
                storage={storage}
                speedHistory={speedHistory}
                compactStyle={isCompactStyle}
                onNavigate={setView}
                onOpenSettings={(t) => { setTab(t); setModal("settings"); }}
              />
            )}

            {view === "channels" && (
              <>
                <div style={{ display: "flex", gap: 8, marginBottom: 12, flexWrap: "wrap" }}>
                  <input
                    className="inp"
                    style={{ flex: 1 }}
                    value={chanUrl}
                    onChange={(e) => setChanUrl(e.target.value)}
                    onKeyDown={(e) => e.key === "Enter" && chanUrl.trim() && addChannel()}
                    placeholder="https://youtube.com/@channel"
                  />
                  <button type="button" className="btn pri" disabled={chanBusy || !chanUrl.trim()} onClick={addChannel}>
                    {chanBusy && <I n="loader" className="spin" />} Follow Channel
                  </button>
                  {settings?.channels?.length > 0 && (
                    <button
                      type="button"
                      className="btn"
                      onClick={() => api("/api/channels/check", {}).then(() => { refreshSettings(); toast("Checked followed channels"); })}
                    >
                      <I n="retry" s={14} /> Check Now
                    </button>
                  )}
                </div>
                {!settings?.channels.length ? (
                  <Empty
                    icon="users"
                    title="No followed channels"
                    text="Follow a YouTube channel above. Grabber checks periodically for new uploads and queues them automatically."
                  />
                ) : (
                  settings.channels.map((c) => (
                    <div className="ch" key={c.url}>
                      <div className="av">{(c.name || "?")[0].toUpperCase()}</div>
                      <div style={{ flex: 1, minWidth: 0 }}>
                        <div className="ti">{c.name}</div>
                        <div className="meta">
                          <span>{domain(c.url)}</span>
                          <span className="chip" style={{ "--c": "var(--success)" }}>Auto-download on</span>
                          <span>Checks {settings.checkMinutes ? `every ${settings.checkMinutes} min` : "every minute"}</span>
                          <span>Last checked: {fmtRelTime(c.last)}</span>
                        </div>
                      </div>
                      <button type="button" className="btn gh ib" title="Copy channel URL" onClick={() => navigator.clipboard?.writeText(c.url).then(() => toast("Link copied"))}>
                        <I n="copy" />
                      </button>
                      <button type="button" className="btn gh ib" title="Unfollow" onClick={() => ask(`Unfollow ${c.name}?`, () => api("/api/channels/remove", { url: c.url }).then(refreshSettings))}>
                        <I n="trash" />
                      </button>
                    </div>
                  ))
                )}
              </>
            )}

            {view === "queues" && (
              <QueuesView
                queues={queues}
                jobs={jobs}
                onRefreshQueues={() => api("/api/queues").then(setQueues)}
                onJobAction={bulk}
                onReorder={(id, direction) => api("/api/jobs/reorder", { id, direction }).then(() => api("/api/jobs").then(setJobs))}
                onRetry={retry}
                onDetails={(x) => setModal({ detail: x })}
                onOpen={openJob}
                ask={ask}
                toast={toast}
              />
            )}

            {view === "scheduled" && (
              <SchedulerView
                schedules={schedules}
                queues={queues}
                defaults={settings?.defaults}
                saveDir={saveDir}
                onRefresh={() => api("/api/schedules").then(setSchedules)}
                toast={toast}
              />
            )}

            {view === "spotify" && (
              <SpotifyView
                prefs={prefs}
                defaults={settings?.defaults}
                saveDir={saveDir}
                onOpenAuthSettings={() => { setTab("authorization"); setModal("settings"); }}
                toast={toast}
                onQueued={() => setView("all")}
              />
            )}

            {view === "library" && (
              <MediaLibraryView jobs={jobs} saveDir={saveDir} onOpen={openJob} toast={toast} />
            )}

            {view === "history" && (
              <HistoryView
                jobs={jobs}
                onVerify={() => api("/api/jobs/verify", {}).then((js) => { setJobs(js); toast("Verified history files on disk"); })}
                onRetry={retry}
                onOpen={openJob}
                onDetails={(x) => setModal({ detail: x })}
                ask={ask}
              />
            )}

            {view === "notifications" && (
              <NotificationsView
                notifications={notifications}
                onRefresh={() => api("/api/notifications").then(setNotifications)}
              />
            )}

            {isListView && (
              <>
                {groups.length > 0 && (
                  <div className="sec">
                    <span>Ready to download ({qItems.length})</span>
                    <div style={{ marginLeft: "auto", display: "flex", gap: 6 }}>
                      <VideoSelect value="" placeholder="Set all video…" onChange={(f) => f && setAll({ vformat: f })} />
                      <AudioSelect value="" placeholder="Set all audio…" onChange={(f) => f && setAll({ aformat: f })} />
                    </div>
                  </div>
                )}

                {groups.length > 0 && (
                  <div className="list">
                    {groups.map(({ g, vs }) => (
                      <div key={g.id}>
                        {g.isPlaylist && (
                          <div className="pl-banner">
                            {g.playlistThumbnail && <img src={g.playlistThumbnail} alt="" />}
                            <div>
                              <b>{g.playlistTitle || "Playlist"}</b>
                              <div className="meta">
                                {g.uploader && <span>{g.uploader}</span>}
                                <span>{vs.length} item(s)</span>
                              </div>
                            </div>
                          </div>
                        )}
                        {vs.map((v) => {
                          const key = v.videoId || v.canonicalUrl || v.url;
                          const isDupe = jobs.some((j) => (j.videoId || j.canonicalUrl || j.url) === key);
                          return (
                            <QueueRow
                              key={v.id}
                              v={v}
                              queues={queues}
                              update={update}
                              remove={remove}
                              selected={selectedStage.has(v.id)}
                              onToggleSelect={(id) =>
                                setSelectedStage((s) => {
                                  const n = new Set(s);
                                  n.has(id) ? n.delete(id) : n.add(id);
                                  return n;
                                })
                              }
                              isDuplicate={isDupe}
                            />
                          );
                        })}
                      </div>
                    ))}
                  </div>
                )}

                {jItems.length > 0 && (
                  <div className="sec">
                    <label style={{ display: "inline-flex", alignItems: "center", gap: 8, cursor: "pointer" }}>
                      <input type="checkbox" className="chk" checked={allVisibleSelected} onChange={toggleSelectAll} />
                      <span>Downloads ({jItems.filter((j) => j.status === "done").length}/{jItems.length} done)</span>
                    </label>
                    {selectedJobs.size > 0 && (
                      <div className="bulk-bar">
                        <span>{selectedJobs.size} selected</span>
                        <button type="button" className="btn" onClick={() => bulk("pause", [...selectedJobs])}><I n="pause" s={13} /> Pause</button>
                        <button type="button" className="btn" onClick={() => bulk("resume", [...selectedJobs])}><I n="play" s={13} /> Resume</button>
                        <button type="button" className="btn" onClick={() => bulk("retry", [...selectedJobs])}><I n="retry" s={13} /> Retry</button>
                        <select
                          className="sel"
                          value=""
                          onChange={(e) => {
                            if (e.target.value) bulk("set-priority", [...selectedJobs], { priority: e.target.value });
                          }}
                        >
                          <option value="">Set priority…</option>
                          <option value="high">High</option>
                          <option value="normal">Normal</option>
                          <option value="low">Low</option>
                        </select>
                        {queues.length > 1 && (
                          <select
                            className="sel"
                            value=""
                            onChange={(e) => {
                              if (e.target.value) bulk("move-queue", [...selectedJobs], { queueId: e.target.value });
                            }}
                          >
                            <option value="">Move to queue…</option>
                            {queues.map((q) => <option key={q.id} value={q.id}>{q.name}</option>)}
                          </select>
                        )}
                        <button
                          type="button"
                          className="btn dng"
                          onClick={() =>
                            ask(`Remove ${selectedJobs.size} selected download(s)?`, () => {
                              bulk("remove", [...selectedJobs]);
                              setSelectedJobs(new Set());
                            })
                          }
                        >
                          <I n="trash" s={13} /> Remove
                        </button>
                      </div>
                    )}
                  </div>
                )}

                {jItems.length > 0 && (
                  <div className="list">
                    {jItems.map((j) => (
                      <JobRow
                        key={j.id}
                        j={j}
                        queues={queues}
                        selected={selectedJobs.has(j.id)}
                        onToggleSelect={(id) =>
                          setSelectedJobs((s) => {
                            const n = new Set(s);
                            n.has(id) ? n.delete(id) : n.add(id);
                            return n;
                          })
                        }
                        ask={ask}
                        onRetry={retry}
                        onDetails={(x) => setModal({ detail: x })}
                        onOpen={openJob}
                        onContextMenu={openRowContextMenu}
                      />
                    ))}
                  </div>
                )}

                {!groups.length && !jItems.length && !parsing && EMPTY[view] && (
                  <Empty
                    icon={EMPTY[view][0]}
                    title={EMPTY[view][1]}
                    text={K(EMPTY[view][2])}
                    action={EMPTY[view][3]}
                    onAction={EMPTY[view][4]}
                    secondaryAction="Add URL Manually"
                    onSecondaryAction={() => smartPasteLink(true)}
                  />
                )}
              </>
            )}
          </div>

          {items.length > 0 && isListView && (
            <div className="stage-foot">
              <button type="button" className="btn" onClick={() => { setItems([]); setSelectedStage(new Set()); }}>
                Clear Staging
              </button>
              <button type="button" className="btn pri" style={{ flex: 1, justifyContent: "center", height: 36 }} onClick={downloadAll}>
                <I n="download" s={17} /> Download All ({items.length})
              </button>
            </div>
          )}
        </main>
      </div>

      <div className="status">
        <span>
          <span className="dot" style={{ background: online ? "var(--success)" : "var(--danger)" }} />
          Engine {online ? "ready" : "offline"}
        </span>
        <span>{activeCount} active · {jobs.filter((j) => j.status === "queued").length} waiting</span>
        <span>Live: {fmtSpeed(combinedSpeedBps)}</span>
        <span>
          Cap: {settings?.speed === "unlimited" ? "Unlimited" : settings?.speed === "custom" ? settings.speedCustom : settings?.speed === "medium" ? settings.speedMedium : settings?.speedSlow || "…"}
          {settings?.speed !== "unlimited" ? ` (${settings?.speedMode === "per-download" ? "per item" : "global"})` : ""}
        </span>
        {storage?.freeBytes > 0 && <span>Free: {fmtSize(storage.freeBytes)}</span>}
        <span style={{ marginLeft: "auto" }}>{K(TIPS[tip % TIPS.length])}</span>
      </div>

      {draggingOver && (
        <div className="drop-overlay">
          <div className="drop-card">
            <I n="download" s={36} />
            <h2>Drop link to analyze in Grabber</h2>
            <p>Supports single videos, playlists, channels, and Spotify links.</p>
          </div>
        </div>
      )}

      {modal === "add" && (
        <Modal
          title="Add Links"
          onClose={() => setModal(null)}
          foot={
            <>
              <button type="button" className="btn" onClick={() => setModal(null)}>Cancel</button>
              <button type="button" className="btn pri" disabled={!text.trim() || parsing} onClick={startParse}>
                Analyze Link(s)
              </button>
            </>
          }
        >
          <textarea
            ref={taRef}
            rows={5}
            value={text}
            onChange={(e) => { setText(e.target.value); setVErr(""); }}
            placeholder={"Paste one or more links, one per line\nhttps://youtube.com/watch?v=…"}
            onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); startParse(); } }}
          />
          <div style={{ display: "flex", gap: 8, marginTop: 8 }}>
            <button
              type="button"
              className="btn"
              onClick={async () => {
                let t = "";
                if (!isMac) { try { t = await navigator.clipboard.readText(); } catch {} }
                if (!t) try { t = (await api("/api/clipboard")).text || ""; } catch {}
                if (t) setText((x) => (x ? x + "\n" : "") + t.trim());
              }}
            >
              <I n="clip" /> Paste from Clipboard
            </button>
            <button type="button" className="btn" onClick={() => { setText(""); setVErr(""); }}>Clear</button>
            <span style={{ marginLeft: "auto", color: "var(--text-secondary)", alignSelf: "center", fontSize: 12 }}>
              Enter analyzes · Shift+Enter new line
            </span>
          </div>
          {vErr && <div className="err">{vErr}</div>}
          <div className="adv">
            <button type="button" onClick={() => setAdvOpen(!advOpen)}>Quick Options <I n="chev" /></button>
            {advOpen && (
              <div>
                <div className="fr">
                  <span>Speed limit</span>
                  <div className="seg">
                    {["unlimited", "medium", "slow"].map((k) => (
                      <button key={k} type="button" className={settings?.speed === k ? "on" : ""} onClick={() => saveSetting({ speed: k })}>
                        {k[0].toUpperCase() + k.slice(1)}
                      </button>
                    ))}
                  </div>
                </div>
                <div className="fr" style={{ alignItems: "flex-start" }}>
                  <span>
                    Stream options (direct .m3u8 / media links)
                    <small>Optional. Only needed when a stream refuses downloads without them. Never enter anything you are not allowed to use.</small>
                  </span>
                  <div style={{ display: "grid", gap: 6, width: 280 }}>
                    <input className="inp" placeholder="Referer (page address)" value={streamOpts.referer} onChange={(e) => setStreamOpts((o) => ({ ...o, referer: e.target.value }))} />
                    <input className="inp" placeholder="User-Agent (optional)" value={streamOpts.userAgent} onChange={(e) => setStreamOpts((o) => ({ ...o, userAgent: e.target.value }))} />
                  </div>
                </div>
                <div className="fr">
                  <span>Create playlist subfolder</span>
                  <Toggle on={!!prefs.subfolders} set={(v) => setPref("subfolders", v)} />
                </div>
                <div className="fr">
                  <span>Embed thumbnail & metadata</span>
                  <Toggle on={!!prefs.thumbs} set={(v) => { setPref("thumbs", v); setPref("meta", v); }} />
                </div>
              </div>
            )}
          </div>
        </Modal>
      )}

      {combinedPrompt && (
        <Modal
          title="Video & Playlist Link Detected"
          onClose={() => setCombinedPrompt(null)}
          foot={
            <>
              <button type="button" className="btn" onClick={() => setCombinedPrompt(null)}>Cancel</button>
              <button
                type="button"
                className="btn"
                onClick={() => {
                  const u = combinedPrompt.urls;
                  setCombinedPrompt(null);
                  analyzeUrls(u, "single");
                }}
              >
                Single Video Only
              </button>
              <button
                type="button"
                className="btn pri"
                onClick={() => {
                  const u = combinedPrompt.urls;
                  setCombinedPrompt(null);
                  analyzeUrls(u, "playlist");
                }}
              >
                Load Full Playlist
              </button>
            </>
          }
        >
          <p style={{ marginTop: 0 }}>
            This YouTube link points to both a specific video and a playlist:
          </p>
          <div className="notice-box info-box" style={{ wordBreak: "break-all" }}>{combinedPrompt.combinedUrl}</div>
          <p style={{ color: "var(--text-secondary)", marginBottom: 0 }}>
            Choose whether to download only this video or load the entire playlist into the Playlists section.
          </p>
        </Modal>
      )}

      {dupeModal && (
        <Modal
          title={`Review Duplicates (${dupeModal.groups.length})`}
          onClose={() => setDupeModal(null)}
          foot={
            <>
              <button type="button" className="btn" onClick={() => setDupeModal(null)}>Cancel</button>
              <button type="button" className="btn pri" onClick={applyDuplicateCleanup}>
                Keep Selected & Clean Duplicates
              </button>
            </>
          }
        >
          <p style={{ marginTop: 0, color: "var(--text-secondary)" }}>
            Choose which entry to keep for each duplicate video. Existing downloaded files on disk are never deleted.
          </p>
          <div style={{ display: "grid", gap: 12 }}>
            {dupeModal.groups.map((g) => (
              <div key={g.key} className="dash-card">
                <div className="ti" style={{ marginBottom: 6 }}>{g.entries[0]?.item.title}</div>
                {g.entries.map((e) => {
                  const val = `${e.kind}:${e.item.id}`;
                  return (
                    <label key={val} style={{ display: "flex", alignItems: "center", gap: 8, padding: "4px 0", cursor: "pointer" }}>
                      <input
                        type="radio"
                        name={`dupe_${g.key}`}
                        checked={dupeModal.keepMap[g.key] === val}
                        onChange={() => setDupeModal((m) => ({ ...m, keepMap: { ...m.keepMap, [g.key]: val } }))}
                      />
                      <span className="tag">{e.kind === "staged" ? "Staging" : (STATUS[e.item.status]?.[0] || e.item.status)}</span>
                      <span>{describe(e.item)}</span>
                      <span style={{ color: "var(--text-secondary)", fontSize: 12 }}>{e.item.dir || saveDir}</span>
                    </label>
                  );
                })}
              </div>
            ))}
          </div>
        </Modal>
      )}

      {pending && (() => {
        const c = pending.cur;
        const set = (p) => setPending({ ...pending, cur: { ...c, ...p } });
        return (
          <Modal title="Load from Channel" onClose={() => setPending(null)} foot={<button type="button" className="btn pri" onClick={confirmChannel}>Load Channel</button>}>
            <div className="meta" style={{ wordBreak: "break-all", marginBottom: 10 }}>
              {pending.channels[pending.idx]} ({pending.idx + 1}/{pending.channels.length})
            </div>
            <div className="fr">
              <span>What to load</span>
              <div className="seg">
                {[["videos", "Videos"], ["shorts", "Shorts"], ["both", "Both"]].map(([k, l]) => (
                  <button key={k} type="button" className={c.content === k ? "on" : ""} onClick={() => set({ content: k })}>{l}</button>
                ))}
              </div>
            </div>
            <div className="fr">
              <span>Uploaded within</span>
              <select className="sel" value={c.days} onChange={(e) => set({ days: Number(e.target.value) })}>
                <option value={0}>All time</option>
                <option value={7}>Last 7 days</option>
                <option value={30}>Last 30 days</option>
                <option value={90}>Last 3 months</option>
                <option value={365}>Last year</option>
              </select>
            </div>
            <div className="fr">
              <span>Maximum videos</span>
              <select className="sel" value={c.limit} onChange={(e) => set({ limit: Number(e.target.value) })}>
                {[10, 30, 50, 100].map((n) => <option key={n}>{n}</option>)}
              </select>
            </div>
            {c.days > 0 && <div className="err" style={{ color: "var(--warning)" }}>Date filtering inspects each video individually, so loading takes longer.</div>}
          </Modal>
        );
      })()}

      {modal === "settings" && settings && (
        <SettingsModal
          tab={tab}
          setTab={setTab}
          onClose={() => setModal(null)}
          settings={settings}
          saveSetting={saveSetting}
          saveDir={saveDir}
          setSaveDir={setSaveDir}
          browse={browse}
          cfg={cfg}
          prefs={prefs}
          setPref={setPref}
          themeProps={themeProps}
          toast={toast}
          onOpenOnboarding={() => setModal("onboarding")}
        />
      )}

      {modal === "onboarding" && (
        <OnboardingModal
          prefs={prefs}
          setPref={setPref}
          th={th}
          setTh={setTh}
          pick={pick}
          saveDir={saveDir}
          cfg={cfg}
          browse={browse}
          onFinish={() => setModal(null)}
        />
      )}

      {modal === "about" && (
        <Modal title="About Grabber" onClose={() => setModal(null)}>
          <div className="empty" style={{ padding: 12 }}>
            <div style={{ width: 64, height: 64 }}><Logo /></div>
            <h3>Grabber</h3>
            <b style={{ color: "var(--accent)" }}>Version {cfg.version || "2.0"}</b>
            <p>A local desktop video and audio download manager powered by yt-dlp, FFmpeg, and FFprobe.</p>
          </div>
        </Modal>
      )}

      {modal === "docs" && (
        <Modal title="Grabber Quick Guide" onClose={() => setModal(null)} foot={<button type="button" className="btn pri" onClick={() => setModal(null)}>Close</button>}>
          <div style={{ display: "grid", gap: 10, lineHeight: 1.5 }}>
            <div><b>1. Adding Downloads</b><br /><small style={{ color: "var(--text-secondary)" }}>Click Paste Link ({K("Ctrl+V")}) to read your clipboard and analyze immediately, or drag any link onto Grabber.</small></div>
            <div><b>2. 4K / 8K & Thumbnails</b><br /><small style={{ color: "var(--text-secondary)" }}>Grabber prioritizes requested resolution (144p–8K) over codec tie-breakers, merges streams with FFmpeg, embeds thumbnails where supported, and verifies actual resolution with FFprobe.</small></div>
            <div><b>3. Queues & Scheduler</b><br /><small style={{ color: "var(--text-secondary)" }}>Organize jobs into custom queues with per-queue speed caps and schedule downloads (keep Grabber running or in the tray).</small></div>
            <div><b>4. Spotify DL & Cookies</b><br /><small style={{ color: "var(--text-secondary)" }}>Configure optional Spotify Web API credentials or browser/cookies.txt authorization in Settings → Authorization.</small></div>
          </div>
        </Modal>
      )}

      {modal === "keys" && (
        <Modal title="Keyboard Shortcuts" onClose={() => setModal(null)}>
          {[
            ["Paste & Analyze Link", "Ctrl+V"],
            ["Add Link Dialog", "Ctrl+N"],
            ["Start Staged Downloads", "Ctrl+Enter"],
            ["Pause Selected / All", "Ctrl+Shift+P"],
            ["Resume Selected / All", "Ctrl+Shift+R"],
            ["Focus Search", "Ctrl+F"],
            ["Select All Downloads", "Ctrl+A"],
            ["Remove Selected", "Delete"],
            ["Open Settings", "Ctrl+,"],
            ["Close Dialog / Menu", "Esc"],
          ].map(([a, b]) => (
            <div className="fr" key={a}><span>{a}</span><b>{K(b)}</b></div>
          ))}
        </Modal>
      )}

      {modal?.detail && (() => {
        const d = modal.detail;
        return (
          <Modal title="Download Details" onClose={() => setModal(null)} foot={<button type="button" className="btn" onClick={() => setModal(null)}>Close</button>}>
            {[
              ["Title", d.title],
              ["Source URL", d.url],
              ["Platform / ID", `${d.platform || d.source} (${d.videoId || "—"})`],
              ["Requested Format", describe(d)],
              ["Verified Resolution", d.actual?.resolutionLabel ? `${d.actual.resolutionLabel} (${d.actual.width}×${d.actual.height})` : "Pending / Not probed"],
              ["Verified Codecs", d.actual?.vcodec || d.actual?.acodec ? `${d.actual.vcodec || "none"} / ${d.actual.acodec || "none"}` : "—"],
              ["Thumbnail", d.thumbnailStatus || "—"],
              ["Estimated Size", d.estimatedBytes ? fmtSize(d.estimatedBytes) : "Unknown"],
              ["Actual File Size", d.actual?.size ? fmtSize(d.actual.size) : d.totalBytes ? fmtSize(d.totalBytes) : "—"],
              ["Queue / Priority", `${queues.find((q) => q.id === d.queueId)?.name || "Main Queue"} · ${PRIORITY_META[d.priority || "normal"].label}`],
              ["Destination", d.file || d.dir || saveDir || cfg.defaultDir],
              ["Status", (STATUS[d.status] || [])[0]],
              ["Created", d.createdAt ? new Date(d.createdAt).toLocaleString() : "—"],
              ["Completed", d.completedAt ? new Date(d.completedAt).toLocaleString() : "—"],
              ["Retries", String(d.retryCount || 0)],
            ].map(([a, b]) => (
              <div className="fr" key={a}>
                <span>{a}</span>
                <span style={{ wordBreak: "break-all", textAlign: "right", userSelect: "text", maxWidth: "65%" }}>{b}</span>
              </div>
            ))}
            {(d.error || d.errorDetails) && (
              <div style={{ marginTop: 10 }}>
                <div className="sec">Error Details</div>
                <textarea readOnly rows={4} value={d.errorDetails || d.error} />
              </div>
            )}
          </Modal>
        );
      })()}

      {confirm && (
        <Modal
          title="Please Confirm"
          onClose={() => setConfirm(null)}
          foot={
            <>
              <button type="button" className="btn" onClick={() => setConfirm(null)}>Cancel</button>
              <button type="button" className="btn dng fill" onClick={() => { confirm.onYes(); setConfirm(null); }}>Confirm</button>
            </>
          }
        >
          {confirm.msg}
        </Modal>
      )}

      <ContextMenu menu={ctxMenu} onClose={() => setCtxMenu(null)} />

      <div className="toasts">
        {toasts.map((t) => (
          <div key={t.id} className="toast" style={{ "--c": t.c }}>{t.msg}</div>
        ))}
      </div>
    </div>
  );
}

ReactDOM.createRoot(document.getElementById("root")).render(<App />);
