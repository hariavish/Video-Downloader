import { Empty, JobRow, Modal, Thumb } from "./components.jsx";
import { STATUS, api, describe, domain, fmtDur, fmtRelTime, fmtSize, fmtSpeed } from "./helpers.js";
import { I } from "./icons.jsx";

const { useState, useMemo, useEffect } = React;

function SpeedSparkline({ samples }) {
  const w = 220;
  const h = 44;
  const max = Math.max(1024 * 256, ...samples);
  const pts = samples
    .map((v, i) => {
      const x = samples.length > 1 ? (i / (samples.length - 1)) * w : w;
      const y = h - 4 - (v / max) * (h - 8);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  const area = `0,${h} ${pts} ${w},${h}`;
  return (
    <svg width="100%" height={h} viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" className="spark">
      <polygon points={area} fill="color-mix(in srgb, var(--accent) 18%, transparent)" />
      <polyline points={pts} fill="none" stroke="var(--accent)" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

export function DashboardPanel({ jobs, queues, storage, speedHistory, compactStyle, onNavigate, onOpenSettings }) {
  const active = jobs.filter((j) => j.status === "downloading");
  const queued = jobs.filter((j) => j.status === "queued");
  const paused = jobs.filter((j) => j.status === "paused");
  const done = jobs.filter((j) => j.status === "done");
  const failed = jobs.filter((j) => j.status === "error");

  const combinedSpeed = active.reduce((acc, j) => acc + (j.speedBytes || 0), 0);
  const totalDownloaded = done.reduce((acc, j) => acc + (j.actual?.size || j.totalBytes || 0), 0);
  const freePct = storage?.totalBytes ? Math.round((storage.freeBytes / storage.totalBytes) * 100) : null;

  if (compactStyle) {
    return (
      <div className="dash-strip">
        <div className="dash-pill" onClick={() => onNavigate("all")}>
          <I n="download" s={14} /> <b>{active.length}</b> Active · <b>{queued.length}</b> Queued
        </div>
        <div className="dash-pill" onClick={() => onNavigate("history")}>
          <I n="check" s={14} /> <b>{done.length}</b> Done ({fmtSize(totalDownloaded)})
        </div>
        {paused.length > 0 && (
          <div className="dash-pill" style={{ color: "var(--warning)" }} onClick={() => onNavigate("all")}>
            <I n="pause" s={14} /> <b>{paused.length}</b> Paused
          </div>
        )}
        {failed.length > 0 && (
          <div className="dash-pill" style={{ color: "var(--danger)" }} onClick={() => onNavigate("all")}>
            <I n="alert" s={14} /> <b>{failed.length}</b> Failed
          </div>
        )}
        <div className="dash-pill" onClick={() => onOpenSettings("connection")}>
          <I n="wifi" s={14} /> <b>{fmtSpeed(combinedSpeed)}</b>
        </div>
        {storage?.freeBytes > 0 && (
          <div className="dash-pill" style={{ marginLeft: "auto" }} title={`Drive ${storage.driveLabel} · Grabber folder: ${fmtSize(storage.grabberBytes)}`}>
            <I n="harddrive" s={14} /> {fmtSize(storage.freeBytes)} free
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="dash-grid">
      <div className="dash-card">
        <div className="dc-lbl">Downloads Overview</div>
        <div className="dc-stats">
          <div onClick={() => onNavigate("all")}><b>{active.length}</b><span>Active</span></div>
          <div onClick={() => onNavigate("queues")}><b>{queued.length}</b><span>Queued</span></div>
          <div onClick={() => onNavigate("all")}><b>{paused.length}</b><span>Paused</span></div>
          <div onClick={() => onNavigate("history")}><b>{done.length}</b><span>Done</span></div>
          <div onClick={() => onNavigate("all")} style={{ color: failed.length ? "var(--danger)" : undefined }}><b>{failed.length}</b><span>Failed</span></div>
        </div>
      </div>

      <div className="dash-card">
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "baseline" }}>
          <div className="dc-lbl">Combined Speed</div>
          <b style={{ color: "var(--accent)", fontSize: 15 }}>{fmtSpeed(combinedSpeed)}</b>
        </div>
        <SpeedSparkline samples={speedHistory} />
        <div className="meta" style={{ marginTop: 2 }}>
          <span>Total downloaded: {fmtSize(totalDownloaded)}</span>
        </div>
      </div>

      <div className="dash-card">
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "baseline" }}>
          <div className="dc-lbl">Storage ({storage?.driveLabel || "Disk"})</div>
          <b>{storage?.freeBytes ? `${fmtSize(storage.freeBytes)} free` : storage ? "Not available" : "Checking…"}</b>
        </div>
        {freePct !== null && (
          <div className="bar" style={{ marginTop: 10 }}>
            <i style={{ width: `${100 - freePct}%`, background: freePct < 10 ? "var(--danger)" : "var(--accent)" }} />
          </div>
        )}
        <div className="meta" style={{ marginTop: 8 }}>
          <span>Grabber folder: {fmtSize(storage?.grabberBytes || 0)}</span>
          <span>Queues: {queues.filter((q) => !q.paused).length}/{queues.length} active</span>
        </div>
      </div>
    </div>
  );
}

export function QueuesView({ queues, jobs, onRefreshQueues, onJobAction, onReorder, onRetry, onDetails, onOpen, ask, toast }) {
  const [name, setName] = useState("");
  const [maxParallel, setMaxParallel] = useState("3");
  const [speedLimit, setSpeedLimit] = useState("");
  const [activeQ, setActiveQ] = useState("default");

  const createQueue = async () => {
    if (!name.trim()) return;
    try {
      await api("/api/queues", { action: "create", name: name.trim(), maxParallel: Number(maxParallel), speedLimit: speedLimit.trim() });
      setName("");
      setSpeedLimit("");
      onRefreshQueues();
      toast("Queue created", "var(--success)");
    } catch (e) {
      toast(e.message, "var(--danger)");
    }
  };

  const togglePauseQueue = async (q) => {
    await api("/api/queues", { action: "update", id: q.id, paused: !q.paused });
    onRefreshQueues();
    toast(q.paused ? `Queue "${q.name}" resumed` : `Queue "${q.name}" paused`);
  };

  const deleteQueue = (q) => {
    ask(`Delete queue "${q.name}"? Its jobs will move to Main Queue.`, async () => {
      await api("/api/queues", { action: "delete", id: q.id });
      if (activeQ === q.id) setActiveQ("default");
      onRefreshQueues();
    });
  };

  const qJobs = jobs
    .filter((j) => (j.queueId || "default") === activeQ)
    .sort((a, b) => (a.order || 0) - (b.order || 0));

  return (
    <div>
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginBottom: 14 }}>
        <input className="inp" style={{ flex: "1 1 200px" }} placeholder="New queue name (e.g. Night 4K, Music)" value={name} onChange={(e) => setName(e.target.value)} />
        <select className="sel" value={maxParallel} onChange={(e) => setMaxParallel(e.target.value)} title="Simultaneous downloads in this queue">
          {["1", "2", "3", "4", "5", "6"].map((n) => <option key={n} value={n}>{n} parallel</option>)}
        </select>
        <input className="inp" style={{ width: 130 }} placeholder="Limit (e.g. 2M)" value={speedLimit} onChange={(e) => setSpeedLimit(e.target.value)} />
        <button type="button" className="btn pri" disabled={!name.trim()} onClick={createQueue}>
          <I n="plus" /> Create Queue
        </button>
      </div>

      <div className="q-grid">
        {queues.map((q) => {
          const count = jobs.filter((j) => (j.queueId || "default") === q.id && j.status !== "done").length;
          const active = q.id === activeQ;
          return (
            <div key={q.id} className={"dash-card q-card" + (active ? " on" : "")} onClick={() => setActiveQ(q.id)}>
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
                <b className="ti">{q.name}</b>
                <span className="chip" style={{ "--c": q.paused ? "var(--warning)" : "var(--success)" }}>
                  {q.paused ? "Paused" : "Active"}
                </span>
              </div>
              <div className="meta" style={{ marginTop: 6 }}>
                <span>{count} pending</span>
                <span>Max {q.maxParallel} parallel</span>
                <span>{q.speedLimit ? `Cap ${q.speedLimit}` : "Global speed"}</span>
              </div>
              <div style={{ display: "flex", gap: 6, marginTop: 10 }} onClick={(e) => e.stopPropagation()}>
                <button type="button" className="btn" onClick={() => togglePauseQueue(q)}>
                  <I n={q.paused ? "play" : "pause"} s={14} /> {q.paused ? "Start / Resume" : "Pause Queue"}
                </button>
                {q.id !== "default" && (
                  <button type="button" className="btn gh ib" title="Delete queue" onClick={() => deleteQueue(q)}>
                    <I n="trash" s={14} />
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>

      <div className="sec">Jobs in {queues.find((x) => x.id === activeQ)?.name || "Queue"} ({qJobs.length})</div>
      {qJobs.length === 0 ? (
        <Empty icon="layers" title="Queue is empty" text="Assign downloads to this queue when adding links or from bulk actions." />
      ) : (
        <div className="list">
          {qJobs.map((j) => (
            <JobRow
              key={j.id}
              j={j}
              queues={queues}
              ask={ask}
              onRetry={onRetry}
              onDetails={onDetails}
              onOpen={onOpen}
              showQueueReorder
              onReorder={onReorder}
            />
          ))}
        </div>
      )}
    </div>
  );
}

export function SchedulerView({ schedules, queues, defaults, saveDir, onRefresh, toast }) {
  const defaultLocal = () => {
    const d = new Date(Date.now() + 3600000);
    return new Date(d.getTime() - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
  };
  const [editing, setEditing] = useState(null);
  const [name, setName] = useState("");
  const [targetType, setTargetType] = useState("url");
  const [url, setUrl] = useState("");
  const [queueId, setQueueId] = useState("default");
  const [runAt, setRunAt] = useState(defaultLocal());
  const [recurrence, setRecurrence] = useState("once");

  const startEdit = (s) => {
    setEditing(s.id);
    setName(s.name);
    setTargetType(s.targetType);
    setUrl(s.url || "");
    setQueueId(s.queueId || "default");
    setRecurrence(s.recurrence || "once");
    const d = new Date(s.nextRun || s.runAt);
    setRunAt(new Date(d.getTime() - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16));
  };

  const resetForm = () => {
    setEditing(null);
    setName("");
    setUrl("");
    setRunAt(defaultLocal());
    setRecurrence("once");
  };

  const save = async () => {
    try {
      await api("/api/schedules", {
        action: editing ? "update" : "create",
        id: editing,
        name: name.trim() || (targetType === "queue" ? "Start Queue" : "Scheduled Download"),
        targetType,
        url: targetType === "url" ? url.trim() : undefined,
        queueId,
        runAt: new Date(runAt).toISOString(),
        recurrence,
        options: { ...defaults, dir: saveDir },
      });
      resetForm();
      onRefresh();
      toast(editing ? "Schedule updated" : "Schedule created", "var(--success)");
    } catch (e) {
      toast(e.message, "var(--danger)");
    }
  };

  return (
    <div>
      <div className="notice-box info-box" style={{ marginBottom: 14 }}>
        <b>Persistent Background Scheduler</b>
        <div style={{ fontSize: 12.5, color: "var(--text-secondary)", marginTop: 3 }}>
          Scheduled jobs survive application restarts. Grabber must remain running (or minimized to the system tray in Settings → General) for scheduled downloads to execute at their set time.
        </div>
      </div>

      <div className="dash-card" style={{ marginBottom: 14 }}>
        <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(180px, 1fr))", gap: 8 }}>
          <input className="inp" placeholder="Schedule name" value={name} onChange={(e) => setName(e.target.value)} />
          <select className="sel" value={targetType} onChange={(e) => setTargetType(e.target.value)}>
            <option value="url">Download URL / Playlist</option>
            <option value="queue">Start a Queue</option>
          </select>
          {targetType === "url" ? (
            <input className="inp" placeholder="https://youtube.com/..." value={url} onChange={(e) => setUrl(e.target.value)} />
          ) : (
            <select className="sel" value={queueId} onChange={(e) => setQueueId(e.target.value)}>
              {queues.map((q) => <option key={q.id} value={q.id}>{q.name}</option>)}
            </select>
          )}
          <input className="inp" type="datetime-local" value={runAt} onChange={(e) => setRunAt(e.target.value)} />
          <select className="sel" value={recurrence} onChange={(e) => setRecurrence(e.target.value)}>
            <option value="once">Run once</option>
            <option value="daily">Daily</option>
            <option value="weekly">Weekly</option>
          </select>
        </div>
        <div style={{ display: "flex", gap: 8, marginTop: 10 }}>
          <button type="button" className="btn pri" disabled={targetType === "url" && !url.trim()} onClick={save}>
            <I n="calendar" /> {editing ? "Save Changes" : "Add Schedule"}
          </button>
          {editing && <button type="button" className="btn" onClick={resetForm}>Cancel Edit</button>}
        </div>
      </div>

      {schedules.length === 0 ? (
        <Empty icon="calendar" title="No scheduled downloads" text="Schedule a video, playlist, or queue to start automatically at a chosen date and time." />
      ) : (
        <div className="list">
          {schedules.map((s) => (
            <div className="row" style={{ gridTemplateColumns: "auto 1fr auto" }} key={s.id}>
              <div className="av" style={{ borderRadius: 10 }}><I n="clock" /></div>
              <div style={{ minWidth: 0 }}>
                <div className="ti">{s.name}</div>
                <div className="meta">
                  <span className="chip" style={{ "--c": s.enabled ? "var(--success)" : "var(--warning)" }}>
                    {s.enabled ? "Scheduled" : "Paused / Done"}
                  </span>
                  <span>{s.targetType === "queue" ? `Queue: ${queues.find((q) => q.id === s.queueId)?.name || s.queueId}` : domain(s.url)}</span>
                  <span>Next: {new Date(s.nextRun || s.runAt).toLocaleString()}</span>
                  <span>Repeat: {s.recurrence}</span>
                  {s.lastStatus && <span>Last: {s.lastStatus}</span>}
                </div>
              </div>
              <div className="acts">
                <button type="button" className="btn gh ib" title="Run now" onClick={() => api("/api/schedules", { action: "run-now", id: s.id }).then(onRefresh)}>
                  <I n="play" />
                </button>
                <button type="button" className="btn gh ib" title={s.enabled ? "Pause" : "Resume"} onClick={() => api("/api/schedules", { action: "update", id: s.id, enabled: !s.enabled }).then(onRefresh)}>
                  <I n={s.enabled ? "pause" : "retry"} />
                </button>
                <button type="button" className="btn gh ib" title="Edit" onClick={() => startEdit(s)}>
                  <I n="sliders" />
                </button>
                <button type="button" className="btn gh ib" title="Remove" onClick={() => api("/api/schedules", { action: "delete", id: s.id }).then(onRefresh)}>
                  <I n="trash" />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function MediaLibraryView({ jobs, saveDir, onOpen, toast }) {
  const [mediaTab, setMediaTab] = useState("all"); // all | video | audio
  const [groupBy, setGroupBy] = useState("none"); // none | playlist | channel | date | format
  const [sortBy, setSortBy] = useState("date"); // date | name | size
  const [q, setQ] = useState("");
  const [scanned, setScanned] = useState([]);
  const [previewItem, setPreviewItem] = useState(null);

  const scanFolder = async () => {
    try {
      const files = await api(`/api/library/scan?dir=${encodeURIComponent(saveDir || "")}`);
      setScanned(files);
      toast(`Scanned folder: found ${files.length} media file(s)`);
    } catch (e) {
      toast(e.message, "var(--danger)");
    }
  };

  useEffect(() => {
    scanFolder();
  }, [saveDir]);

  // Combine verified completed jobs + folder scan without duplicates
  const libraryItems = useMemo(() => {
    const byFile = new Map();
    for (const j of jobs) {
      if (j.status !== "done" || !j.file || j.fileMissing) continue;
      byFile.set(j.file.toLowerCase(), {
        id: j.id,
        file: j.file,
        title: j.title,
        isAudio: j.vformat === "none",
        thumbnail: j.thumbnail,
        duration: j.actual?.duration || j.duration,
        size: j.actual?.size || j.totalBytes || 0,
        format: j.vformat === "none" ? j.aformat.toUpperCase() : j.vformat.toUpperCase(),
        resolution: j.actual?.resolutionLabel || j.quality,
        playlist: j.playlistTitle || j.folder || "Unsorted",
        channel: j.uploader || "Unknown Channel",
        date: j.completedAt || j.createdAt || Date.now(),
        job: j,
      });
    }
    for (const f of scanned) {
      if (byFile.has(f.file.toLowerCase())) continue;
      byFile.set(f.file.toLowerCase(), {
        id: "scan_" + f.file,
        file: f.file,
        title: f.name,
        isAudio: f.isAudio,
        thumbnail: null,
        duration: null,
        size: f.size,
        format: f.ext.toUpperCase(),
        resolution: "",
        playlist: f.folder || "Unsorted",
        channel: "Local Folder",
        date: f.mtime,
        job: null,
      });
    }
    return [...byFile.values()]
      .filter((it) => {
        if (mediaTab === "video" && it.isAudio) return false;
        if (mediaTab === "audio" && !it.isAudio) return false;
        if (q.trim()) {
          const s = q.toLowerCase();
          return it.title.toLowerCase().includes(s) || it.channel.toLowerCase().includes(s) || it.playlist.toLowerCase().includes(s);
        }
        return true;
      })
      .sort((a, b) => (sortBy === "name" ? a.title.localeCompare(b.title) : sortBy === "size" ? b.size - a.size : b.date - a.date));
  }, [jobs, scanned, mediaTab, q, sortBy]);

  const grouped = useMemo(() => {
    if (groupBy === "none") return [["All Media", libraryItems]];
    const m = new Map();
    for (const it of libraryItems) {
      const k =
        groupBy === "playlist"
          ? it.playlist
          : groupBy === "channel"
          ? it.channel
          : groupBy === "format"
          ? it.format
          : new Date(it.date).toLocaleDateString();
      if (!m.has(k)) m.set(k, []);
      m.get(k).push(it);
    }
    return [...m.entries()];
  }, [libraryItems, groupBy]);

  return (
    <div>
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center", marginBottom: 12 }}>
        <div className="seg">
          {[["all", "All"], ["video", "Video"], ["audio", "Audio"]].map(([k, l]) => (
            <button key={k} type="button" className={mediaTab === k ? "on" : ""} onClick={() => setMediaTab(k)}>{l}</button>
          ))}
        </div>
        <label className="search">
          <I n="search" s={14} />
          <input placeholder="Search library…" value={q} onChange={(e) => setQ(e.target.value)} />
        </label>
        <select className="sel" value={groupBy} onChange={(e) => setGroupBy(e.target.value)}>
          <option value="none">No grouping</option>
          <option value="playlist">Group by Playlist</option>
          <option value="channel">Group by Channel</option>
          <option value="date">Group by Date</option>
          <option value="format">Group by Format</option>
        </select>
        <select className="sel" value={sortBy} onChange={(e) => setSortBy(e.target.value)}>
          <option value="date">Sort by Date</option>
          <option value="name">Sort by Name</option>
          <option value="size">Sort by Size</option>
        </select>
        <button type="button" className="btn" onClick={scanFolder}><I n="retry" s={14} /> Scan Folder</button>
      </div>

      {libraryItems.length === 0 ? (
        <Empty icon="library" title="Media Library is empty" text="Completed downloads and media files in your download folder will appear here." />
      ) : (
        grouped.map(([groupName, list]) => (
          <div key={groupName}>
            {groupBy !== "none" && <div className="sec">{groupName} ({list.length})</div>}
            <div className="lib-grid">
              {list.map((it) => (
                <div className="lib-card" key={it.id}>
                  <div className="lib-thumb" onClick={() => setPreviewItem(it)} title="Preview media">
                    {it.thumbnail ? <img src={it.thumbnail} alt="" /> : <I n={it.isAudio ? "music" : "film"} s={30} />}
                    <span className="lib-play"><I n="play" s={16} /></span>
                    {it.duration ? <em>{fmtDur(it.duration)}</em> : null}
                  </div>
                  <div className="ti" title={it.title} style={{ marginTop: 8 }}>{it.title}</div>
                  <div className="meta">
                    <span>{it.format}{it.resolution && !it.isAudio ? ` · ${it.resolution}` : ""}</span>
                    <span>{fmtSize(it.size)}</span>
                  </div>
                  <div className="meta"><span>{it.channel}</span></div>
                  <div style={{ display: "flex", gap: 6, marginTop: 8 }}>
                    <button type="button" className="btn" style={{ flex: 1, justifyContent: "center" }} onClick={() => setPreviewItem(it)}>Preview</button>
                    <button type="button" className="btn gh ib" title="Open in system player" onClick={() => api("/api/open", { file: it.file, mode: "file" })}><I n="external" s={14} /></button>
                    <button type="button" className="btn gh ib" title="Open containing folder" onClick={() => api("/api/open", { file: it.file, mode: "folder" })}><I n="folder" s={14} /></button>
                  </div>
                </div>
              ))}
            </div>
          </div>
        ))
      )}

      {previewItem && (
        <Modal title={previewItem.title} onClose={() => setPreviewItem(null)} foot={<button type="button" className="btn" onClick={() => setPreviewItem(null)}>Close</button>}>
          {previewItem.isAudio ? (
            <audio controls autoPlay style={{ width: "100%" }} src={`/api/media?file=${encodeURIComponent(previewItem.file)}`} />
          ) : (
            <video controls autoPlay style={{ width: "100%", maxHeight: 420, borderRadius: 8, background: "#000" }} src={`/api/media?file=${encodeURIComponent(previewItem.file)}`} />
          )}
          <div className="meta" style={{ marginTop: 10 }}>
            <span>{previewItem.format}</span>
            <span>{fmtSize(previewItem.size)}</span>
            <span style={{ wordBreak: "break-all", userSelect: "text" }}>{previewItem.file}</span>
          </div>
        </Modal>
      )}
    </div>
  );
}

export function HistoryView({ jobs, onVerify, onRetry, onOpen, onDetails, ask }) {
  const done = jobs.filter((j) => j.status === "done").sort((a, b) => (b.completedAt || b.createdAt) - (a.completedAt || a.createdAt));

  return (
    <div>
      <div style={{ display: "flex", gap: 8, marginBottom: 12 }}>
        <button type="button" className="btn" onClick={onVerify}><I n="check" s={14} /> Verify Files on Disk</button>
        {done.length > 0 && (
          <button
            type="button"
            className="btn dng"
            onClick={() => ask("Clear completed download history from the list? Files on disk will NOT be deleted.", () => api("/api/jobs/action", { action: "clear-done" }))}
          >
            Clear History
          </button>
        )}
      </div>
      {done.length === 0 ? (
        <Empty icon="history" title="No download history yet" text="Completed downloads are saved here and verified on disk across restarts." />
      ) : (
        <div className="list">
          {done.map((j) => (
            <div className="row" key={j.id}>
              <Thumb v={j} icon={j.vformat === "none" ? "music" : "film"} />
              <div style={{ minWidth: 0 }}>
                <div className="ti">
                  {j.title}
                  {j.fileMissing && <span className="tag warn-tag" style={{ marginLeft: 8 }}>File moved or deleted</span>}
                </div>
                <div className="meta">
                  <span>{describe(j)}</span>
                  {j.actual?.resolutionLabel && <span>Actual: {j.actual.resolutionLabel}</span>}
                  <span>{fmtSize(j.actual?.size || j.totalBytes || j.estimatedBytes)}</span>
                  <span>{fmtRelTime(j.completedAt || j.createdAt)}</span>
                </div>
              </div>
              <div className="acts">
                {j.fileMissing ? (
                  <button type="button" className="btn" onClick={() => onRetry(j)}><I n="retry" s={14} /> Restore</button>
                ) : (
                  <>
                    <button type="button" className="btn gh ib" title="Open file" onClick={() => onOpen(j, "file")}><I n="play" /></button>
                    <button type="button" className="btn gh ib" title="Open folder" onClick={() => onOpen(j, "folder")}><I n="folder" /></button>
                  </>
                )}
                <button type="button" className="btn gh ib" title="Details" onClick={() => onDetails(j)}><I n="info" /></button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function NotificationsView({ notifications, onRefresh }) {
  const [filter, setFilter] = useState("all");
  const list = notifications.filter((n) => filter === "all" || (filter === "unread" ? !n.read : n.type === filter));

  return (
    <div>
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginBottom: 12 }}>
        <div className="seg">
          {[["all", "All"], ["unread", "Unread"], ["done", "Completed"], ["error", "Errors"], ["schedule", "Scheduled"]].map(([k, l]) => (
            <button key={k} type="button" className={filter === k ? "on" : ""} onClick={() => setFilter(k)}>{l}</button>
          ))}
        </div>
        <div style={{ flex: 1 }} />
        <button type="button" className="btn" onClick={() => api("/api/notifications", { action: "mark-all-read" }).then(onRefresh)}>Mark All Read</button>
        <button type="button" className="btn dng" onClick={() => api("/api/notifications", { action: "clear" }).then(onRefresh)}>Clear All</button>
      </div>

      {list.length === 0 ? (
        <Empty icon="bell" title="No notifications" text="Download completions, errors, duplicates, and scheduled task events appear here." />
      ) : (
        <div className="list">
          {list.map((n) => (
            <div className={"row" + (n.read ? "" : " unread-row")} style={{ gridTemplateColumns: "auto 1fr auto" }} key={n.id}>
              <div className="av" style={{ background: n.type === "error" ? "var(--danger)" : n.type === "done" ? "var(--success)" : "var(--accent)", width: 34, height: 34 }}>
                <I n={n.type === "error" ? "alert" : n.type === "done" ? "check" : "bell"} s={15} />
              </div>
              <div style={{ minWidth: 0 }}>
                <div className="ti">{n.title}</div>
                <div className="meta">
                  <span>{n.message}</span>
                  <span>{fmtRelTime(n.timestamp)}</span>
                </div>
              </div>
              {!n.read && (
                <button type="button" className="btn gh" onClick={() => api("/api/notifications", { action: "mark-read", id: n.id }).then(onRefresh)}>
                  Mark read
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
