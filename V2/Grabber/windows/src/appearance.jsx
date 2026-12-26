import { Toggle } from "./components.jsx";
import { I } from "./icons.jsx";
import {
  COLOR_FIELDS,
  DEFAULT_ACCESSIBILITY,
  DEFAULT_EFFECTS,
  DEFAULT_THEME_STATE,
  PREMIUM_IDS,
  PRESETS,
  isHex,
  lum,
} from "./themes.js";

const { useState, useEffect, useRef } = React;

const Mini = ({ c }) => (
  <div className="mini" style={{ background: c.bg, outline: `1px solid ${c.bd}` }}>
    <div className="a" style={{ background: c.side }}>
      <i style={{ background: c.ac }} />
      <i style={{ background: c.tx2, opacity: 0.5 }} />
      <i style={{ background: c.tx2, opacity: 0.5 }} />
    </div>
    <div className="b">
      <i style={{ background: c.tx, width: "55%" }} />
      <i style={{ background: c.card, height: 14, outline: `1px solid ${c.bd}` }} />
      <i style={{ background: c.card, height: 14, outline: `1px solid ${c.bd}` }} />
      <i style={{ background: c.ac, width: "35%", height: 7 }} />
    </div>
  </div>
);

const EFFECT_LIST = [
  ["rounded", "Rounded corners", "Switch between rounded surfaces and crisp square corners."],
  ["shadows", "Shadows & elevation", "Depth shadows on cards, toolbars, and modals."],
  ["gradients", "Gradient accents", "Subtle accent gradients on primary actions and headers."],
  ["glass", "Glass effects", "Translucent blur on overlays, toolbars, and sticky bars."],
  ["hover", "Hover animations", "Interactive hover elevation and highlight transitions."],
  ["progressAnim", "Animated progress bars", "Shimmer motion on active download progress bars."],
  ["sidebarAnim", "Sidebar transitions", "Smooth width and indicator transitions on sidebar."],
  ["buttonAnim", "Button animations", "Tactile press and hover response on buttons."],
  ["toastAnim", "Toast animations", "Slide-in motion for in-app notifications."],
  ["modalAnim", "Modal transitions", "Scale and fade transitions when opening dialogs."],
];

