#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
ARCH_MODE="host"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch)
      ARCH_MODE="${2:-}"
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

HOST_ARCH="$(uname -m)"
case "${ARCH_MODE}" in
  host)
    if [[ "${HOST_ARCH}" == "arm64" ]]; then
      TAURI_TARGET="aarch64-apple-darwin"
    else
      TAURI_TARGET="x86_64-apple-darwin"
    fi
    ;;
  arm64)
    TAURI_TARGET="aarch64-apple-darwin"
    ;;
  x86_64)
    TAURI_TARGET="x86_64-apple-darwin"
    ;;
  universal)
    TAURI_TARGET="universal-apple-darwin"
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

echo "==> Building Grabber V3.0.0 .app bundle for target: ${TAURI_TARGET}..."
npm run build
npm run tauri -- build --target "${TAURI_TARGET}" --bundles app

BUNDLE_APP="${PROJECT_DIR}/src-tauri/target/${TAURI_TARGET}/release/bundle/macos/Grabber.app"
if [[ ! -d "${BUNDLE_APP}" ]]; then
  fail "Expected .app bundle was not created at ${BUNDLE_APP}"
fi

if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  echo "==> Code-signing Grabber.app with configured APPLE_SIGNING_IDENTITY..."
  codesign --force --deep --options runtime --entitlements "${PROJECT_DIR}/src-tauri/entitlements.plist" --sign "${APPLE_SIGNING_IDENTITY}" "${BUNDLE_APP}"
else
  echo "==> Applying ad-hoc local signature (no APPLE_SIGNING_IDENTITY set)..."
  codesign --force --deep --sign - "${BUNDLE_APP}"
fi

echo "==> Built Grabber.app: ${BUNDLE_APP}"
lipo -info "${BUNDLE_APP}/Contents/MacOS/grabber-v3" || true
codesign --verify --deep --strict "${BUNDLE_APP}"
