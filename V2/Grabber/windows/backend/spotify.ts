import { join } from "jsr:@std/path@1.1.6";
import { APP_DIR, SPOTDL, SPOTIFY_RE, YTDLP } from "./constants.ts";
import { SpotifyCandidate, SpotifyTrackMatch } from "./types.ts";
import { exists, log } from "./storage.ts";

let cachedToken: { token: string; expiresAt: number; key: string } | null = null;

export function parseSpotifyUrl(url: string): { kind: "track" | "playlist" | "album"; id: string; cleanUrl: string } | null {
  const m = url.trim().match(SPOTIFY_RE);
  if (!m) return null;
  const kind = (m[1] || m[3]) as "track" | "playlist" | "album";
  const id = m[2] || m[4];
  return { kind, id, cleanUrl: `https://open.spotify.com/${kind}/${id}` };
}

async function getSpotifyAccessToken(clientId: string, clientSecret: string): Promise<string> {
  const key = `${clientId}:${clientSecret}`;
  if (cachedToken && cachedToken.key === key && Date.now() < cachedToken.expiresAt - 30000) {
    return cachedToken.token;
  }
  const basic = btoa(`${clientId}:${clientSecret}`);
  const res = await fetch("https://accounts.spotify.com/api/token", {
    method: "POST",
    headers: {
      Authorization: `Basic ${basic}`,
      "Content-Type": "application/x-www-form-urlencoded",
    },
    body: "grant_type=client_credentials",
  });
  if (!res.ok) {
    const errText = await res.text().catch(() => "");
    throw new Error(`Spotify API authentication failed (HTTP ${res.status}). Check your Client ID and Client Secret. ${errText.slice(0, 120)}`);
  }
  const data = await res.json();
  cachedToken = {
    token: data.access_token,
    expiresAt: Date.now() + (Number(data.expires_in) || 3600) * 1000,
    key,
  };
  return cachedToken.token;
}

async function spotifyApiGet(endpoint: string, token: string) {
  const res = await fetch(`https://api.spotify.com/v1${endpoint}`, {
    headers: { Authorization: `Bearer ${token}` },
  });
  if (!res.ok) {
    throw new Error(`Spotify API error (HTTP ${res.status})`);
  }
  return await res.json();
}

export type SpotifyCollectionMeta = {
  kind: "track" | "playlist" | "album";
  title: string;
  subtitle: string;
  coverUrl: string | null;
  sourceMode: "spotify-api" | "oembed" | "spotdl";
  requiresCredentialsHint?: string;
  tracks: Array<{
    index: number;
    spotifyId: string;
    spotifyUrl: string;
    title: string;
    artists: string[];
    album: string;
    duration: number | null;
    coverUrl: string | null;
  }>;
};

