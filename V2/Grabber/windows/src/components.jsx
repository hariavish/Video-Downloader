import {
  AUDIO_FORMATS,
  BITRATES,
  FORMAT_LABEL,
  PRIORITY_META,
  STATUS,
  VIDEO_FORMATS,
  api,
  describe,
  domain,
  fmtDur,
  fmtEstimate,
  fmtSize,
  normalize,
} from "./helpers.js";
import { I } from "./icons.jsx";

const { useState, useEffect } = React;

export const Toggle = ({ on, set, label, title }) => (
  <button type="button" className="tog" title={title} onClick={() => set(!on)}>
    <span className={"sw" + (on ? " on" : "")} />
    {label && <span>{label}</span>}
  </button>
);

export const VideoSelect = ({ value, onChange, placeholder, noneDisabled }) => (
  <select className="sel" value={value} onChange={(e) => onChange(e.target.value)}>
    {placeholder && <option value="">{placeholder}</option>}
    <option value="none" disabled={noneDisabled}>None (Audio only)</option>
    {VIDEO_FORMATS.map((f) => (
      <option key={f} value={f}>{FORMAT_LABEL[f]}</option>
    ))}
  </select>
);

export const AudioSelect = ({ value, onChange, placeholder, noneDisabled, mp3Disabled }) => (
  <select className="sel" value={value} onChange={(e) => onChange(e.target.value)}>
    {placeholder && <option value="">{placeholder}</option>}
    <option value="none" disabled={noneDisabled}>None (Mute)</option>
    {AUDIO_FORMATS.map((f) => (
      <option key={f} value={f} disabled={f === "mp3" && mp3Disabled}>
        {FORMAT_LABEL[f]}
      </option>
    ))}
  </select>
);

export function Modal({ title, onClose, children, foot, lg, xl }) {
  return (
    <div className="ov" onMouseDown={onClose}>
      <div className={"mod" + (lg ? " lg" : "") + (xl ? " xl" : "")} onMouseDown={(e) => e.stopPropagation()}>
        <div className="mh">
          <span>{title}</span>
          <button type="button" className="btn gh ib" onClick={onClose}>
            <I n="x" />
          </button>
        </div>
        <div className={lg || xl ? "mb-fill" : "mb2"}>{children}</div>
        {foot && <div className="mf">{foot}</div>}
      </div>
    </div>
  );
}

export function SpeedInput({ label, value, onSave, note }) {
  const parse = (v) => {
    const m = /^(\d+(?:\.\d+)?)([KkMmGg]?)$/.exec(String(v || "").trim());
    if (!m) return { num: "", unit: "MB/s" };
    const n = parseFloat(m[1]);
    const u = m[2].toUpperCase();
    return u === "K" ? { num: String(n), unit: "KB/s" } : u === "G" ? { num: String(n * 1024), unit: "MB/s" } : { num: String(n), unit: "MB/s" };
  };
  const [{ num, unit }, st] = useState(parse(value));
  useEffect(() => st(parse(value)), [value]);
  const combine = (n, u) => `${n}${u === "MB/s" ? "M" : "K"}`;
  const save = (n, u) => {
    if (n !== "" && Number(n) > 0 && combine(n, u) !== value) onSave(combine(n, u));
  };
  return (
    <div className="fr">
      <span>
        {label}
        {note && <small>{note}</small>}
      </span>
      <span style={{ display: "flex", gap: 6 }}>
        <input
          className="inp"
          style={{ width: 92, borderColor: num !== "" && Number(num) > 0 ? "" : "var(--danger)" }}
          type="number"
          min="1"
          step="any"
          value={num}
          onChange={(e) => st({ num: e.target.value, unit })}
          onBlur={() => save(num, unit)}
        />
        <select
          className="sel"
          value={unit}
          onChange={(e) => {
            st({ num, unit: e.target.value });
            save(num, e.target.value);
          }}
        >
          <option>MB/s</option>
          <option>KB/s</option>
        </select>
      </span>
    </div>
  );
}

