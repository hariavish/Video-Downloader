#!/bin/bash
# Builds "Video Downloader.app" and "VideoDownloader-1.0-mac.dmg".
# Run this ON YOUR MAC, inside the project folder:   bash make-mac-app.sh
# Needs Deno 2.1 or newer:  brew install deno   (or: curl -fsSL https://deno.land/install.sh | sh)
#
# Test hooks (optional, only for checking the build arguments without building):
#   DRY_RUN=1 bash make-mac-app.sh                      print the exact `deno compile` command and stop
#   VD_TARGET=x86_64-apple-darwin DRY_RUN=1 bash ...    pretend to build for another target
set -euo pipefail
cd "$(dirname "$0")"

VERSION="1.0"
APP="Video Downloader.app"
DMG="VideoDownloader-${VERSION}-mac.dmg"
BUNDLE_ID="com.hari.videodownloader"
EXE_NAME="VideoDownloader"
DRY_RUN="${DRY_RUN:-0}"

die() { echo "ERROR: $*" >&2; exit 1; }

# ---------------------------------------------------------------------------
# 1. Pick the compile target
# ---------------------------------------------------------------------------
HOST_OS="$(uname -s)"
if [ -n "${VD_TARGET:-}" ]; then
  TARGET="$VD_TARGET"
else
  [ "$HOST_OS" = "Darwin" ] || die "This script builds the macOS app and must be run on a Mac (this machine is: $HOST_OS). For Windows build the .exe with:  deno compile -A --no-terminal --target x86_64-pc-windows-msvc --include index.html --output dist/VideoDownloader.exe server.ts"
  # `uname -m` lies (says x86_64) when Terminal runs under Rosetta, so ask the CPU itself.
  if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = "1" ]; then
    TARGET="aarch64-apple-darwin"      # Apple Silicon
  else
    TARGET="x86_64-apple-darwin"       # Intel Mac
  fi
fi

# ---------------------------------------------------------------------------
# 2. Build the argument list. Windows-only flags must never reach a macOS build.
# ---------------------------------------------------------------------------
COMPILE_FLAGS=(-A)
case "$TARGET" in
  *-apple-darwin)
    :                                   # macOS: nothing extra. (--no-terminal is Windows-only; a .app bundle has no console anyway.)
    ;;
  *-pc-windows-msvc)
    COMPILE_FLAGS+=(--no-terminal)      # Windows only: GUI subsystem, no console window
    ;;
  *)
    die "Unsupported target: $TARGET"
    ;;
esac
COMPILE_FLAGS+=(--target "$TARGET" --include index.html --output "dist/$EXE_NAME" server.ts)

if [ "$DRY_RUN" = "1" ]; then
  printf 'deno compile'; printf ' %q' "${COMPILE_FLAGS[@]}"; printf '\n'
  exit 0
fi

# ---------------------------------------------------------------------------
# 3. Preflight checks
# ---------------------------------------------------------------------------
command -v deno >/dev/null 2>&1 || die "Deno is not installed. Run:  brew install deno"
for f in server.ts index.html icon.icns; do [ -f "$f" ] || die "Missing required file: $f (run this script from the project folder)"; done
DENO_VER="$(deno --version | head -n1 | awk '{print $2}')"
DENO_MAJOR="${DENO_VER%%.*}"; DENO_REST="${DENO_VER#*.}"; DENO_MINOR="${DENO_REST%%.*}"
if [ "$DENO_MAJOR" -lt 2 ] || { [ "$DENO_MAJOR" -eq 2 ] && [ "$DENO_MINOR" -lt 1 ]; }; then
  die "Deno $DENO_VER is too old ('deno compile --include' needs 2.1+). Run:  brew upgrade deno"
fi
command -v hdiutil >/dev/null 2>&1 || die "hdiutil not found (this script must run on macOS)"
command -v codesign >/dev/null 2>&1 || die "codesign not found (install the Xcode command line tools:  xcode-select --install)"

# ---------------------------------------------------------------------------
# 4. Compile
# ---------------------------------------------------------------------------
rm -rf "$APP" dist "$DMG" && mkdir -p dist
echo "Compiling for $TARGET (Deno $DENO_VER) ..."
deno compile "${COMPILE_FLAGS[@]}"
[ -s "dist/$EXE_NAME" ] || die "deno compile did not produce dist/$EXE_NAME"

# ---------------------------------------------------------------------------
# 5. Assemble the .app bundle
# ---------------------------------------------------------------------------
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "dist/$EXE_NAME" "$APP/Contents/MacOS/$EXE_NAME"
chmod 755 "$APP/Contents/MacOS/$EXE_NAME"
cp icon.icns "$APP/Contents/Resources/icon.icns"
printf 'APPL????' > "$APP/Contents/PkgInfo"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleName</key><string>Video Downloader</string>
<key>CFBundleDisplayName</key><string>Video Downloader</string>
<key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
<key>CFBundleVersion</key><string>${VERSION}</string>
<key>CFBundleShortVersionString</key><string>${VERSION}</string>
<key>CFBundleExecutable</key><string>${EXE_NAME}</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleSignature</key><string>????</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.video</string>
<key>LSMultipleInstancesProhibited</key><true/>
<key>NSPrincipalClass</key><string>NSApplication</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSAppTransportSecurity</key><dict><key>NSAllowsLocalNetworking</key><true/></dict>
</dict></plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null || die "Info.plist is not valid"

# ---------------------------------------------------------------------------
# 6. Ad-hoc code signature.
#    This is NOT an Apple Developer ID signature and the app is NOT notarized.
#    Apple Silicon refuses to run unsigned code, so the ad-hoc signature is required, not optional.
# ---------------------------------------------------------------------------
xattr -cr "$APP" 2>/dev/null || true
codesign --force --sign - --identifier "$BUNDLE_ID" "$APP" || die "ad-hoc codesign failed (the app would not start on Apple Silicon)"
codesign --verify --verbose=1 "$APP" || die "code signature did not verify"

# ---------------------------------------------------------------------------
# 7. Bundle sanity check
# ---------------------------------------------------------------------------
[ -x "$APP/Contents/MacOS/$EXE_NAME" ] || die "bundle check: executable bit missing"
[ -s "$APP/Contents/Resources/icon.icns" ] || die "bundle check: icon.icns missing"
echo "Bundle check:"
echo "  executable : $(file -b "$APP/Contents/MacOS/$EXE_NAME" | cut -c1-70)"
echo "  identifier : $(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist")"
echo "  signature  : $(codesign -dv "$APP" 2>&1 | grep -E '^(Signature|Identifier)' | tr '\n' ' ')"

# ---------------------------------------------------------------------------
# 8. Disk image (drag-to-Applications installer)
# ---------------------------------------------------------------------------
rm -rf dmgsrc && mkdir dmgsrc && cp -R "$APP" dmgsrc/ && ln -s /Applications dmgsrc/Applications
hdiutil create -volname "Video Downloader" -srcfolder dmgsrc -ov -format UDZO "$DMG"
rm -rf dmgsrc
hdiutil verify "$DMG" >/dev/null || die "the .dmg did not verify"

echo
echo "DONE: $DMG  (and $APP)"
echo "Signed ad-hoc only: NOT notarized and NOT signed with an Apple Developer ID."
echo "First launch on another Mac: right-click the app > Open > Open."
