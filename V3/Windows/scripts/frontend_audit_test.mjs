import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { build as esbuild } from "esbuild";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";

const rootDir = path.resolve(import.meta.dirname, "..");

async function loadTsModule(relPath, outName) {
  const absIn = path.join(rootDir, relPath);
  const tmpOutDir = path.join(rootDir, "node_modules", ".tmp-frontend-tests");
  fs.mkdirSync(tmpOutDir, { recursive: true });
  const absOut = path.join(tmpOutDir, `${outName}.mjs`);
  await esbuild({
    entryPoints: [absIn],
    outfile: absOut,
    bundle: true,
    platform: "node",
    format: "esm",
    jsx: "automatic",
    loader: { ".png": "dataurl" },
    external: ["react", "react-dom", "lucide-react", "@tauri-apps/*"],
  });
  return import(`${pathToFileURL(absOut).href}?t=${Date.now()}`);
}

test("format utilities handle every audio/video format and label accurately", async () => {
  const fmt = await loadTsModule("src/utils/format.ts", "format");

  assert.equal(fmt.friendlyQualityLabel("best", "video", "mp4"), "Video · Best");
  assert.equal(fmt.friendlyQualityLabel("2160p", "video", "mkv"), "Video · 2160p");
  assert.equal(fmt.friendlyQualityLabel("best", "audio", "mp3"), "Audio only · MP3");
  assert.equal(fmt.friendlyQualityLabel("best", "audio", "m4a"), "Audio only · M4A");
  assert.equal(fmt.friendlyQualityLabel("best", "audio", "opus"), "Audio only · OPUS");
  assert.equal(fmt.friendlyQualityLabel("best", "audio", "flac"), "Audio only · FLAC");
  assert.equal(fmt.friendlyQualityLabel("best", "audio", "wav"), "Audio only · WAV");

  assert.equal(fmt.formatBytes(null), "Size unknown");
  assert.equal(fmt.formatBytes(0), "0 B");
  assert.equal(fmt.formatBytes(1024 * 1024 * 5), "5.0 MB");

  assert.equal(fmt.formatDuration(65), "1:05");
  assert.equal(fmt.formatDuration(3665), "1:01:05");
  assert.equal(fmt.simpleStateLabel("processing"), "Preparing file");
  assert.equal(fmt.simpleStateLabel("failed"), "Something went wrong");

  assert.deepEqual(
    fmt.parseInputUrls(" https://a.test/1 \n\n https://b.test/2 "),
    ["https://a.test/1", "https://b.test/2"],
  );
  assert.equal(fmt.folderBaseName("C:\\Users\\Alice\\Videos\\Grabber\\"), "Grabber");
});

test("all Tauri IPC commands in src/api/commands.ts are registered in Rust lib.rs and implemented in commands/mod.rs", () => {
  const tsCommands = fs.readFileSync(path.join(rootDir, "src/api/commands.ts"), "utf8");
  const rustLib = fs.readFileSync(path.join(rootDir, "src-tauri/src/lib.rs"), "utf8");
  const rustCmds = fs.readFileSync(path.join(rootDir, "src-tauri/src/commands/mod.rs"), "utf8");

  const invoked = Array.from(tsCommands.matchAll(/invoke<[^>]+>\(\s*"([a-z0-9_]+)"/g)).map(
    (m) => m[1],
  );
  assert.ok(invoked.length >= 40, `Expected >=40 IPC invocations, found ${invoked.length}`);

  const handlerBlockMatch = rustLib.match(/generate_handler!\[([\s\S]*?)\]/);
  assert.ok(handlerBlockMatch, "Could not locate tauri::generate_handler![] in lib.rs");
  const handlerNames = new Set(
    handlerBlockMatch[1]
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean),
  );

  for (const cmd of invoked) {
    assert.ok(
      handlerNames.has(cmd),
      `Frontend invokes '${cmd}', which is missing from generate_handler![] in lib.rs`,
    );
    const fnRegex = new RegExp(`pub\\s+async\\s+fn\\s+${cmd}\\b`);
    assert.ok(
      fnRegex.test(rustCmds),
      `IPC command '${cmd}' missing from src-tauri/src/commands/mod.rs`,
    );
  }
});