export async function fetchSpotifyMetadata(
  rawUrl: string,
  clientId: string,
  clientSecret: string,
  hasSpotdl: boolean,
): Promise<SpotifyCollectionMeta> {
  const parsed = parseSpotifyUrl(rawUrl);
  if (!parsed) throw new Error("Invalid Spotify URL. Paste a Spotify track, album, or playlist link.");

  const cid = clientId.trim();
  const csec = clientSecret.trim();

  // 1. Official Spotify Web API when user has configured Client Credentials
  if (cid && csec) {
    const token = await getSpotifyAccessToken(cid, csec);
    if (parsed.kind === "track") {
      const t = await spotifyApiGet(`/tracks/${parsed.id}`, token);
      const artists = (t.artists ?? []).map((a: any) => a.name).filter(Boolean);
      const coverUrl = t.album?.images?.[0]?.url ?? null;
      return {
        kind: "track",
        title: t.name,
        subtitle: artists.join(", "),
        coverUrl,
        sourceMode: "spotify-api",
        tracks: [{
          index: 1,
          spotifyId: t.id,
          spotifyUrl: parsed.cleanUrl,
          title: t.name,
          artists,
          album: t.album?.name ?? "",
          duration: t.duration_ms ? Math.round(t.duration_ms / 1000) : null,
          coverUrl,
        }],
      };
    }

    if (parsed.kind === "album") {
      const alb = await spotifyApiGet(`/albums/${parsed.id}`, token);
      const coverUrl = alb.images?.[0]?.url ?? null;
      const items: any[] = [...(alb.tracks?.items ?? [])];
      let next = alb.tracks?.next;
      while (next && items.length < 200) {
        const page = await (await fetch(next, { headers: { Authorization: `Bearer ${token}` } })).json();
        items.push(...(page.items ?? []));
        next = page.next;
      }
      return {
        kind: "album",
        title: alb.name,
        subtitle: (alb.artists ?? []).map((a: any) => a.name).join(", "),
        coverUrl,
        sourceMode: "spotify-api",
        tracks: items.map((t, idx) => ({
          index: idx + 1,
          spotifyId: t.id,
          spotifyUrl: t.external_urls?.spotify ?? parsed.cleanUrl,
          title: t.name,
          artists: (t.artists ?? []).map((a: any) => a.name).filter(Boolean),
          album: alb.name ?? "",
          duration: t.duration_ms ? Math.round(t.duration_ms / 1000) : null,
          coverUrl,
        })),
      };
    }

    // Playlist
    const pl = await spotifyApiGet(`/playlists/${parsed.id}`, token);
    const coverUrl = pl.images?.[0]?.url ?? null;
    const rawItems: any[] = [...(pl.tracks?.items ?? [])];
    let next = pl.tracks?.next;
    while (next && rawItems.length < 200) {
      const page = await (await fetch(next, { headers: { Authorization: `Bearer ${token}` } })).json();
      rawItems.push(...(page.items ?? []));
      next = page.next;
    }
    const tracks = rawItems
      .map((entry, idx) => {
        const t = entry?.track;
        if (!t || !t.name) return null;
        return {
          index: idx + 1,
          spotifyId: t.id ?? `${parsed.id}_${idx}`,
          spotifyUrl: t.external_urls?.spotify ?? parsed.cleanUrl,
          title: t.name,
          artists: (t.artists ?? []).map((a: any) => a.name).filter(Boolean),
          album: t.album?.name ?? "",
          duration: t.duration_ms ? Math.round(t.duration_ms / 1000) : null,
          coverUrl: t.album?.images?.[0]?.url ?? coverUrl,
        };
      })
      .filter((x): x is NonNullable<typeof x> => x !== null);

    return {
      kind: "playlist",
      title: pl.name,
      subtitle: pl.owner?.display_name ? `By ${pl.owner.display_name}` : `${tracks.length} tracks`,
      coverUrl,
      sourceMode: "spotify-api",
      tracks,
    };
  }

  // 2. Fallback: optional spotDL metadata lookup (if user has spotdl binary installed)
  if (hasSpotdl && (await exists(SPOTDL))) {
    const tmp = join(APP_DIR, `sp_${crypto.randomUUID()}.spotdl`);
    try {
      const r = await new Deno.Command(SPOTDL, {
        args: ["save", parsed.cleanUrl, "--save-file", tmp],
        stdout: "null",
        stderr: "piped",
      }).output();
      if (r.success && (await exists(tmp))) {
        const songs = JSON.parse(await Deno.readTextFile(tmp));
        await Deno.remove(tmp).catch(() => {});
        if (Array.isArray(songs) && songs.length > 0) {
          return {
            kind: parsed.kind,
            title: parsed.kind === "track" ? songs[0].name : (songs[0].list_name || songs[0].album_name || "Spotify Playlist"),
            subtitle: `${songs.length} track${songs.length > 1 ? "s" : ""}`,
            coverUrl: songs[0].cover_url ?? null,
            sourceMode: "spotdl",
            tracks: songs.map((s: any, idx: number) => ({
              index: idx + 1,
              spotifyId: s.song_id ?? `${parsed.id}_${idx}`,
              spotifyUrl: s.url ?? parsed.cleanUrl,
              title: s.name ?? "Unknown Track",
              artists: Array.isArray(s.artists) ? s.artists : s.artist ? [s.artist] : [],
              album: s.album_name ?? "",
              duration: s.duration ? Number(s.duration) : null,
              coverUrl: s.cover_url ?? null,
            })),
          };
        }
      }
    } catch (e) {
      log(`spotdl metadata fallback failed: ${e}`);
    } finally {
      await Deno.remove(tmp).catch(() => {});
    }
  }

  // 3. Public Spotify oEmbed endpoint (works without API credentials for single tracks & collection previews)
  const oembedRes = await fetch(`https://open.spotify.com/oembed?url=${encodeURIComponent(parsed.cleanUrl)}`);
  if (!oembedRes.ok) {
    throw new Error(
      `Could not retrieve Spotify metadata (HTTP ${oembedRes.status}). Configure your Spotify Web API Client ID & Secret in Settings -> Authorization for full track/playlist access.`,
    );
  }
  const oembed = await oembedRes.json();
  const titleStr = String(oembed.title || "Spotify Item");
  const coverUrl = oembed.thumbnail_url ?? null;

  if (parsed.kind === "track") {
    // oEmbed titles for tracks are typically "Track Title" or "Track - Artist"
    return {
      kind: "track",
      title: titleStr,
      subtitle: oembed.provider_name ?? "Spotify Track",
      coverUrl,
      sourceMode: "oembed",
      requiresCredentialsHint:
        "Using public Spotify oEmbed preview. Add your free Spotify Web API Client ID & Secret in Settings -> Authorization for full artist, album, duration, and playlist metadata.",
      tracks: [{
        index: 1,
        spotifyId: parsed.id,
        spotifyUrl: parsed.cleanUrl,
        title: titleStr,
        artists: [],
        album: "",
        duration: null,
        coverUrl,
      }],
    };
  }

  return {
    kind: parsed.kind,
    title: titleStr,
    subtitle: "Spotify Collection",
    coverUrl,
    sourceMode: "oembed",
    requiresCredentialsHint:
      "Spotify playlists and albums require official Spotify Web API credentials (Client ID & Client Secret from developer.spotify.com) in Settings -> Authorization to read the full tracklist.",
    tracks: [],
  };
}