export const Thumb = ({ v, icon }) => {
  const [bad, setBad] = useState(false);
  useEffect(() => setBad(false), [v.thumbnail]);
  return (
    <div className="th">
      {v.thumbnail && !bad ? <img src={v.thumbnail} alt="" onError={() => setBad(true)} /> : <I n={icon || "film"} s={22} />}
      {v.duration ? <em>{fmtDur(v.duration)}</em> : null}
    </div>
  );
};

export const TS = ({ l, children }) => (
  <label className="ts">
    <span>{l}</span>
    {children}
  </label>
);

export const Empty = ({ icon, title, text, action, onAction, secondaryAction, onSecondaryAction }) => (
  <div className="empty">
    <div className="eic">
      <I n={icon} s={28} />
    </div>
    <h3>{title}</h3>
    <p>{text}</p>
    <div style={{ display: "flex", gap: 8, flexWrap: "wrap", justifyContent: "center" }}>
      {action && (
        <button type="button" className="btn pri" onClick={onAction}>
          {action}
        </button>
      )}
      {secondaryAction && (
        <button type="button" className="btn" onClick={onSecondaryAction}>
          {secondaryAction}
        </button>
      )}
    </div>
  </div>
);

export function QueueRow({ v, queues = [], update, remove, selected, onToggleSelect, isDuplicate }) {
  const [est, setEst] = useState(undefined);
  const sp = v.source === "spotify";
  const vOn = v.vformat !== "none";
  const aOn = v.aformat !== "none";

  const engine = v.engine; // "hls" | "direct" | undefined (yt-dlp)
  useEffect(() => {
    if (engine) {   // streams carry their own sizes from analysis: no yt-dlp lookup
      const variant = (v.streamInfo?.variants || []).find((x) => x.label === v.quality);
      const bytes = engine === "direct" ? v.streamInfo?.size : variant?.estimatedBytes;
      setEst(bytes ? { bytes, precision: engine === "direct" ? "exact" : "approx" } : { bytes: null, precision: "unknown" });
      if (bytes && bytes !== v.estimatedBytes) update(v.id, { estimatedBytes: bytes });
      return;
    }
    setEst(undefined);
    const t = setTimeout(() => {
      api("/api/estimate", {
        url: v.url,
        source: v.source,
        duration: v.duration,
        vformat: v.vformat,
        aformat: v.aformat,
        quality: v.quality,
        abitrate: v.abitrate,
      })
        .then((r) => {
          setEst(r);
          if (r?.bytes && r.bytes !== v.estimatedBytes) update(v.id, { estimatedBytes: r.bytes });
        })
        .catch(() => setEst({ bytes: null, precision: "unknown" }));
    }, 260);
    return () => clearTimeout(t);
  }, [v.url, v.vformat, v.aformat, v.quality, v.abitrate]);

  const set = (p) => update(v.id, normalize({ ...v, ...p }));

  return (
    <div className={"row row-check" + (selected ? " sel-row" : "")}>
      <input
        type="checkbox"
        className="chk"
        checked={!!selected}
        onChange={() => onToggleSelect?.(v.id)}
        title="Select item"
      />
      <Thumb v={v} icon={sp ? "music" : "film"} />
      <div style={{ minWidth: 0 }}>
        <div className="ti" title={v.title}>
          {v.title}
          {isDuplicate && <span className="tag warn-tag" style={{ marginLeft: 8 }}>Duplicate</span>}
        </div>
        <div className="meta">
          {v.uploader && <span>{v.uploader}</span>}
          <span>{domain(v.url)}</span>
          <span title={est?.resolution ? `Selected stream: ${est.resolution} ${est.videoCodec || ""}` : ""}>
            {est === undefined ? "Estimating size…" : fmtEstimate(est)}
          </span>
        </div>
        <div style={{ display: "flex", flexWrap: "wrap", gap: 6, marginTop: 6 }}>
          {engine && (
            <>
              <span className="tag" title={engine === "hls" ? "Segments are copied as they are: no re-encoding, original quality" : "The file is saved exactly as the server provides it"}>
                {engine === "hls" ? "HLS · stream copy" : "Direct file"}
              </span>
              {v.streamInfo?.encryption && <span className="tag" title="Standard AES-128 stream encryption with an openly available key">{v.streamInfo.encryption}</span>}
              {v.streamInfo?.hasSeparateAudio && <span className="tag">Audio merged</span>}
              {engine === "hls" && (
                <>
                  {v.qualities.length > 1 && (
                    <select className="sel" title="Quality offered by this stream" value={v.quality} onChange={(e) => update(v.id, { quality: e.target.value })}>
                      {v.qualities.map((q) => <option key={q}>{q}</option>)}
                    </select>
                  )}
                  <select className="sel" title="Output container (video is never re-encoded)" value={v.container || "auto"} onChange={(e) => update(v.id, { container: e.target.value })}>
                    <option value="auto">Auto (MP4, or MKV if needed)</option>
                    <option value="mp4">MP4</option>
                    <option value="mkv">MKV</option>
                  </select>
                </>
              )}
            </>
          )}
          {!engine && !sp && <VideoSelect value={v.vformat} noneDisabled={!aOn} onChange={(f) => set({ vformat: f })} />}
          {!engine && vOn && (
            <select className="sel" value={v.quality} onChange={(e) => set({ quality: e.target.value })}>
              {v.qualities.map((q) => (
                <option key={q}>{q}</option>
              ))}
            </select>
          )}
          {!engine && <AudioSelect value={v.aformat} noneDisabled={!vOn} mp3Disabled={vOn} onChange={(f) => set({ aformat: f })} />}
          {!engine && !vOn && aOn && (
            <select className="sel" value={v.abitrate} onChange={(e) => set({ abitrate: e.target.value })}>
              {BITRATES.map(([k, l]) => (
                <option key={k} value={k}>{l}</option>
              ))}
            </select>
          )}
          {queues.length > 1 && (
            <select
              className="sel"
              title="Target queue"
              value={v.queueId || "default"}
              onChange={(e) => update(v.id, { queueId: e.target.value })}
            >
              {queues.map((q) => (
                <option key={q.id} value={q.id}>{q.name}</option>
              ))}
            </select>
          )}
          <select
            className="sel"
            title="Priority"
            value={v.priority || "normal"}
            onChange={(e) => update(v.id, { priority: e.target.value })}
          >
            <option value="high">High priority</option>
            <option value="normal">Normal priority</option>
            <option value="low">Low priority</option>
          </select>
        </div>
      </div>
      <button type="button" className="btn gh ib" title="Remove from staging list" onClick={() => remove(v.id)}>
        <I n="trash" />
      </button>
    </div>
  );
}

