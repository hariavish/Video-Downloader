// Builds ../index.html: compiles JSX and inlines React + CSS so the app needs NO internet and NO CDN.
import { build } from "esbuild"; import fs from "fs";
const js = (await build({ entryPoints: ["src/app.jsx"], bundle: false, write: false, loader: { ".jsx": "jsx" }, target: "es2019" })).outputFiles[0].text;
const r = (p) => fs.readFileSync(p, "utf8").replace(/<\/script/gi, "<\\/script");
const html = `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Grabber</title>
<style>${fs.readFileSync("src/style.css", "utf8")}</style></head><body><div id="root"></div>
<script>${r("node_modules/react/umd/react.production.min.js")}</script>
<script>${r("node_modules/react-dom/umd/react-dom.production.min.js")}</script>
<script>${js.replace(/<\/script/gi, "<\\/script")}</script></body></html>`;
fs.writeFileSync("index.html", html); console.log("index.html", (html.length / 1024).toFixed(0) + " KB");
