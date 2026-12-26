// Builds index.html: bundles JSX/JS modules and inlines React + CSS so Grabber needs NO internet and NO CDN.
import { build } from "esbuild";
import fs from "fs";

const result = await build({
  entryPoints: ["src/app.jsx"],
  bundle: true,
  write: false,
  format: "iife",
  loader: { ".jsx": "jsx", ".js": "js" },
  target: "es2020",
  minify: false,
  define: {
    __APP_ICON__: JSON.stringify("data:image/x-icon;base64," + fs.readFileSync("icon.ico").toString("base64")),
  },
});

const js = result.outputFiles[0].text;
const r = (p) => fs.readFileSync(p, "utf8").replace(/<\/script/gi, "<\\/script");
const css = fs.readFileSync("src/style.css", "utf8");

const html = `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Grabber</title>
<style>${css}</style>
</head>
<body>
<div id="root"></div>
<script>${r("node_modules/react/umd/react.production.min.js")}</script>
<script>${r("node_modules/react-dom/umd/react-dom.production.min.js")}</script>
<script>${js.replace(/<\/script/gi, "<\\/script")}</script>
</body>
</html>`;

fs.writeFileSync("index.html", html);
console.log("index.html", (html.length / 1024).toFixed(0) + " KB");
