#!/usr/bin/env bash
# Grabber v2.0 - macOS builder:  source  ->  Grabber.app  ->  Grabber-2.0-<arch>.dmg
# Run this ON A MAC from the unzipped folder:   bash Mac/build_mac.sh
set -euo pipefail

APP_NAME="Grabber"
VERSION="2.0"
BUNDLE_ID="com.grabber.downloader"

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SRC="$HERE/../windows"
WORK="$HERE/build_work"
OUT="$HERE/output"

if [[ "$(uname -m)" == "arm64" ]]; then ARCH="apple-silicon"; else ARCH="intel"; fi

say()  { printf "\n\033[1;36m==> %s\033[0m\n" "$*"; }
warn() { printf "\033[1;33m[warn]\033[0m %s\n" "$*"; }
die()  { printf "\033[1;31m[error]\033[0m %s\n" "$*"; exit 1; }

[[ "$(uname -s)" == "Darwin" ]] || die "This script must be run on a Mac."
[[ -f "$SRC/server.ts" ]] || die "Cannot find ../windows/server.ts. Keep the 'windows' and 'Mac' folders side by side."

# ---------------------------------------------------------------- tools
say "Checking tools (Node.js + Deno)"
if ! command -v node >/dev/null 2>&1 || ! command -v deno >/dev/null 2>&1; then
  command -v brew >/dev/null 2>&1 || die "Homebrew not found. Install it from https://brew.sh (or install Node.js and Deno manually), then run this again."
  command -v node >/dev/null 2>&1 || brew install node
  command -v deno >/dev/null 2>&1 || brew install deno
fi
echo "node $(node -v)"
deno --version | head -n 1 || true

# ---------------------------------------------------------------- clean copy of the source
say "Preparing a clean build folder"
rm -rf "$WORK"
mkdir -p "$WORK" "$OUT"
rsync -a \
  --exclude node_modules --exclude Output --exclude Grabber.exe --exclude WebView2Loader.dll \
  --exclude index.html --exclude build.bat --exclude installer.iss \
  "$SRC/" "$WORK/"

cd "$WORK"

# ---------------------------------------------------------------- frontend
say "Installing frontend dependencies"
npm install --no-audit --no-fund

say "Building frontend (index.html)"
npm run build
[[ -f index.html ]] || die "Frontend build did not produce index.html"

# ---------------------------------------------------------------- compile
say "Compiling the app with Deno (needs internet the first time)"
deno compile -A --include index.html --output "$WORK/$APP_NAME-bin" server.ts
[[ -f "$WORK/$APP_NAME-bin" ]] || die "deno compile failed"

# ---------------------------------------------------------------- .app bundle
say "Creating $APP_NAME.app"
APP="$OUT/$APP_NAME.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$WORK/$APP_NAME-bin" "$APP/Contents/MacOS/$APP_NAME"
chmod +x "$APP/Contents/MacOS/$APP_NAME"

make_icon() {
  sips -s format png "$SRC/icon.ico" --out "$WORK/icon_big.png" >/dev/null
  local ICONSET="$WORK/AppIcon.iconset"
  mkdir -p "$ICONSET"
  for s in 16 32 128 256 512; do
    sips -z "$s" "$s" "$WORK/icon_big.png" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
    sips -z "$((s * 2))" "$((s * 2))" "$WORK/icon_big.png" --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
  done
  iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
}
make_icon || warn "Could not build the app icon; the app will use the default icon."

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$APP_NAME</string>
  <key>CFBundleDisplayName</key><string>$APP_NAME</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>$APP_NAME</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

# Ad-hoc sign (free). Not the same as Apple notarization, but avoids "damaged app" errors on many Macs.
xattr -cr "$APP" || true
codesign --force --deep --sign - "$APP" || warn "Ad-hoc signing failed (app may still run)."

# ---------------------------------------------------------------- DMG
say "Creating the DMG"
STAGE="$WORK/dmg_stage"
rm -rf "$STAGE"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
DMG="$OUT/$APP_NAME-$VERSION-$ARCH.dmg"
rm -f "$DMG"
hdiutil create -volname "$APP_NAME" -srcfolder "$STAGE" -ov -format UDZO "$DMG"

say "DONE"
echo "App: $APP"
echo "DMG: $DMG"
open "$OUT"