export function JobRow({
  j,
  queues = [],
  selected,
  onToggleSelect,
  ask,
  onRetry,
  onDetails,
  onOpen,
  onContextMenu,
  showQueueReorder,
  onReorder,
}) {
  const act = (action, extra = {}) => api("/api/jobs/action", { action, id: j.id, ...extra }).catch(() => {});
  const [lbl, ic, col] = STATUS[j.status] || STATUS.queued;
  const proc = j.status === "downloading" && j.progress >= 99;
  const pri = PRIORITY_META[j.priority || "normal"];
  const queueName = queues.find((q) => q.id === j.queueId)?.name;

  const elapsedSec = j.status === "downloading" && j.startedAt ? Math.max(0, Math.round((Date.now() - j.startedAt) / 1000)) : 0;
  const elapsedText = elapsedSec ? `${Math.floor(elapsedSec / 60)}:${String(elapsedSec % 60).padStart(2, "0")}` : "";
  const sizeText = j.status === "done"
    ? fmtSize(j.actual?.size || j.totalBytes || j.estimatedBytes)
    : j.totalBytes > 0
    ? `${fmtSize(j.downloadedBytes)} / ${fmtSize(j.totalBytes)}`
    : j.status === "downloading" && j.downloadedBytes > 0
    ? `${fmtSize(j.downloadedBytes)}${j.estimatedBytes ? ` of ~${fmtSize(j.estimatedBytes)}` : ""}`
    : j.estimatedBytes
    ? `~${fmtSize(j.estimatedBytes)}`
    : "";

  return (
    <div
      className={"row row-check" + (selected ? " sel-row" : "")}
      onContextMenu={(e) => {
        if (onContextMenu) {
          e.preventDefault();
          onContextMenu(e, j);
        }
      }}
    >
      <input
        type="checkbox"
        className="chk"
        checked={!!selected}
        onChange={() => onToggleSelect?.(j.id)}
        title="Select download"
      />
      <Thumb v={j} icon={j.vformat === "none" ? "music" : "film"} />
      <div style={{ minWidth: 0 }}>
        <div className="ti" title={j.title}>
          {j.title}
          {j.auto && <span className="tag" style={{ marginLeft: 8 }}>Auto</span>}
          {j.engine && <span className="tag" style={{ marginLeft: 6 }}>{j.engine === "hls" ? "HLS" : "Direct"}</span>}
          {j.priority && j.priority !== "normal" && (
            <span className="tag" style={{ marginLeft: 6, color: pri.color, borderColor: pri.color }}>
              {pri.label}
            </span>
          )}
          {queueName && queues.length > 1 && <span className="tag" style={{ marginLeft: 6 }}>{queueName}</span>}
          {j.fileMissing && <span className="tag warn-tag" style={{ marginLeft: 6 }}>File missing</span>}
        </div>
        <div className="meta">
          <span className="chip" style={{ "--c": proc ? "var(--warning)" : col }}>
            <I n={proc ? "loader" : ic} s={11} className={proc ? "spin" : ""} />
            {proc ? "Processing" : lbl}
            {j.status === "downloading" && !proc ? ` ${Math.floor(j.progress)}%` : ""}
          </span>
          {j.uploader && <span>{j.uploader}</span>}
          <span>{describe(j)}</span>
          {j.actual?.resolutionLabel && j.vformat !== "none" && (
            <span title={`Verified by FFprobe: ${j.actual.width}x${j.actual.height} (${j.actual.vcodec || ""})`}>
              Actual: {j.actual.resolutionLabel}
            </span>
          )}
          {sizeText && <span>{sizeText}</span>}
          {j.status === "downloading" && j.speed && <span>{j.speed}</span>}
          {j.status === "downloading" && j.eta && <span>ETA {j.eta}</span>}
          {elapsedText && <span title="Time since this download started">Elapsed {elapsedText}</span>}
          {j.status === "downloading" && j.rateLimit && <span title="Configured speed limit (actual speed is shown separately)">Limit {j.rateLimit}</span>}
        </div>
        {j.status !== "done" && (
          <div className="bar">
            <i
              style={{
                width: `${j.status === "error" ? 100 : j.progress}%`,
                background: j.status === "error" ? "var(--danger)" : j.status === "paused" ? "var(--warning)" : "",
              }}
            />
          </div>
        )}
        {j.status === "error" && <div className="err" style={{ marginTop: 4 }}>{j.error}</div>}
      </div>
      <div className="acts">
        {showQueueReorder && (j.status === "queued" || j.status === "paused") && (
          <>
            <button type="button" className="btn gh ib" title="Move up" onClick={() => onReorder?.(j.id, "up")}>
              <I n="arrowUp" s={14} />
            </button>
            <button type="button" className="btn gh ib" title="Move down" onClick={() => onReorder?.(j.id, "down")}>
              <I n="arrowDown" s={14} />
            </button>
          </>
        )}
        {((j.status === "downloading" && j.engine !== "hls") || j.status === "queued") && (
          <button type="button" className="btn gh ib" title="Pause" onClick={() => act("pause")}>
            <I n="pause" />
          </button>
        )}
        {j.status === "paused" && (
          <button type="button" className="btn gh ib" title="Resume" onClick={() => act("resume")}>
            <I n="play" />
          </button>
        )}
        {j.status === "error" && (
          <button type="button" className="btn gh ib" title="Retry" onClick={() => onRetry(j)}>
            <I n="retry" />
          </button>
        )}
        {j.status === "done" && !j.fileMissing && (
          <>
            <button type="button" className="btn gh ib" title="Open file" onClick={() => onOpen(j, "file")}>
              <I n="play" />
            </button>
            <button type="button" className="btn gh ib" title="Show in folder" onClick={() => onOpen(j, "folder")}>
              <I n="folder" />
            </button>
          </>
        )}
        <button type="button" className="btn gh ib" title="Details" onClick={() => onDetails(j)}>
          <I n="info" />
        </button>
        <button
          type="button"
          className="btn gh ib"
          title={j.status === "done" ? "Remove from list" : "Cancel & remove"}
          onClick={() =>
            ask(
              j.status === "done"
                ? "Remove this item from the list? The downloaded file stays on disk."
                : "Cancel and remove this download? Temporary partial files will be cleaned up.",
              () => act("remove"),
            )
          }
        >
          <I n="trash" />
        </button>
      </div>
    </div>
  );
}

