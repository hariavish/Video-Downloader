export const hex2 = (h) => {
  h = String(h || "#000000").replace("#", "");
  if (h.length === 3) h = [...h].map((x) => x + x).join("");
  return [0, 2, 4].map((i) => parseInt(h.substr(i, 2), 16) || 0);
};

export const toHex = (r) => "#" + r.map((v) => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, "0")).join("");
export const mix = (a, b, t) => {
  const x = hex2(a);
  const y = hex2(b);
  return toHex(x.map((v, i) => v + (y[i] - v) * t));
};
export const lum = (h) => {
  const [r, g, b] = hex2(h);
  return (0.299 * r + 0.587 * g + 0.114 * b) / 255;
};
export const isHex = (v) => /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.test(String(v || ""));

const mk = (n, k, [bg, side, card, tx, tx2, bd, ac]) => {
  const d = k === "dark";
  return {
    id: n.toLowerCase().replace(/\W+/g, "-"),
    n,
    k,
    c: {
      bg,
      side,
      card,
      s2: mix(card, tx, 0.07),
      tx,
      tx2,
      bd,
      ac,
      ok: d ? "#3ecf8e" : "#15803d",
      wn: d ? "#f5b942" : "#b45309",
      er: d ? "#f87171" : "#c62828",
    },
  };
};

export const PRESETS = [
  mk("Midnight Black", "dark", ["#0b0c10", "#101218", "#161922", "#e8eaf0", "#8b90a0", "#252936", "#7c6cff"]),
  mk("Graphite", "dark", ["#1a1b1e", "#212226", "#2a2c31", "#e6e6e8", "#9a9ca3", "#383a40", "#5b9cf5"]),
  mk("Charcoal", "dark", ["#202124", "#28292d", "#303236", "#e8eaed", "#9aa0a6", "#3c4043", "#8ab4f8"]),
  mk("OLED Black", "dark", ["#000000", "#07070a", "#111114", "#f2f2f2", "#8a8a90", "#222226", "#3ddc97"]),
  mk("Deep Ocean", "dark", ["#07161f", "#0b1e2a", "#10293a", "#e0f0f7", "#7fa3b5", "#1b3a4d", "#25b4d8"]),
  mk("Navy Blue", "dark", ["#0a1230", "#0e183c", "#14214d", "#e4e9fb", "#8d98c4", "#22305f", "#4f7cff"]),
  mk("Emerald Night", "dark", ["#08140f", "#0c1c15", "#112a1f", "#e2f5ea", "#7fa896", "#1b3d2e", "#2fd18b"]),
  mk("Purple Galaxy", "dark", ["#130b24", "#1a1031", "#231644", "#ece6fb", "#a090c8", "#33235c", "#a366ff"]),
  mk("Crimson Night", "dark", ["#190a0d", "#220f13", "#2e151a", "#f7e6e8", "#b58b91", "#432229", "#e5484d"]),
  mk("Cyberpunk", "dark", ["#0d0221", "#150433", "#1d0a45", "#f0e9ff", "#a595d1", "#3b1a78", "#f038c8"]),
  mk("Neon Cyan", "dark", ["#05141a", "#081c24", "#0c2733", "#dff7fb", "#76aab5", "#12394a", "#19d3e6"]),
  mk("Forest Night", "dark", ["#0f1a12", "#142218", "#1b2d20", "#e6efe3", "#8fa690", "#274030", "#7cb669"]),
  mk("Pure White", "light", ["#f5f6f8", "#ffffff", "#ffffff", "#16181d", "#667085", "#e3e6ec", "#2563eb"]),
  mk("Soft Gray", "light", ["#eceef1", "#e3e6ea", "#f6f7f9", "#1d2025", "#6a7078", "#d3d7dd", "#5a67d8"]),
  mk("Arctic Blue", "light", ["#eaf3fb", "#dfecf8", "#f6fbff", "#0f2438", "#587288", "#c8dcec", "#0b84e0"]),
  mk("Lavender Mist", "light", ["#f1eefa", "#e8e3f6", "#faf8ff", "#241c3a", "#76698f", "#d8d0ee", "#7c5cdb"]),
  mk("Mint Fresh", "light", ["#ebf7f1", "#dff1e8", "#f7fcf9", "#12301f", "#5d8470", "#c7e3d3", "#12a36b"]),
  mk("Rose Quartz", "light", ["#fbeff2", "#f5e3e8", "#fffafb", "#3a1c26", "#8d6573", "#ebcfd7", "#d6457a"]),
  mk("Warm Sand", "light", ["#f6f0e4", "#eee5d3", "#fbf8f1", "#2e2618", "#80735a", "#e0d4b8", "#b8761f"]),
  mk("Peach Cream", "light", ["#fff1e8", "#fbe4d4", "#fffaf6", "#3a2216", "#8f6c58", "#f1d3bf", "#e8663d"]),
  mk("Aurora", "dark", ["#0a1624", "#0e1f33", "#142b44", "#e3f3ee", "#7fa8b4", "#1d4058", "#4ce0b3"]),
  mk("Sunset", "dark", ["#1c0f1a", "#26141f", "#331b27", "#fbe9e0", "#bf9a98", "#4a2631", "#ff7b54"]),
  mk("Nord", "dark", ["#2e3440", "#272c36", "#3b4252", "#eceff4", "#9aa5b8", "#4c566a", "#88c0d0"]),
  mk("Dracula", "dark", ["#282a36", "#21222c", "#343746", "#f8f8f2", "#9aa0c0", "#44475a", "#bd93f9"]),
];

