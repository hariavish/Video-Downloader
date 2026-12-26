import { join } from "jsr:@std/path@1.1.6";
import { BROWSERS, COOKIES_TXT_FILE, HOME, IS_MAC, IS_WIN, YTDLP } from "./constants.ts";
import { exists, log } from "./storage.ts";

function browserBaseDir(browser: string): string | null {
  const localAppData = Deno.env.get("LOCALAPPDATA") ?? join(HOME, "AppData", "Local");
  const appData = Deno.env.get("APPDATA") ?? join(HOME, "AppData", "Roaming");

  if (IS_WIN) {
    switch (browser) {
      case "chrome":
        return join(localAppData, "Google", "Chrome", "User Data");
      case "edge":
        return join(localAppData, "Microsoft", "Edge", "User Data");
      case "brave":
        return join(localAppData, "BraveSoftware", "Brave-Browser", "User Data");
      case "vivaldi":
        return join(localAppData, "Vivaldi", "User Data");
      case "opera":
        return join(appData, "Opera Software", "Opera Stable");
      case "firefox":
        return join(appData, "Mozilla", "Firefox", "Profiles");
      default:
        return null;
    }
  }
  if (IS_MAC) {
    const appSup = join(HOME, "Library", "Application Support");
    switch (browser) {
      case "chrome":
        return join(appSup, "Google", "Chrome");
      case "edge":
        return join(appSup, "Microsoft Edge");
      case "brave":
        return join(appSup, "BraveSoftware", "Brave-Browser");
      case "vivaldi":
        return join(appSup, "Vivaldi");
      case "opera":
        return join(appSup, "com.operasoftware.Opera");
      case "firefox":
        return join(appSup, "Firefox", "Profiles");
      default:
        return null;
    }
  }
  const cfg = Deno.env.get("XDG_CONFIG_HOME") ?? join(HOME, ".config");
  switch (browser) {
    case "chrome":
      return join(cfg, "google-chrome");
    case "edge":
      return join(cfg, "microsoft-edge");
    case "brave":
      return join(cfg, "BraveSoftware", "Brave-Browser");
    case "vivaldi":
      return join(cfg, "vivaldi");
    case "opera":
      return join(cfg, "opera");
    case "firefox":
      return join(HOME, ".mozilla", "firefox");
    default:
      return null;
  }
}

export async function listBrowserProfiles(browser: string): Promise<string[]> {
  if (!BROWSERS.includes(browser)) return [];
  const dir = browserBaseDir(browser);
  if (!dir || !(await exists(dir))) return [];
  const profiles: string[] = [];
  try {
    if (browser === "firefox") {
      for await (const e of Deno.readDir(dir)) {
        if (e.isDirectory && (await exists(join(dir, e.name, "cookies.sqlite")))) {
          profiles.push(e.name);
        }
      }
    } else if (browser === "opera") {
      if ((await exists(join(dir, "Network", "Cookies"))) || (await exists(join(dir, "Cookies")))) {
        profiles.push("Default");
      }
    } else {
      for await (const e of Deno.readDir(dir)) {
        if (!e.isDirectory) continue;
        if (e.name === "Default" || /^Profile \d+$/i.test(e.name)) {
          const hasCookies =
            (await exists(join(dir, e.name, "Network", "Cookies"))) ||
            (await exists(join(dir, e.name, "Cookies")));
          if (hasCookies) profiles.push(e.name);
        }
      }
    }
  } catch (e) {
    log(`listBrowserProfiles(${browser}) error: ${e}`);
  }
  return profiles.sort();
}

export async function getCookiesTxtStatus() {
  if (!(await exists(COOKIES_TXT_FILE))) {
    return { exists: false, entryCount: 0, domainCount: 0, updatedAt: null };
  }
  try {
    const text = await Deno.readTextFile(COOKIES_TXT_FILE);
    const st = await Deno.stat(COOKIES_TXT_FILE);
    const lines = text.split(/\r?\n/).filter((l) => l.trim() && !l.startsWith("#"));
    const domains = new Set<string>();
    for (const l of lines) {
      const parts = l.split("\t");
      if (parts.length >= 7 && parts[0]) domains.add(parts[0].replace(/^\./, ""));
    }
    return {
      exists: true,
      entryCount: lines.length,
      domainCount: domains.size,
      updatedAt: st.mtime ? st.mtime.getTime() : Date.now(),
    };
  } catch {
    return { exists: false, entryCount: 0, domainCount: 0, updatedAt: null };
  }
}