export function ContextMenu({ menu, onClose }) {
  if (!menu) return null;
  const left = Math.min(menu.x, window.innerWidth - 220);
  const top = Math.min(menu.y, window.innerHeight - menu.items.length * 34 - 20);
  return (
    <div className="ctx-ov" onMouseDown={onClose} onContextMenu={(e) => { e.preventDefault(); onClose(); }}>
      <div className="ctx-menu" style={{ left, top }} onMouseDown={(e) => e.stopPropagation()}>
        {menu.items.map((it, idx) =>
          it === "-" ? (
            <div key={idx} className="dsep" />
          ) : (
            <button
              key={idx}
              type="button"
              className={"di" + (it.danger ? " dng" : "")}
              disabled={it.disabled}
              onClick={() => {
                onClose();
                it.onClick?.();
              }}
            >
              <span style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
                {it.icon && <I n={it.icon} s={14} />}
                {it.label}
              </span>
              {it.shortcut && <i>{it.shortcut}</i>}
            </button>
          ),
        )}
      </div>
    </div>
  );
}

const TOKENS = [
  ["%(title)s", "Title"],
  ["%(uploader)s", "Channel"],
  ["%(playlist_title)s", "Playlist"],
  ["%(upload_date)s", "Date"],
  ["%(resolution)s", "Resolution"],
  ["%(id)s", "Video ID"],
];