export const PREMIUM_IDS = ["aurora", "sunset", "nord", "dracula", "cyberpunk", "purple-galaxy"];

export const COLOR_FIELDS = [
  ["ac", "Accent color"],
  ["bg", "Background color"],
  ["side", "Sidebar background"],
  ["card", "Surface color"],
  ["s2", "Secondary surface"],
  ["tx", "Text color"],
  ["tx2", "Secondary text color"],
  ["bd", "Border color"],
  ["ok", "Success"],
  ["wn", "Warning"],
  ["er", "Error"],
];

export const DEFAULT_EFFECTS = {
  rounded: true,
  shadows: true,
  gradients: true,
  glass: true,
  hover: true,
  progressAnim: true,
  sidebarAnim: true,
  buttonAnim: true,
  toastAnim: true,
  modalAnim: true,
};

export const DEFAULT_ACCESSIBILITY = {
  reduceMotion: false,
  disableTransparency: false,
  respectOsMotion: true,
  lightweightMode: false,
};

export const DEFAULT_THEME_STATE = {
  mode: "system",
  darkId: "midnight-black",
  lightId: "pure-white",
  density: "comfortable",
  animationLevel: "balanced",
  effects: { ...DEFAULT_EFFECTS },
  accessibility: { ...DEFAULT_ACCESSIBILITY },
  custom: [],
  profiles: [],
};

export function applyColors(c) {
  const dark = lum(c.bg) < 0.5;
  const r = document.documentElement.style;
  const s = (k, v) => r.setProperty(k, v);
  s("--app-bg", c.bg);
  s("--sidebar-bg", c.side);
  s("--surface", c.card);
  s("--surface-2", c.s2 || mix(c.card, c.tx, 0.07));
  s("--surface-hover", mix(c.card, c.tx, 0.09));
  s("--surface-active", mix(c.card, c.ac, 0.18));
  s("--text-primary", c.tx);
  s("--text-secondary", c.tx2);
  s("--border", c.bd);
  s("--accent", c.ac);
  s("--accent-2", mix(c.ac, dark ? "#38bdf8" : "#6366f1", 0.38));
  s("--accent-hover", mix(c.ac, dark ? "#ffffff" : "#000000", 0.14));
  s("--on-accent", lum(c.ac) > 0.6 ? "#10131a" : "#ffffff");
  s("--success", c.ok || (dark ? "#3ecf8e" : "#15803d"));
  s("--warning", c.wn || (dark ? "#f5b942" : "#b45309"));
  s("--danger", c.er || (dark ? "#f87171" : "#c62828"));
  r.colorScheme = dark ? "dark" : "light";
}

export function applyVisualSettings(th, interfaceStyle, osReducedMotion) {
  const ds = document.body.dataset;
  ds.style = interfaceStyle || "compact";
  ds.density = th.density || "comfortable";

  const acc = { ...DEFAULT_ACCESSIBILITY, ...(th.accessibility || {}) };
  const fx = { ...DEFAULT_EFFECTS, ...(th.effects || {}) };
  const motionBlocked = acc.reduceMotion || acc.lightweightMode || (acc.respectOsMotion && osReducedMotion);

  ds.anim = motionBlocked ? "off" : th.animationLevel || "balanced";
  ds.corners = fx.rounded ? "rounded" : "square";
  ds.shadows = fx.shadows && !acc.lightweightMode ? "on" : "off";
  ds.gradients = fx.gradients && !acc.lightweightMode ? "on" : "off";
  ds.glass = fx.glass && !acc.disableTransparency && !acc.lightweightMode ? "on" : "off";
  ds.hoverFx = fx.hover && !motionBlocked ? "on" : "off";
  ds.progressFx = fx.progressAnim && !motionBlocked ? "on" : "off";
  ds.sidebarFx = fx.sidebarAnim && !motionBlocked ? "on" : "off";
  ds.buttonFx = fx.buttonAnim && !motionBlocked ? "on" : "off";
  ds.toastFx = fx.toastAnim && !motionBlocked ? "on" : "off";
  ds.modalFx = fx.modalAnim && !motionBlocked ? "on" : "off";
  ds.lightweight = acc.lightweightMode ? "on" : "off";
}
