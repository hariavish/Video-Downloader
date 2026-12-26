#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
ARCH_MODE="host"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch)
      if [[ $# -lt 2 || -z "${2:-}" ]]; then
        echo "Missing value for --arch" >&2
        echo "Usage: $0 [--arch host|arm64|x86_64|universal]" >&2
        exit 2
      fi
      ARCH_MODE="$2"
      shift 2
      ;;
    *)
      echo "Unknown argument: $1" >&2
      echo "Usage: $0 [--arch host|arm64|x86_64|universal]" >&2
      exit 2
      ;;
  esac
done

fail() {
  echo "[Grabber V3 macOS Build] ERROR: $*" >&2
  exit 1
}

if [[ "$(uname -s)" != "Darwin" ]]; then
  fail "build-macos.sh must be run on macOS."
fi

if [[ -f "${HOME}/.cargo/env" ]]; then
  # shellcheck disable=SC1091
  source "${HOME}/.cargo/env"
fi

xcode-select -p >/dev/null 2>&1 || fail "Xcode Command Line Tools missing. Run: xcode-select --install"
command -v npm >/dev/null 2>&1 || fail "npm missing."
command -v cargo >/dev/null 2>&1 || fail "cargo missing."
command -v rustup >/dev/null 2>&1 || fail "rustup missing."
command -v lipo >/dev/null 2>&1 || fail "lipo missing (install Xcode Command Line Tools)."
command -v codesign >/dev/null 2>&1 || fail "codesign missing (install Xcode Command Line Tools)."

HOST_ARCH="$(uname -m)"
case "${ARCH_MODE}" in
  host)
    if [[ "${HOST_ARCH}" == "arm64" ]]; then
      TAURI_TARGET="aarch64-apple-darwin"
      EXPECTED_ARCH="arm64"
    else
      TAURI_TARGET="x86_64-apple-darwin"
      EXPECTED_ARCH="x86_64"
    fi
    ;;
  arm64)
    TAURI_TARGET="aarch64-apple-darwin"
    EXPECTED_ARCH="arm64"
    ;;
  x86_64)
    TAURI_TARGET="x86_64-apple-darwin"
    EXPECTED_ARCH="x86_64"
    ;;
  universal)
    TAURI_TARGET="universal-apple-darwin"
    EXPECTED_ARCH="universal"
    ;;
  *)
    fail "Invalid --arch '${ARCH_MODE}'. Expected host, arm64, x86_64, or universal."
    ;;
esac

INSTALLED_TARGETS="$(rustup target list --installed)"
if [[ "${TAURI_TARGET}" == "universal-apple-darwin" ]]; then
  echo "${INSTALLED_TARGETS}" | grep -q "aarch64-apple-darwin" || fail "Missing target aarch64-apple-darwin (run: rustup target add aarch64-apple-darwin)"
  echo "${INSTALLED_TARGETS}" | grep -q "x86_64-apple-darwin" || fail "Missing target x86_64-apple-darwin (run: rustup target add x86_64-apple-darwin)"
else
  echo "${INSTALLED_TARGETS}" | grep -q "${TAURI_TARGET}" || fail "Missing Rust target ${TAURI_TARGET} (run: rustup target add ${TAURI_TARGET})"
fi

cd "${PROJECT_DIR}"
if [[ ! -d node_modules ]]; then
  fail "node_modules missing. Run: bash scripts/setup-macos.sh"
fi

ENTITLEMENTS="${PROJECT_DIR}/src-tauri/entitlements.plist"
[[ -f "${ENTITLEMENTS}" ]] || fail "Missing entitlements file: ${ENTITLEMENTS}"

echo "==> Building Grabber V3.0.0 .app bundle for target: ${TAURI_TARGET}..."
# tauri.conf.json runs beforeBuildCommand ("npm run build") automatically; avoid building frontend twice.
# Clear APPLE_SIGNING_IDENTITY from the environment (unset, NOT empty string — Tauri treats "" as a
# literal identity name) so our explicit signing step below is the single authoritative signer.
SIGN_ID="${APPLE_SIGNING_IDENTITY:-}"
env -u APPLE_SIGNING_IDENTITY npm run tauri -- build --target "${TAURI_TARGET}" --bundles app

