import { Empty, Thumb } from "./components.jsx";
import { AUDIO_FORMATS, BITRATES, FORMAT_LABEL, api, fmtDur } from "./helpers.js";
import { I } from "./icons.jsx";

const { useState } = React;

export function SpotifyView({ prefs, defaults, saveDir, onOpenAuthSettings, toast, onQueued }) {
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [result, setResult] = useState(null);
  const [selectedMap, setSelectedMap] = useState({}); // trackIdx -> candidate
  const [checkedMap, setCheckedMap] = useState({}); // trackIdx -> bool
  const [aformat, setAformat] = useState(defaults?.aformat === "none" ? "mp3" : defaults?.aformat || "mp3");
  const [abitrate, setAbitrate] = useState(defaults?.abitrate || "high");

  const hasApiKeys = Boolean(prefs.spotifyClientId && prefs.spotifyClientSecret);

  const analyze = async (targetUrl) => {
    const u = (targetUrl ?? url).trim();
    if (!u) return;
    setBusy(true);
    setErr("");
    setResult(null);
    try {
      const data = await api("/api/spotify/analyze", { url: u });
      setResult(data);
      const sel = {};
      const chk = {};
      (data.matches || []).forEach((m) => {
        sel[m.index] = m.selectedCandidate || null;
        chk[m.index] = Boolean(m.selectedCandidate);
      });
      setSelectedMap(sel);
      setCheckedMap(chk);
      if (data.matches?.length) {
        toast(`Loaded ${data.matches.length} Spotify track(s) with YouTube matches`, "var(--success)");
      }
    } catch (e) {
      setErr(e.message);
    } finally {
      setBusy(false);
    }
  };

  const queueSelected = async () => {
    if (!result?.matches?.length) return;
    const toQueue = result.matches
      .filter((m) => checkedMap[m.index] && selectedMap[m.index])
      .map((m) => {
        const cand = selectedMap[m.index];
        const artistText = (m.artists || []).join(", ");
        const cleanTitle = artistText ? `${artistText} - ${m.title}` : m.title;
        return {
          url: cand.url,
          title: cleanTitle,
          uploader: artistText || cand.channel,
          thumbnail: m.coverUrl || cand.thumbnail,
          duration: m.duration || cand.duration,
          source: "youtube", // Downloads legitimate matched stream via yt-dlp + FFmpeg audio pipeline
          vformat: "none",
          aformat,
          abitrate,
          folder: result.kind !== "track" ? result.title : "",
          playlistTitle: result.kind !== "track" ? result.title : undefined,
          spotifyMeta: {
            trackName: m.title,
            artists: m.artists,
            album: m.album,
            trackNumber: m.index,
            coverUrl: m.coverUrl,
            spotifyUrl: m.spotifyUrl,
            matchedTitle: cand.title,
            matchedChannel: cand.channel,
          },
        };
      });

    if (!toQueue.length) return toast("Select at least one track with a valid match", "var(--warning)");

    try {
      const r = await api("/api/jobs", {
        items: toQueue,
        dir: saveDir,
        skipDuplicates: prefs.dupeCheck === "skip",
      });
      toast(`Queued ${r.count} matched track(s) for audio download`, "var(--success)");
      onQueued?.();
    } catch (e) {
      toast(e.message, "var(--danger)");
    }
  };

  const selectedCount = (result?.matches || []).filter((m) => checkedMap[m.index] && selectedMap[m.index]).length;

  return (
    <div className="sp-view">
      <div className="notice-box info-box" style={{ marginBottom: 14 }}>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
          <div>
            <b>Spotify DL — Compliant Metadata & Audio Matching</b>
            <div style={{ fontSize: 12.5, color: "var(--text-secondary)", marginTop: 3 }}>
              Reads permitted Spotify track/playlist metadata, searches YouTube / YouTube Music for matching audio, lets you review every match before downloading, and preserves track tags. Grabber never bypasses Spotify DRM.
            </div>
          </div>
          {!hasApiKeys && (
            <button type="button" className="btn" onClick={onOpenAuthSettings}>
              <I n="key" s={14} /> Configure Spotify API
            </button>
          )}
        </div>
      </div>

      <div style={{ display: "flex", gap: 8, marginBottom: 14, flexWrap: "wrap" }}>
        <input
          className="inp"
          style={{ flex: "1 1 320px" }}
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && analyze()}
          placeholder="Paste Spotify track, album, or playlist URL (https://open.spotify.com/...)"
        />
        <button type="button" className="btn pri" disabled={busy || !url.trim()} onClick={() => analyze()}>
          {busy ? <I n="loader" className="spin" /> : <I n="search" />}
          {busy ? "Analyzing & Matching…" : "Analyze Spotify Link"}
        </button>
      </div>

      {err && (
        <div className="notice-box err-box" style={{ marginBottom: 14 }}>
          <b>Could not analyze Spotify link</b>
          <div style={{ marginTop: 4 }}>{err}</div>
        </div>
      )}

      {result?.requiresCredentialsHint && (
        <div className="notice-box warn-box" style={{ marginBottom: 14 }}>
          <b>Limited metadata mode</b>
          <div style={{ marginTop: 4 }}>{result.requiresCredentialsHint}</div>
        </div>
      )}

      {result && (
        <>
          <div className="sp-header">
            <div className="sp-cover">
              {result.coverUrl ? <img src={result.coverUrl} alt="" /> : <I n="disc" s={32} />}
            </div>
            <div style={{ flex: 1, minWidth: 0 }}>
              <span className="tag" style={{ textTransform: "uppercase" }}>{result.kind} · {result.sourceMode}</span>
              <h2 style={{ margin: "6px 0 2px", fontSize: 18 }}>{result.title}</h2>
              <div className="meta">
                <span>{result.subtitle}</span>
                <span>{result.matches?.length || 0} track(s)</span>
              </div>
            </div>
            <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
              <select className="sel" value={aformat} onChange={(e) => setAformat(e.target.value)}>
                {AUDIO_FORMATS.map((f) => <option key={f} value={f}>{FORMAT_LABEL[f]}</option>)}
              </select>
              <select className="sel" value={abitrate} onChange={(e) => setAbitrate(e.target.value)}>
                {BITRATES.map(([k, l]) => <option key={k} value={k}>{l}</option>)}
              </select>
              <button type="button" className="btn pri" disabled={!selectedCount} onClick={queueSelected}>
                <I n="download" /> Download Selected ({selectedCount})
              </button>
            </div>
          </div>

          {result.matches?.length > 0 && (
            <div className="list" style={{ marginTop: 12 }}>
              {result.matches.map((m) => {
                const chosen = selectedMap[m.index];
                return (
                  <div className="row row-check" key={m.index}>
                    <input
                      type="checkbox"
                      className="chk"
                      checked={!!checkedMap[m.index]}
                      disabled={!chosen}
                      onChange={() => setCheckedMap((x) => ({ ...x, [m.index]: !x[m.index] }))}
                    />
                    <Thumb v={{ thumbnail: m.coverUrl, duration: m.duration }} icon="music" />
                    <div style={{ minWidth: 0 }}>
                      <div className="ti">
                        <span style={{ color: "var(--text-secondary)", marginRight: 6 }}>#{m.index}</span>
                        {m.title}
                      </div>
                      <div className="meta">
                        {m.artists?.length > 0 && <span>{m.artists.join(", ")}</span>}
                        {m.album && <span>{m.album}</span>}
                        {m.duration && <span>Spotify {fmtDur(m.duration)}</span>}
                      </div>
                      {m.candidates?.length > 0 ? (
                        <div style={{ display: "flex", alignItems: "center", gap: 8, marginTop: 6, flexWrap: "wrap" }}>
                          <span className="chip" style={{ "--c": (chosen?.score ?? 0) >= 65 ? "var(--success)" : "var(--warning)" }}>
                            Match {chosen?.score ?? 0}%
                          </span>
                          <select
                            className="sel"
                            style={{ maxWidth: 420 }}
                            value={chosen?.url || ""}
                            onChange={(e) => {
                              const found = m.candidates.find((c) => c.url === e.target.value) || null;
                              setSelectedMap((x) => ({ ...x, [m.index]: found }));
                            }}
                          >
                            {m.candidates.map((c) => (
                              <option key={c.url} value={c.url}>
                                [{c.score}%] {c.title} ({c.channel} · {fmtDur(c.duration)})
                              </option>
                            ))}
                          </select>
                        </div>
                      ) : (
                        <div className="err" style={{ marginTop: 4 }}>{m.error || "No YouTube match found"}</div>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </>
      )}

      {!result && !busy && (
        <Empty
          icon="disc"
          title="Spotify DL Music Discovery"
          text="Paste a Spotify track, album, or playlist URL above to fetch metadata, review YouTube / YouTube Music matches, and download audio where authorized."
        />
      )}
    </div>
  );
}
