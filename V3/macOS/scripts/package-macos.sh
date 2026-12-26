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
  echo "[Grabber V3 macOS Package] ERROR: $*" >&2
  exit 1
}

if [[ "$(uname -s)" != "Darwin" ]]; then
  fail "package-macos.sh must be run on macOS."
fi

command -v hdiutil >/dev/null 2>&1 || fail "macOS hdiutil not found."

if [[ -f "${HOME}/.cargo/env" ]]; then
  # shellcheck disable=SC1091
  source "${HOME}/.cargo/env"
fi

HOST_ARCH="$(uname -m)"
case "${ARCH_MODE}" in
  host)
    if [[ "${HOST_ARCH}" == "arm64" ]]; then
      TAURI_TARGET="aarch64-apple-darwin"
    else
      TAURI_TARGET="x86_64-apple-darwin"
    fi
    ;;
  arm64) TAURI_TARGET="aarch64-apple-darwin" ;;
  x86_64) TAURI_TARGET="x86_64-apple-darwin" ;;
  universal) TAURI_TARGET="universal-apple-darwin" ;;
  *) fail "Invalid --arch '${ARCH_MODE}'. Expected host, arm64, x86_64, or universal." ;;
esac

# First build and verify .app (handles signing / ad-hoc signing)
bash "${SCRIPT_DIR}/build-macos.sh" --arch "${ARCH_MODE}"

cd "${PROJECT_DIR}"
echo "==> Creating DMG installer for target ${TAURI_TARGET}..."
npm run tauri -- build --target "${TAURI_TARGET}" --bundles dmg

DMG_DIR="${PROJECT_DIR}/src-tauri/target/${TAURI_TARGET}/release/bundle/dmg"
DMG_PATH="$(find "${DMG_DIR}" -maxdepth 1 -name '*.dmg' | head -n 1 || true)"
if [[ -z "${DMG_PATH}" || ! -f "${DMG_PATH}" ]]; then
  fail "DMG output not found in ${DMG_DIR}"
fi

if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  echo "==> Signing DMG with APPLE_SIGNING_IDENTITY..."
  codesign --force --sign "${APPLE_SIGNING_IDENTITY}" "${DMG_PATH}"
  if [[ -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
    echo "==> Submitting DMG for Apple notarization (profile: ${APPLE_NOTARY_PROFILE})..."
    xcrun notarytool submit "${DMG_PATH}" --keychain-profile "${APPLE_NOTARY_PROFILE}" --wait
    xcrun stapler staple "${DMG_PATH}"
  else
    echo "APPLE_NOTARY_PROFILE is not set; skipping Apple notarization."
  fi
fi

echo "==> DMG ready: ${DMG_PATH}"
shasum -a 256 "${DMG_PATH}"