BUNDLE_APP="${PROJECT_DIR}/src-tauri/target/${TAURI_TARGET}/release/bundle/macos/Grabber.app"
APP_BIN="${BUNDLE_APP}/Contents/MacOS/grabber-v3"
INFO_PLIST="${BUNDLE_APP}/Contents/Info.plist"
APP_ICON="${BUNDLE_APP}/Contents/Resources/icon.icns"

[[ -d "${BUNDLE_APP}" ]] || fail "Expected .app bundle was not created at ${BUNDLE_APP}"
[[ -x "${APP_BIN}" ]] || fail "Expected executable missing or not executable: ${APP_BIN}"
[[ -f "${INFO_PLIST}" ]] || fail "Missing bundle Info.plist: ${INFO_PLIST}"
[[ -f "${APP_ICON}" ]] || fail "Missing bundled app icon: ${APP_ICON}"

BUNDLE_VER="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "${INFO_PLIST}" 2>/dev/null || true)"
BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "${INFO_PLIST}" 2>/dev/null || true)"
if [[ "${BUNDLE_VER}" != "3.0.0" ]]; then
  fail "Unexpected CFBundleShortVersionString '${BUNDLE_VER}' (expected '3.0.0')."
fi
if [[ "${BUNDLE_ID}" != "com.grabber.v3" ]]; then
  fail "Unexpected CFBundleIdentifier '${BUNDLE_ID}' (expected 'com.grabber.v3')."
fi

ACTUAL_ARCHS="$(lipo -archs "${APP_BIN}")"
echo "==> Binary architectures: ${ACTUAL_ARCHS}"
case "${EXPECTED_ARCH}" in
  arm64)
    [[ "${ACTUAL_ARCHS}" == *"arm64"* ]] || fail "Binary is missing arm64 architecture (found: ${ACTUAL_ARCHS})."
    ;;
  x86_64)
    [[ "${ACTUAL_ARCHS}" == *"x86_64"* ]] || fail "Binary is missing x86_64 architecture (found: ${ACTUAL_ARCHS})."
    ;;
  universal)
    [[ "${ACTUAL_ARCHS}" == *"arm64"* && "${ACTUAL_ARCHS}" == *"x86_64"* ]] || fail "Universal binary missing arm64 or x86_64 slice (found: ${ACTUAL_ARCHS})."
    ;;
esac

if [[ -n "${SIGN_ID}" && "${SIGN_ID}" != "-" ]]; then
  echo "==> Developer ID code-signing Grabber.app with identity: ${SIGN_ID}"
  # Sign any nested Mach-O helpers/frameworks inside-out before signing the outer bundle.
  if [[ -d "${BUNDLE_APP}/Contents/Frameworks" ]]; then
    find "${BUNDLE_APP}/Contents/Frameworks" -type f \( -name "*.dylib" -o -perm -111 \) -print0 | while IFS= read -r -d '' nested; do
      codesign --force --options runtime --timestamp --sign "${SIGN_ID}" "${nested}"
    done
  fi
  codesign --force --options runtime --timestamp --entitlements "${ENTITLEMENTS}" --sign "${SIGN_ID}" "${BUNDLE_APP}"
  SIGNING_MODE="Developer ID signed (not yet notarized until DMG/zip notarization succeeds)"
else
  echo "==> Applying AD-HOC local signature (no Developer ID APPLE_SIGNING_IDENTITY configured)."
  echo "    NOTE: Ad-hoc builds are for local testing only — NOT Developer ID signed, NOT notarized,"
  echo "    and NOT Gatekeeper-ready for public distribution."
  codesign --force --options runtime --entitlements "${ENTITLEMENTS}" --sign - "${BUNDLE_APP}"
  SIGNING_MODE="Ad-hoc local signature (NOT Developer ID signed, NOT notarized)"
fi

echo "==> Verifying code signature..."
codesign --verify --deep --strict --verbose=2 "${BUNDLE_APP}"
codesign -dv --verbose=2 "${BUNDLE_APP}" 2>&1 | grep -E '^(Identifier|Format|CodeDirectory|Signature|Authority|TeamIdentifier|Runtime Version|Sealed Resources)=' || true

echo "==> Built Grabber.app: ${BUNDLE_APP}"
echo "==> Version: ${BUNDLE_VER} | Identifier: ${BUNDLE_ID} | Arch: ${ACTUAL_ARCHS}"
echo "==> Signing status: ${SIGNING_MODE}"