test("key React components render accessible markup across Simple and Advanced modes", async () => {
  const [{ NavRail }, { Banner }, { ProgressBar }, { UndoBar }] = await Promise.all([
    loadTsModule("src/components/NavRail.tsx", "NavRail"),
    loadTsModule("src/components/Banner.tsx", "Banner"),
    loadTsModule("src/components/ProgressBar.tsx", "ProgressBar"),
    loadTsModule("src/components/UndoBar.tsx", "UndoBar"),
  ]);

  const navSimple = renderToStaticMarkup(
    React.createElement(NavRail, {
      activeTab: "downloads",
      onSelect: () => {},
      activeDownloadsCount: 3,
      uiMode: "simple",
    }),
  );
  assert.match(navSimple, /Grabber/);
  assert.match(navSimple, /Downloads/);
  assert.match(navSimple, />3</);
  assert.doesNotMatch(navSimple, /Advanced mode/i);

  const navAdv = renderToStaticMarkup(
    React.createElement(NavRail, {
      activeTab: "settings",
      onSelect: () => {},
      activeDownloadsCount: 0,
      uiMode: "advanced",
    }),
  );
  assert.match(navAdv, /Advanced mode/);

  const bannerHtml = renderToStaticMarkup(
    React.createElement(Banner, {
      tone: "warning",
      title: "Heads up",
      description: "FFprobe missing",
    }),
  );
  assert.match(bannerHtml, /Heads up/);
  assert.match(bannerHtml, /FFprobe missing/);

  const progHtml = renderToStaticMarkup(
    React.createElement(ProgressBar, {
      value: 42,
      label: "Video download",
    }),
  );
  assert.match(progHtml, /aria-label="Video download"/);

  const undoHtml = renderToStaticMarkup(
    React.createElement(UndoBar, {
      batch: {
        id: "b1",
        kind: "keep_first_only",
        description: "Keep First Video Only (20 removed)",
        created_at: Date.now(),
        expires_at: Date.now() + 86400000,
        item_count: 20,
      },
      busy: false,
      onUndo: async () => {},
      onDismiss: () => {},
    }),
  );
  assert.match(undoHtml, /Keep First Video Only \(20 removed\)/);
  assert.match(undoHtml, /Undo/);
});

test("Rust CoreEvent and custom app events stay aligned with TypeScript contracts", () => {
  const rustTm = fs.readFileSync(
    path.join(rootDir, "src-tauri/src/core/task_manager.rs"),
    "utf8",
  );
  const rustLib = fs.readFileSync(path.join(rootDir, "src-tauri/src/lib.rs"), "utf8");
  const tsEvents = fs.readFileSync(path.join(rootDir, "src/api/events.ts"), "utf8");
  const tsApp = fs.readFileSync(path.join(rootDir, "src/App.tsx"), "utf8");

  const coreEnumMatch = rustTm.match(/pub\s+enum\s+CoreEvent\s*\{([\s\S]*?)\n\}/);
  assert.ok(coreEnumMatch, "Could not locate pub enum CoreEvent in task_manager.rs");
  const rustVariants = Array.from(
    coreEnumMatch[1].matchAll(/^\s*([A-Z][A-Za-z0-9]+)\s*\{/gm),
  ).map((m) =>
    m[1]
      .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
      .toLowerCase(),
  );
  assert.ok(
    rustVariants.length >= 7,
    `Expected >=7 CoreEvent variants, found ${rustVariants.length}`,
  );
  for (const evName of rustVariants) {
    assert.ok(
      tsEvents.includes(`event: "${evName}"`),
      `Rust CoreEvent '${evName}' missing in src/api/events.ts`,
    );
  }

  for (const customEvent of [
    "grabber://confirm-exit",
    "grabber://auto-exit-countdown",
    "grabber://auto-exit-cancelled",
    "grabber://tools-event",
  ]) {
    assert.ok(
      rustLib.includes(`"${customEvent}"`) ||
        fs
          .readFileSync(path.join(rootDir, "src-tauri/src/commands/mod.rs"), "utf8")
          .includes(`"${customEvent}"`),
      `Expected custom event '${customEvent}' in Rust backend`,
    );
    assert.ok(
      tsEvents.includes(`"${customEvent}"`),
      `Custom event '${customEvent}' missing from src/api/events.ts`,
    );
  }
  assert.match(tsApp, /subscribeCoreEvents/);
  assert.match(tsApp, /subscribeConfirmExit/);
  assert.match(tsApp, /subscribeAutoExitCountdown/);
  assert.match(tsApp, /subscribeAutoExitCancelled/);
  assert.match(tsApp, /case\s+"queue_finished":/);
});

test("stable version 3.0.0 is aligned across manifests, installer, and About UI", () => {
  const pkg = JSON.parse(fs.readFileSync(path.join(rootDir, "package.json"), "utf8"));
  const lock = JSON.parse(fs.readFileSync(path.join(rootDir, "package-lock.json"), "utf8"));
  const cargoToml = fs.readFileSync(path.join(rootDir, "src-tauri/Cargo.toml"), "utf8");
  const tauriConf = JSON.parse(
    fs.readFileSync(path.join(rootDir, "src-tauri/tauri.conf.json"), "utf8"),
  );
  const iss = fs.readFileSync(path.join(rootDir, "installer/GrabberV3.iss"), "utf8");
  const aboutTsx = fs.readFileSync(
    path.join(rootDir, "src/components/AdvancedSettingsPanel.tsx"),
    "utf8",
  );

  assert.equal(pkg.version, "3.0.0");
  assert.equal(lock.version, "3.0.0");
  assert.equal(lock.packages[""].version, "3.0.0");
  assert.equal(tauriConf.version, "3.0.0");
  assert.match(cargoToml, /^version\s*=\s*"3\.0\.0"/m);
  assert.match(iss, /#define\s+AppVer\s+"3\.0\.0"/);
  assert.match(aboutTsx, /3\.0\.0/);

  for (const [label, content] of [
    ["package.json", JSON.stringify(pkg)],
    ["package-lock.json", lock.version],
    ["Cargo.toml", cargoToml],
    ["tauri.conf.json", JSON.stringify(tauriConf)],
    ["GrabberV3.iss", iss],
    ["AdvancedSettingsPanel.tsx", aboutTsx],
  ]) {
    assert.doesNotMatch(content, /alpha|beta/i, `${label} still mentions alpha/beta`);
  }
});