export async function saveCookiesTxt(rawContent: string) {
  const lines = rawContent.split(/\r?\n/);
  const validLines = lines.filter((l) => {
    const t = l.trim();
    if (!t || t.startsWith("#")) return false;
    return t.split("\t").length >= 7;
  });
  if (validLines.length === 0) {
    throw new Error("Invalid cookies.txt format. Export cookies in Netscape format (tab-separated, 7 columns).");
  }
  // Ensure header exists
  const content = rawContent.startsWith("# Netscape HTTP Cookie File")
    ? rawContent
    : `# Netscape HTTP Cookie File\n${rawContent}`;
  await Deno.writeTextFile(COOKIES_TXT_FILE, content);
  log(`Saved cookies.txt (${validLines.length} entries; contents redacted)`);
  return await getCookiesTxtStatus();
}

export async function clearCookiesTxt() {
  try {
    if (await exists(COOKIES_TXT_FILE)) await Deno.remove(COOKIES_TXT_FILE);
  } catch { /* ignore */ }
}

export function buildCookieArgs(prefs: Record<string, any>): string[] {
  const mode = prefs.cookiesMode || (BROWSERS.includes(prefs.cookies) ? "browser" : "none");
  if (mode === "file") {
    try {
      Deno.statSync(COOKIES_TXT_FILE);
      return ["--cookies", COOKIES_TXT_FILE];
    } catch {
      return [];
    }
  }
  if (mode === "browser" && BROWSERS.includes(prefs.cookies)) {
    const prof = String(prefs.cookiesProfile || "").trim();
    const spec = prof ? `${prefs.cookies}:${prof}` : prefs.cookies;
    return ["--cookies-from-browser", spec];
  }
  return [];
}

export function classifyCookieError(errText: string, browser?: string): string | null {
  const lower = errText.toLowerCase();
  if (
    lower.includes("could not copy chrome cookie database") ||
    lower.includes("could not copy") && lower.includes("cookie") ||
    lower.includes("permissionerror") && lower.includes("cookies") ||
    lower.includes("app-bound") ||
    lower.includes("dpapi") ||
    lower.includes("database is locked")
  ) {
    const bName = browser ? browser[0].toUpperCase() + browser.slice(1) : "Your browser";
    if (IS_WIN && (browser === "chrome" || browser === "edge" || browser === "brave")) {
      return `${bName} holds an exclusive lock on its cookie database (or uses Windows App-Bound Encryption while running). Recommended fixes: (1) Close ${bName} completely and retry, (2) Use Firefox cookies, or (3) Import a cookies.txt file in Settings -> Authorization.`;
    }
    return `${bName}'s cookie database is locked or unreadable. Close ${bName} completely and retry, or import a cookies.txt file in Settings -> Authorization.`;
  }
  return null;
}

export async function testCookieExtraction(
  mode: string,
  browser: string,
  profile: string,
): Promise<{ ok: boolean; message: string; hint?: string }> {
  if (mode === "none") {
    return { ok: true, message: "No cookie authorization is active." };
  }
  if (mode === "file") {
    const st = await getCookiesTxtStatus();
    if (!st.exists || st.entryCount === 0) {
      return { ok: false, message: "No cookies.txt file imported yet." };
    }
    return {
      ok: true,
      message: `cookies.txt ready (${st.entryCount} cookie entries across ${st.domainCount} domain(s)).`,
    };
  }
  if (!BROWSERS.includes(browser)) {
    return { ok: false, message: "Unsupported browser selected." };
  }
  if (!(await exists(YTDLP))) {
    return { ok: false, message: "yt-dlp engine is not installed yet." };
  }

  const spec = profile.trim() ? `${browser}:${profile.trim()}` : browser;
  // Probe yt-dlp's cookie extraction without logging any sensitive cookie values
  const r = await new Deno.Command(YTDLP, {
    args: [
      "--cookies-from-browser",
      spec,
      "--simulate",
      "--skip-download",
      "--no-warnings",
      "--socket-timeout",
      "10",
      "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
    ],
    stdout: "null",
    stderr: "piped",
  }).output();

  const stderr = new TextDecoder().decode(r.stderr);
  const classified = classifyCookieError(stderr, browser);
  if (classified) {
    log(`Cookie test failed for ${spec}: database lock/encryption`);
    return { ok: false, message: "Could not access browser cookie database.", hint: classified };
  }
  if (r.code === 0) {
    return { ok: true, message: `Successfully verified cookie access from ${spec}.` };
  }
  // Sometimes network fails in offline/restricted environments even if cookie DB opened fine
  if (stderr.toLowerCase().includes("unable to download") || stderr.toLowerCase().includes("network") || stderr.toLowerCase().includes("getaddrinfo")) {
    return {
      ok: true,
      message: `Cookie database for ${spec} opened without lock errors (network check skipped/offline).`,
    };
  }
  const safeErr = stderr.split("\n").filter((l) => !/cookie|session|auth|token/i.test(l)).slice(-2).join(" ");
  return {
    ok: false,
    message: safeErr || `Cookie check exited with code ${r.code}.`,
    hint: "Try closing the browser completely, using Firefox, or importing a cookies.txt file.",
  };
}
