export const isMacOs =
  typeof navigator !== "undefined" &&
  /Mac|iPhone|iPad|iPod/i.test(navigator.userAgent || navigator.platform || "");

export const modKeyLabel = isMacOs ? "⌘" : "Ctrl";
