import { Modal } from "./components.jsx";
import { I, Logo } from "./icons.jsx";
import { PRESETS } from "./themes.js";

const { useState } = React;

const STYLES = [
  ["compact", "Compact Manager (Recommended)", "Clean, fast 4K-Downloader-inspired workspace. Only essential controls on the home screen; advanced tools neatly organized."],
  ["premium", "Premium & Elegant", "Richer depth, smooth gradients, dashboard cards, and animated visual polish."],
  ["simple", "Simple & Clean", "Lightweight, distraction-free layout with minimal effects and crisp rows."],
];

export function OnboardingModal({ prefs, setPref, th, setTh, pick, saveDir, cfg, browse, onFinish }) {
  const [step, setStep] = useState(0);
  const stepsCount = 7;

  const finish = () => {
    setPref("onboarded", true);
    onFinish();
  };

  return (
    <Modal
      title={`Welcome to Grabber — Step ${step + 1} of ${stepsCount}`}
      onClose={finish}
      foot={
        <>
          <button type="button" className="btn gh" onClick={finish}>Skip Setup</button>
          <div style={{ flex: 1 }} />
          {step > 0 && (
            <button type="button" className="btn" onClick={() => setStep(step - 1)}>Back</button>
          )}
          {step < stepsCount - 1 ? (
            <button type="button" className="btn pri" onClick={() => setStep(step + 1)}>Continue</button>
          ) : (
            <button type="button" className="btn pri" onClick={finish}>Start Using Grabber</button>
          )}
        </>
      }
    >
      <div className="onb-dots">
        {Array.from({ length: stepsCount }, (_, i) => (
          <span key={i} className={i === step ? "on" : i < step ? "done" : ""} />
        ))}
      </div>

      {step === 0 && (
        <div className="empty" style={{ padding: "22px 12px" }}>
          <div style={{ width: 72, height: 72 }}><Logo /></div>
          <h3 style={{ fontSize: 20 }}>Welcome to Grabber 2.0</h3>
          <p>
            A fast, local desktop download manager powered by yt-dlp, FFmpeg, and FFprobe. Let's configure your layout, theme, and download folder in under a minute.
          </p>
        </div>
      )}

      {step === 1 && (
        <div>
          <h3 style={{ marginTop: 0 }}>Choose your Interface Style</h3>
          <p style={{ color: "var(--text-secondary)" }}>You can switch styles anytime in Settings → Appearance.</p>
          <div style={{ display: "grid", gap: 10 }}>
            {STYLES.map(([id, title, desc]) => {
              const on = (prefs.interfaceStyle || "compact") === id;
              return (
                <button
                  key={id}
                  type="button"
                  className={"onb-card" + (on ? " on" : "")}
                  onClick={() => setPref("interfaceStyle", id)}
                >
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <b>{title}</b>
                    {on && <I n="check" s={16} />}
                  </div>
                  <small style={{ color: "var(--text-secondary)" }}>{desc}</small>
                </button>
              );
            })}
          </div>
        </div>
      )}

      {step === 2 && (
        <div>
          <h3 style={{ marginTop: 0 }}>Choose Theme Mode & Accent</h3>
          <div className="fr">
            <span>Theme mode</span>
            <div className="seg">
              {[["light", "Light"], ["dark", "Dark"], ["system", "System"]].map(([m, l]) => (
                <button key={m} type="button" className={th.mode === m ? "on" : ""} onClick={() => setTh((x) => ({ ...x, mode: m }))}>{l}</button>
              ))}
            </div>
          </div>
          <div className="sec">Quick Theme Presets</div>
          <div style={{ display: "grid", gridTemplateColumns: "repeat(3, 1fr)", gap: 8 }}>
            {PRESETS.slice(0, 6).concat(PRESETS.slice(12, 15)).map((p) => (
              <button key={p.id} type="button" className="btn" style={{ justifyContent: "flex-start" }} onClick={() => pick(p)}>
                <span style={{ width: 12, height: 12, borderRadius: 4, background: p.c.ac, flex: "none" }} />
                <span style={{ overflow: "hidden", textOverflow: "ellipsis" }}>{p.n}</span>
              </button>
            ))}
          </div>
        </div>
      )}

      {step === 3 && (
        <div>
          <h3 style={{ marginTop: 0 }}>Select Download Destination</h3>
          <p style={{ color: "var(--text-secondary)" }}>Choose where Grabber saves your downloaded videos, playlists, and audio files.</p>
          <div className="path" style={{ height: 38, padding: "0 10px", border: "1px solid var(--border)", background: "var(--surface-2)" }}>
            <I n="folder" />
            <span><bdi>{saveDir || cfg.defaultDir}</bdi></span>
            <button type="button" className="btn pri" onClick={browse}>Browse…</button>
          </div>
        </div>
      )}

      {step === 4 && (
        <div>
          <h3 style={{ marginTop: 0 }}>Smart Paste Link & Drag-and-Drop</h3>
          <div style={{ display: "grid", gap: 10 }}>
            <div className="notice-box info-box">
              <b>One-Click Paste Link</b>
              <p style={{ margin: "4px 0 0" }}>Click <b>Paste Link</b> in the toolbar (or press <code>{cfg.os === "darwin" ? "⌘V" : "Ctrl+V"}</code>) to read your clipboard and immediately analyze supported video, playlist, channel, or Spotify URLs.</p>
            </div>
            <div className="notice-box info-box">
              <b>Drag-and-Drop Anywhere</b>
              <p style={{ margin: "4px 0 0" }}>Drag any link from your browser directly onto Grabber's window — Grabber intercepts it safely without opening an external browser player.</p>
            </div>
          </div>
        </div>
      )}

      {step === 5 && (
        <div>
          <h3 style={{ marginTop: 0 }}>Download Manager Features</h3>
          <ul style={{ margin: 0, paddingLeft: 18, display: "grid", gap: 8, color: "var(--text-secondary)" }}>
            <li><b style={{ color: "var(--text-primary)" }}>Queues & Priorities:</b> Group downloads into custom queues, reorder tasks, and set High / Normal / Low priority.</li>
            <li><b style={{ color: "var(--text-primary)" }}>Scheduler:</b> Schedule one-time or recurring downloads (kept safe across restarts while Grabber runs or stays in the tray).</li>
            <li><b style={{ color: "var(--text-primary)" }}>Verified 4K / 8K & Thumbnails:</b> Resolution-first format selection verified with FFprobe after completion.</li>
            <li><b style={{ color: "var(--text-primary)" }}>Media Library & Spotify DL:</b> Browse, preview, and organize downloaded media, or match Spotify metadata cleanly.</li>
          </ul>
        </div>
      )}

      {step === 6 && (
        <div className="empty" style={{ padding: "22px 12px" }}>
          <div className="eic" style={{ color: "var(--success)" }}><I n="check" s={30} /></div>
          <h3>You're all set!</h3>
          <p>
            Grabber is configured with the <b>{prefs.interfaceStyle || "compact"}</b> interface and ready to download. You can adjust any option in Settings anytime.
          </p>
        </div>
      )}
    </Modal>
  );
}
