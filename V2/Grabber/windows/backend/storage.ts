import { dirname, extname, isAbsolute, join } from "jsr:@std/path@1.1.6";
import {
  APP_DIR,
  HISTORY_FILE,
  IS_WIN,
  JOBS_FILE,
  LOG_FILE,
  NOTIFICATIONS_FILE,
  QUEUES_FILE,
  SCHEDULES_FILE,
  SETTINGS_FILE,
} from "./constants.ts";
import { DownloadQueue, Job, NotificationItem, ScheduleItem } from "./types.ts";

export function log(message: string) {
  try {
    Deno.mkdirSync(APP_DIR, { recursive: true });
    Deno.writeTextFileSync(LOG_FILE, `[${new Date().toISOString()}] ${message}\n`, { append: true });
  } catch { /* logging must never crash the app */ }
}

export async function exists(path: string): Promise<boolean> {
  if (!path) return false;
  try {
    await Deno.stat(path);
    return true;
  } catch {
    return false;
  }
}

export function safeName(s: unknown): string {
  return String(s ?? "")
    .replace(/[<>:"/\\|?*\x00-\x1f]/g, "_")
    .replace(/\.+$/, "")
    .trim()
    .slice(0, 80);
}

export function clampInt(v: unknown, lo: number, hi: number, d: number): number {
  const n = Math.round(Number(v));
  return Number.isFinite(n) ? Math.min(hi, Math.max(lo, n)) : d;
}

export function writeJsonAtomic(filePath: string, data: unknown) {
  try {
    Deno.mkdirSync(APP_DIR, { recursive: true });
    const tmp = `${filePath}.tmp`;
    Deno.writeTextFileSync(tmp, JSON.stringify(data, null, 2));
    Deno.renameSync(tmp, filePath);
  } catch (e) {
    log(`writeJsonAtomic(${filePath}) failed: ${e}`);
  }
}

export function readJsonSafe<T>(filePath: string, fallback: T): T {
  try {
    const raw = Deno.readTextFileSync(filePath);
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

export function saveQueues(queues: DownloadQueue[]) {
  writeJsonAtomic(QUEUES_FILE, queues);
}

export function loadQueues(): DownloadQueue[] {
  const loaded = readJsonSafe<DownloadQueue[]>(QUEUES_FILE, []);
  if (Array.isArray(loaded) && loaded.length > 0) return loaded;
  return [{ id: "default", name: "Main Queue", paused: false, maxParallel: 3, speedLimit: "", createdAt: Date.now() }];
}

export function saveSchedules(schedules: ScheduleItem[]) {
  writeJsonAtomic(SCHEDULES_FILE, schedules);
}

export function loadSchedules(): ScheduleItem[] {
  const loaded = readJsonSafe<ScheduleItem[]>(SCHEDULES_FILE, []);
  return Array.isArray(loaded) ? loaded : [];
}

export function saveNotifications(items: NotificationItem[]) {
  writeJsonAtomic(NOTIFICATIONS_FILE, items.slice(0, 200));
}

export function loadNotifications(): NotificationItem[] {
  const loaded = readJsonSafe<NotificationItem[]>(NOTIFICATIONS_FILE, []);
  return Array.isArray(loaded) ? loaded : [];
}

export function saveJobsToDisk(jobs: Map<string, Job>, keepHistory: boolean) {
  const all = [...jobs.values()];
  // Active / queued / paused / error jobs always persist so restart recovery works
  const activeOrPending = all.filter((j) => j.status !== "done");
  const done = keepHistory ? all.filter((j) => j.status === "done").slice(-300) : [];
  writeJsonAtomic(JOBS_FILE, [...activeOrPending, ...done]);
  if (keepHistory) {
    writeJsonAtomic(HISTORY_FILE, done);
  }
}

export async function loadJobsFromDisk(keepHistory: boolean): Promise<Job[]> {
  const fromJobs = readJsonSafe<Job[]>(JOBS_FILE, []);
  const fromHistory = keepHistory ? readJsonSafe<Job[]>(HISTORY_FILE, []) : [];
  const merged = new Map<string, Job>();
  for (const j of fromHistory) {
    if (j && j.id) merged.set(j.id, { ...j, status: "done", progress: 100 });
  }
  for (const j of fromJobs) {
    if (!j || !j.id) continue;
    // Any job that was mid-download when app closed must resume safely as paused (preserving .part)
    const status = j.status === "downloading" ? "paused" : j.status;
    merged.set(j.id, {
      ...j,
      status,
      speed: "",
      speedBytes: 0,
      eta: "",
      queueId: j.queueId || "default",
      priority: j.priority || "normal",
      order: typeof j.order === "number" ? j.order : 0,
      retryCount: typeof j.retryCount === "number" ? j.retryCount : 0,
      createdAt: j.createdAt || Date.now(),
    });
  }
  const result = [...merged.values()];
  // Verify completed file existence without modifying anything on disk
  await Promise.all(
    result.map(async (j) => {
      if (j.status === "done" && j.file) {
        j.fileMissing = !(await exists(j.file));
      }
    }),
  );
  return result;
}

/**
 * Safely removes ONLY yt-dlp partial/fragment temporary files for a cancelled/removed incomplete job.
 * Never deletes a completed file or unrelated user files.
 */
/** Deletes only temporary files that belong to this job. `others` = the other unfinished jobs, so their partial files are never touched. */
export async function cleanupJobTempFiles(job: Job, others: Job[] = []) {
  if (job.status === "done") return;
  const targets = new Set<string>();
  const baseDir = job.file ? dirname(job.file) : job.dir;
  if (!baseDir || !(await exists(baseDir))) return;

  const candidates: string[] = [];
  if (job.file) {
    const ext = extname(job.file);
    const stem = ext ? job.file.slice(0, -ext.length) : job.file;
    candidates.push(
      `${job.file}.part`,
      `${job.file}.ytdl`,
      `${stem}.part`,
      `${stem}.ytdl`,
      `${stem}.temp${ext}`,
    );
    // Also clean partial fragment files matching exact stem
    try {
      const stemBase = stem.split(/[\\/]/).pop() ?? "";
      if (stemBase.length >= 3) {
        for await (const entry of Deno.readDir(baseDir)) {
          if (!entry.isFile) continue;
          const n = entry.name;
          // the temp name must be "<this job's stem>." + a temp suffix (so "Video" never matches "Video 2...")
          const ownedByOther = others.some((o) => {
            if (!o.file) return false;
            const os = (o.file.replace(/\.[^./\\]+$/, "").split(/[\\/]/).pop() ?? "");
            return os.length > stemBase.length && n.startsWith(os + ".");
          });
          if (
            !ownedByOther &&
            n.startsWith(stemBase + ".") &&
            (n.endsWith(".part") ||
              n.endsWith(".ytdl") ||
              /\.part-Frag\d+/i.test(n) ||
              /\.f\d+\.(mp4|webm|m4a|opus)(\.part)?$/i.test(n) ||
              /\.temp\./i.test(n))
          ) {
            targets.add(join(baseDir, n));
          }
        }
      }
    } catch { /* ignore */ }
  }
  for (const c of candidates) targets.add(c);

  for (const t of targets) {
    try {
      if (await exists(t)) {
        await Deno.remove(t);
        log(`Cleaned temp file: ${t}`);
      }
    } catch (e) {
      log(`Temp cleanup skipped (${t}): ${e}`);
    }
  }
}

export async function getStorageInfo(targetDir: string) {
  const dir = targetDir || APP_DIR;
  let freeBytes = 0;
  let totalBytes = 0;
  let driveLabel = "";
  let grabberBytes = 0;

  try {
    // walk up to the nearest folder that exists (the download folder may not have been created yet)
    let checkDir = dir;
    for (let i = 0; i < 40 && !(await exists(checkDir)); i++) {
      const up = dirname(checkDir);
      if (up === checkDir) break;
      checkDir = up;
    }
    if (IS_WIN) {
      const m = /^([A-Za-z]):/.exec(isAbsolute(checkDir) ? checkDir : "C:");
      if (m) {
        const driveLetter = m[1].toUpperCase();   // validated single letter: safe to place in the command
        driveLabel = `${driveLetter}:\\`;
        const ps = `$d = Get-PSDrive -Name '${driveLetter}' -ErrorAction SilentlyContinue; if ($d) { "$($d.Free)|$($d.Free + $d.Used)" }`;
        const r = await new Deno.Command("powershell.exe", { args: ["-NoProfile", "-NonInteractive", "-Command", ps], stdout: "piped", stderr: "null" }).output();
        const [f, t] = new TextDecoder().decode(r.stdout).trim().split("|").map(Number);
        if (Number.isFinite(f)) freeBytes = f;
        if (Number.isFinite(t)) totalBytes = t;
      }   // network (UNC) paths have no drive letter: reported as unavailable instead of a wrong number
    } else {
      // -P = POSIX output (one line per filesystem, never wrapped). Parse from the right: names may contain spaces.
      const r = await new Deno.Command("df", { args: ["-Pk", "--", checkDir], stdout: "piped", stderr: "null" }).output();
      const parts = new TextDecoder().decode(r.stdout).trim().split("\n").at(-1)?.trim().split(/\s+/) ?? [];
      if (parts.length >= 6) {
        const total = Number(parts.at(-5)), avail = Number(parts.at(-3));
        if (Number.isFinite(total) && Number.isFinite(avail)) { totalBytes = total * 1024; freeBytes = avail * 1024; }
        driveLabel = parts.at(-1) ?? "";
      }
    }
  } catch (e) {
    log(`getStorageInfo failed: ${e}`);
  }

  // Sum size of files in download dir (non-recursive + 1 level for playlist folders)
  try {
    if (await exists(dir)) {
      for await (const entry of Deno.readDir(dir)) {
        const p = join(dir, entry.name);
        if (entry.isFile) {
          const st = await Deno.stat(p).catch(() => null);
          if (st) grabberBytes += st.size;
        } else if (entry.isDirectory) {
          try {
            for await (const sub of Deno.readDir(p)) {
              if (sub.isFile) {
                const st = await Deno.stat(join(p, sub.name)).catch(() => null);
                if (st) grabberBytes += st.size;
              }
            }
          } catch { /* ignore */ }
        }
      }
    }
  } catch { /* ignore */ }

  return {
    dir,
    driveLabel,
    supported: totalBytes > 0,
    freeBytes,
    totalBytes,
    usedBytes: Math.max(0, totalBytes - freeBytes),
    grabberBytes,
  };
}

export async function scanMediaFolder(dir: string) {
  const MEDIA_EXTS = new Set([".mp4", ".mkv", ".webm", ".mov", ".avi", ".mp3", ".m4a", ".aac", ".opus", ".flac", ".ogg", ".wav"]);
  const found: Array<{ file: string; name: string; size: number; mtime: number; folder: string; ext: string; isAudio: boolean }> = [];
  const AUDIO_SET = new Set([".mp3", ".m4a", ".aac", ".opus", ".flac", ".ogg", ".wav"]);
  if (!(await exists(dir))) return found;

  async function walk(cur: string, relFolder: string, depth: number) {
    if (depth > 2) return;
    try {
      for await (const entry of Deno.readDir(cur)) {
        const full = join(cur, entry.name);
        if (entry.isFile) {
          const ext = extname(entry.name).toLowerCase();
          if (MEDIA_EXTS.has(ext) && !entry.name.endsWith(".part")) {
            const st = await Deno.stat(full).catch(() => null);
            if (st) {
              found.push({
                file: full,
                name: entry.name.slice(0, -ext.length),
                size: st.size,
                mtime: st.mtime ? st.mtime.getTime() : Date.now(),
                folder: relFolder,
                ext: ext.slice(1),
                isAudio: AUDIO_SET.has(ext),
              });
            }
          }
        } else if (entry.isDirectory) {
          await walk(full, relFolder ? `${relFolder}/${entry.name}` : entry.name, depth + 1);
        }
      }
    } catch { /* ignore */ }
  }
  await walk(dir, "", 0);
  return found;
}

export function readSettingsRaw(): Record<string, any> {
  return readJsonSafe<Record<string, any>>(SETTINGS_FILE, {});
}