function normalizeTokens(s: string): string[] {
  return s
    .toLowerCase()
    .replace(/\(official.*?\)|\[official.*?\]|\(audio\)|\(lyrics\)|\(music video\)/gi, " ")
    .replace(/[^a-z0-9\s]/g, " ")
    .split(/\s+/)
    .filter((w) => w.length >= 2);
}

function scoreCandidate(
  trackTitle: string,
  artists: string[],
  targetDuration: number | null,
  candTitle: string,
  candChannel: string,
  candDuration: number | null,
): number {
  let score = 0;
  const candText = `${candTitle} ${candChannel}`.toLowerCase();
  const titleTokens = normalizeTokens(trackTitle);
  const artistTokens = normalizeTokens(artists.join(" "));

  if (titleTokens.length > 0) {
    const hits = titleTokens.filter((t) => candText.includes(t)).length;
    score += Math.round((hits / titleTokens.length) * 45);
  }
  if (artistTokens.length > 0) {
    const ahits = artistTokens.filter((t) => candText.includes(t)).length;
    score += Math.round((ahits / artistTokens.length) * 30);
  }
  if (targetDuration && candDuration) {
    const diff = Math.abs(targetDuration - candDuration);
    if (diff <= 3) score += 25;
    else if (diff <= 8) score += 18;
    else if (diff <= 15) score += 10;
    else if (diff > 45) score -= 20;
  } else {
    score += 10;
  }
  if (/official audio|topic|music/i.test(candText)) score += 5;
  if (/cover|remix|karaoke|nightcore|slowed|reverb|8d/i.test(candTitle) && !/remix|cover/i.test(trackTitle)) {
    score -= 20;
  }
  return Math.max(0, Math.min(100, score));
}

export async function searchYouTubeMatchesForTrack(
  track: SpotifyCollectionMeta["tracks"][number],
  commonYtdlpArgs: string[],
): Promise<SpotifyTrackMatch> {
  const artistStr = track.artists.join(" ");
  const query = `${artistStr ? artistStr + " - " : ""}${track.title} audio`.trim();

  if (!(await exists(YTDLP))) {
    return {
      ...track,
      candidates: [],
      selectedCandidate: null,
      error: "yt-dlp engine is not ready yet.",
    };
  }

  try {
    const r = await new Deno.Command(YTDLP, {
      args: [
        ...commonYtdlpArgs,
        "--flat-playlist",
        "--dump-json",
        "--no-warnings",
        `ytsearch5:${query}`,
      ],
      stdout: "piped",
      stderr: "piped",
    }).output();

    if (!r.success && r.stdout.length === 0) {
      const err = new TextDecoder().decode(r.stderr).trim().split("\n").slice(-1)[0] ?? "Search failed";
      return { ...track, candidates: [], selectedCandidate: null, error: err };
    }

    const lines = new TextDecoder().decode(r.stdout).split(/\r?\n/).filter(Boolean);
    const candidates: SpotifyCandidate[] = lines
      .map((line) => {
        try {
          const e = JSON.parse(line);
          const candTitle = String(e.title ?? "");
          const candChannel = String(e.channel ?? e.uploader ?? "");
          const candDur = typeof e.duration === "number" ? e.duration : null;
          const score = scoreCandidate(track.title, track.artists, track.duration, candTitle, candChannel, candDur);
          return {
            id: String(e.id ?? ""),
            title: candTitle,
            channel: candChannel,
            url: String(e.webpage_url ?? e.url ?? `https://www.youtube.com/watch?v=${e.id}`),
            duration: candDur,
            thumbnail: e.thumbnail ?? e.thumbnails?.at(-1)?.url ?? null,
            score,
          };
        } catch {
          return null;
        }
      })
      .filter((x): x is SpotifyCandidate => x !== null)
      .sort((a, b) => b.score - a.score);

    return {
      ...track,
      candidates,
      selectedCandidate: candidates[0] ?? null,
    };
  } catch (e) {
    return {
      ...track,
      candidates: [],
      selectedCandidate: null,
      error: String(e),
    };
  }
}