export function Appearance({ th, setTh, all, cur, pick, prev, setPrev, toast, osDark, prefs, setPref }) {
  const [q, setQ] = useState("");
  const [kind, setKind] = useState("all");
  const [draft, setDraft] = useState(cur.c);
  const [name, setName] = useState("My Custom Theme");
  const [profileName, setProfileName] = useState("");
  const importRef = useRef();

  useEffect(() => setDraft(cur.c), [cur.id]);

  const list = all.filter(
    (t) =>
      (kind === "all" || (kind === "premium" ? PREMIUM_IDS.includes(t.id) : t.k === kind)) &&
      t.n.toLowerCase().includes(q.toLowerCase()),
  );

  const edit = (k, v) => {
    const next = { ...draft, [k]: v };
    setDraft(next);
    if (COLOR_FIELDS.every(([fk]) => isHex(next[fk]))) setPrev(next);
  };

  const setEffect = (k, v) =>
    setTh((x) => ({ ...x, effects: { ...DEFAULT_EFFECTS, ...(x.effects || {}), [k]: v } }));

  const setAcc = (k, v) =>
    setTh((x) => ({ ...x, accessibility: { ...DEFAULT_ACCESSIBILITY, ...(x.accessibility || {}), [k]: v } }));

  const restore = () => {
    setPrev(null);
    setTh(DEFAULT_THEME_STATE);
    setPref("interfaceStyle", "compact");
    setPref("showMenuBar", false);
    toast("Appearance reset to defaults");
  };

  const exportTheme = () => {
    const payload = JSON.stringify(
      {
        name: cur.n,
        kind: lum(draft.bg) < 0.5 ? "dark" : "light",
        colors: draft,
        animationLevel: th.animationLevel,
        effects: th.effects,
        density: th.density,
      },
      null,
      2,
    );
    const blob = new Blob([payload], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${(cur.n || "grabber-theme").toLowerCase().replace(/\W+/g, "-")}.json`;
    a.click();
    URL.revokeObjectURL(url);
    toast("Theme exported as JSON");
  };

  const importTheme = async (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const parsed = JSON.parse(await file.text());
      const c = parsed.colors || parsed.c;
      if (!c || !COLOR_FIELDS.every(([fk]) => isHex(c[fk]))) {
        throw new Error("Theme JSON is missing valid hex color fields.");
      }
      const themeObj = {
        id: "c" + Date.now(),
        n: String(parsed.name || file.name.replace(/\.json$/i, "")).slice(0, 40),
        k: lum(c.bg) < 0.5 ? "dark" : "light",
        c,
      };
      setTh((x) => ({
        ...x,
        custom: [...(x.custom || []), themeObj],
        ...(parsed.animationLevel ? { animationLevel: parsed.animationLevel } : {}),
        ...(parsed.density ? { density: parsed.density } : {}),
        ...(parsed.effects ? { effects: { ...DEFAULT_EFFECTS, ...parsed.effects } } : {}),
      }));
      pick(themeObj);
      toast(`Imported theme "${themeObj.n}"`, "var(--success)");
    } catch (err) {
      toast(err.message || "Could not import theme", "var(--danger)");
    } finally {
      e.target.value = "";
    }
  };

  const saveProfile = () => {
    const pName = profileName.trim() || `${cur.n} (${prefs.interfaceStyle || "compact"})`;
    const prof = {
      id: "prof_" + Date.now(),
      name: pName,
      interfaceStyle: prefs.interfaceStyle || "compact",
      mode: th.mode,
      darkId: th.darkId,
      lightId: th.lightId,
      density: th.density,
      animationLevel: th.animationLevel,
      effects: { ...DEFAULT_EFFECTS, ...(th.effects || {}) },
      accessibility: { ...DEFAULT_ACCESSIBILITY, ...(th.accessibility || {}) },
      customColors: prev || null,
    };
    setTh((x) => ({ ...x, profiles: [...(x.profiles || []), prof] }));
    setProfileName("");
    toast(`Saved appearance profile "${pName}"`, "var(--success)");
  };

  const applyProfile = (p) => {
    setPrev(p.customColors || null);
    setTh((x) => ({
      ...x,
      mode: p.mode || x.mode,
      darkId: p.darkId || x.darkId,
      lightId: p.lightId || x.lightId,
      density: p.density || x.density,
      animationLevel: p.animationLevel || x.animationLevel,
      effects: { ...DEFAULT_EFFECTS, ...(p.effects || {}) },
      accessibility: { ...DEFAULT_ACCESSIBILITY, ...(p.accessibility || {}) },
    }));
    if (p.interfaceStyle) setPref("interfaceStyle", p.interfaceStyle);
    toast(`Applied profile "${p.name}"`);
  };

  const fx = { ...DEFAULT_EFFECTS, ...(th.effects || {}) };
  const acc = { ...DEFAULT_ACCESSIBILITY, ...(th.accessibility || {}) };

  return (
    <>
      <h2>Appearance & Personalization</h2>

      <div className="sec">Interface</div>
      <div className="fr">
        <span>
          Interface style
          <small>Switch layouts anytime without losing downloads or settings.</small>
        </span>
        <div className="seg">
          {[
            ["simple", "Simple & Clean"],
            ["premium", "Premium & Elegant"],
            ["compact", "Compact Manager"],
          ].map(([m, l]) => (
            <button
              key={m}
              type="button"
              className={(prefs.interfaceStyle || "compact") === m ? "on" : ""}
              onClick={() => setPref("interfaceStyle", m)}
            >
              {l}
            </button>
          ))}
        </div>
      </div>

      <div className="fr">
        <span>
          Show traditional menu bar
          <small>Display File / Edit / View / Tools / Help menu bar at the top (Disabled by default).</small>
        </span>
        <Toggle on={!!prefs.showMenuBar} set={(v) => setPref("showMenuBar", v)} label={prefs.showMenuBar ? "Enabled" : "Disabled"} />
      </div>

      <div className="fr">
        <span>
          Theme mode
          <small>System follows your OS ({osDark ? "Dark" : "Light"} right now)</small>
        </span>
        <div className="seg">
          {[
            ["light", "Light", "sun"],
            ["dark", "Dark", "moon"],
            ["system", "System", "monitor"],
          ].map(([m, l, ic]) => (
            <button
              key={m}
              type="button"
              className={th.mode === m ? "on" : ""}
              onClick={() => {
                setPrev(null);
                setTh((x) => ({ ...x, mode: m }));
              }}
            >
              <I n={ic} s={14} />
              {l}
            </button>
          ))}
        </div>
      </div>

      <div className="fr">
        <span>Interface density</span>
        <div className="seg">
          {[
            ["compact", "Compact"],
            ["comfortable", "Comfortable"],
            ["spacious", "Spacious"],
          ].map(([m, l]) => (
            <button
              key={m}
              type="button"
              className={th.density === m ? "on" : ""}
              onClick={() => setTh((x) => ({ ...x, density: m }))}
            >
              {l}
            </button>
          ))}
        </div>
      </div>

      <div className="sec">Theme Presets ({list.length})</div>
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
        <label className="search" style={{ background: "var(--surface-2)" }}>
          <I n="search" s={14} />
          <input placeholder="Search 24+ themes" value={q} onChange={(e) => setQ(e.target.value)} />
        </label>
        <div className="seg">
          {[
            ["all", "All"],
            ["dark", "Dark"],
            ["light", "Light"],
            ["premium", "Featured"],
          ].map(([m, l]) => (
            <button key={m} type="button" className={kind === m ? "on" : ""} onClick={() => setKind(m)}>
              {l}
            </button>
          ))}
        </div>
      </div>
      <div className="gal">
        {list.map((t) => {
          const on = cur.id === t.id && !prev;
          return (
            <button key={t.id} type="button" className={"tc" + (on ? " on" : "")} onClick={() => pick(t)}>
              <Mini c={t.c} />
              {on && (
                <span className="ck">
                  <I n="check" s={11} />
                </span>
              )}
              <div className="nm">{t.n}</div>
              <div className="sub">
                <span style={{ width: 9, height: 9, borderRadius: 3, background: t.c.ac }} />
                <span style={{ width: 9, height: 9, borderRadius: 3, background: t.c.bg, outline: "1px solid var(--border)" }} />
                <span style={{ width: 9, height: 9, borderRadius: 3, background: t.c.card, outline: "1px solid var(--border)" }} />
                {t.k === "dark" ? "Dark" : "Light"}
                {t.id.startsWith("c") && /\d/.test(t.id) ? " · Custom" : ""}
              </div>
            </button>
          );
        })}
        {!list.length && <p style={{ color: "var(--text-secondary)" }}>No themes match your filter.</p>}
      </div>

      <div className="sec">Custom Theme Editor (Live Preview)</div>
      <div style={{ display: "grid", gridTemplateColumns: "1fr 220px", gap: 16, alignItems: "start" }}>
        <div className="cg">
          {COLOR_FIELDS.map(([k, l]) => (
            <label key={k}>
              {l}
              <span style={{ display: "flex", gap: 5 }}>
                <input
                  type="color"
                  value={isHex(draft[k]) && draft[k].length === 7 ? draft[k] : "#000000"}
                  onChange={(e) => edit(k, e.target.value)}
                />
                <input
                  className="inp"
                  value={draft[k] || ""}
                  onChange={(e) => edit(k, e.target.value)}
                  style={{ borderColor: isHex(draft[k]) ? "" : "var(--danger)" }}
                />
              </span>
            </label>
          ))}
        </div>
        <div>
          <Mini c={isHex(draft.bg) ? draft : cur.c} />
          <input
            className="inp"
            style={{ width: "100%", marginTop: 8 }}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Custom theme name"
          />
        </div>
      </div>
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginTop: 12 }}>
        <button
          type="button"
          className="btn pri"
          onClick={() => {
            if (!COLOR_FIELDS.every(([k]) => isHex(draft[k]))) {
              return toast("Fix invalid hex color values first", "var(--danger)");
            }
            const t = { id: "c" + Date.now(), n: name.trim() || "My Theme", k: lum(draft.bg) < 0.5 ? "dark" : "light", c: draft };
            setTh((x) => ({ ...x, custom: [...(x.custom || []), t] }));
            pick(t);
            toast(`Saved theme "${t.n}"`, "var(--success)");
          }}
        >
          Save Custom Theme
        </button>
        <button
          type="button"
          className="btn"
          onClick={() => {
            setDraft(cur.c);
            setPrev(null);
          }}
        >
          Revert Preview
        </button>
        <button type="button" className="btn" onClick={exportTheme}>Export Theme JSON</button>
        <button type="button" className="btn" onClick={() => importRef.current?.click()}>Import Theme JSON</button>
        <input ref={importRef} type="file" accept=".json,application/json" style={{ display: "none" }} onChange={importTheme} />
      </div>

      <div className="sec">Animations & Visual Effects</div>
      <div className="fr">
        <span>Animation intensity</span>
        <div className="seg">
          {[
            ["off", "Off"],
            ["minimal", "Minimal"],
            ["balanced", "Balanced"],
            ["enhanced", "Enhanced"],
          ].map(([k, l]) => (
            <button
              key={k}
              type="button"
              className={(th.animationLevel || "balanced") === k ? "on" : ""}
              onClick={() => setTh((x) => ({ ...x, animationLevel: k }))}
            >
              {l}
            </button>
          ))}
        </div>
      </div>
      {EFFECT_LIST.map(([k, lbl, note]) => (
        <div className="fr" key={k}>
          <span>
            {lbl}
            <small>{note}</small>
          </span>
          <Toggle on={!!fx[k]} set={(v) => setEffect(k, v)} />
        </div>
      ))}

      <div className="sec">Accessibility & Performance</div>
      {[
        ["reduceMotion", "Reduce motion", "Disables all non-essential UI animations."],
        ["disableTransparency", "Disable transparency", "Uses solid backgrounds instead of translucent blur."],
        ["respectOsMotion", "Respect OS motion preferences", "Automatically disables animations when OS prefers reduced motion."],
        ["lightweightMode", "Lightweight mode", "Disables shadows, glass, gradients, and animations for maximum speed."],
      ].map(([k, lbl, note]) => (
        <div className="fr" key={k}>
          <span>
            {lbl}
            <small>{note}</small>
          </span>
          <Toggle on={!!acc[k]} set={(v) => setAcc(k, v)} />
        </div>
      ))}

      <div className="sec">Saved Appearance Profiles</div>
      <div style={{ display: "flex", gap: 8, marginBottom: 10 }}>
        <input
          className="inp"
          style={{ flex: 1 }}
          placeholder="Profile name (e.g. Night Compact, Studio OLED)"
          value={profileName}
          onChange={(e) => setProfileName(e.target.value)}
        />
        <button type="button" className="btn pri" onClick={saveProfile}>
          Save Current Profile
        </button>
      </div>
      {(th.profiles || []).length > 0 && (
        <div style={{ display: "grid", gap: 6, marginBottom: 14 }}>
          {(th.profiles || []).map((p) => (
            <div className="ch" key={p.id}>
              <div style={{ flex: 1 }}>
                <div className="ti">{p.name}</div>
                <div className="meta">
                  <span>Style: {p.interfaceStyle}</span>
                  <span>Density: {p.density}</span>
                  <span>Motion: {p.animationLevel}</span>
                </div>
              </div>
              <button type="button" className="btn" onClick={() => applyProfile(p)}>Apply</button>
              <button
                type="button"
                className="btn gh ib"
                title="Delete profile"
                onClick={() => setTh((x) => ({ ...x, profiles: (x.profiles || []).filter((y) => y.id !== p.id) }))}
              >
                <I n="trash" />
              </button>
            </div>
          ))}
        </div>
      )}

      <div style={{ display: "flex", justifyContent: "flex-end", marginTop: 12 }}>
        <button type="button" className="btn dng" onClick={restore}>
          Reset All Appearance Settings
        </button>
      </div>
    </>
  );
}