export function FilenameBuilder({ value, onSave }) {
  const [val, setVal] = useState(value || "%(title)s.%(ext)s");
  useEffect(() => setVal(value || "%(title)s.%(ext)s"), [value]);
  const preview = val
    .replace(/%\(title\)s/g, "Amazing 4K Documentary")
    .replace(/%\(uploader\)s/g, "CreatorStudio")
    .replace(/%\(playlist_title\)s/g, "Favorites")
    .replace(/%\(upload_date\)s/g, "20261210")
    .replace(/%\(resolution\)s/g, "3840x2160")
    .replace(/%\(id\)s/g, "dQw4w9WgXcQ")
    .replace(/%\(ext\)s/g, "mp4");

  const insert = (tok) => {
    const clean = val.replace(/\.%\(ext\)s$/, "");
    const next = (clean ? `${clean} - ${tok}` : tok) + ".%(ext)s";
    setVal(next);
    onSave(next);
  };

  return (
    <div className="fr" style={{ flexDirection: "column", alignItems: "stretch", gap: 8 }}>
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
        <span>
          Filename template
          <small>Preview: {preview}</small>
        </span>
        <input
          className="inp"
          style={{ width: 260 }}
          value={val}
          onChange={(e) => setVal(e.target.value)}
          onBlur={() => val.trim() && onSave(val.trim())}
        />
      </div>
      <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
        {TOKENS.map(([tok, lbl]) => (
          <button key={tok} type="button" className="btn token-btn" onClick={() => insert(tok)}>
            + {lbl}
          </button>
        ))}
      </div>
    </div>
  );
}
