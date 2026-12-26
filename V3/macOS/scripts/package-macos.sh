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
  echo "[Grabber V3 macOS Package] ERROR: $*" >&2
  exit 1
}

if [[ "$(uname -s)" != "Darwin" ]]; then
  fail "package-macos.sh must be run on macOS."
fi

command -v hdiutil >/dev/null 2>&1 || fail "macOS hdiutil not found."
command -v codesign >/dev/null 2>&1 || fail "codesign not found (install Xcode Command Line Tools)."
command -v shasum >/dev/null 2>&1 || fail "shasum not found."

if [[ -f "${HOME}/.cargo/env" ]]; then
  # shellcheck disable=SC1091
  source "${HOME}/.cargo/env"
fi

HOST_ARCH="$(uname -m)"
case "${ARCH_MODE}" in
  host)
    if [[ "${HOST_ARCH}" == "arm64" ]]; then
      TAURI_TARGET="aarch64-apple-darwin"
      DMG_ARCH_LABEL="aarch64"
    else
      TAURI_TARGET="x86_64-apple-darwin"
      DMG_ARCH_LABEL="x86_64"
    fi
    ;;
  arm64)
    TAURI_TARGET="aarch64-apple-darwin"
    DMG_ARCH_LABEL="aarch64"
    ;;
  x86_64)
    TAURI_TARGET="x86_64-apple-darwin"
    DMG_ARCH_LABEL="x86_64"
    ;;
  universal)
    TAURI_TARGET="universal-apple-darwin"
    DMG_ARCH_LABEL="universal"
    ;;
  *)
    fail "Invalid --arch '${ARCH_MODE}'. Expected host, arm64, x86_64, or universal."
    ;;
esac

# Step 1: Build, verify, and sign Grabber.app ONCE.
# Do NOT invoke `tauri build --bundles dmg` afterwards, because that would trigger a second
# build and silently replace/invalidate the signed .app bundle.
bash "${SCRIPT_DIR}/build-macos.sh" --arch "${ARCH_MODE}"

BUNDLE_APP="${PROJECT_DIR}/src-tauri/target/${TAURI_TARGET}/release/bundle/macos/Grabber.app"
[[ -d "${BUNDLE_APP}" ]] || fail "Signed app bundle not found at ${BUNDLE_APP}"

APP_VER="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "${BUNDLE_APP}/Contents/Info.plist")"
DMG_DIR="${PROJECT_DIR}/src-tauri/target/${TAURI_TARGET}/release/bundle/dmg"
DMG_NAME="Grabber_${APP_VER}_${DMG_ARCH_LABEL}.dmg"
DMG_PATH="${DMG_DIR}/${DMG_NAME}"
TMP_DMG="${DMG_DIR}/.${DMG_NAME}.tmp.dmg"
STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/grabber-dmg-stage.XXXXXX")"

cleanup() {
  rm -rf "${STAGE_DIR}"
  rm -f "${TMP_DMG}"
}
trap cleanup EXIT

mkdir -p "${DMG_DIR}"

echo "==> Verifying Grabber.app signature before packaging DMG..."
codesign --verify --deep --strict "${BUNDLE_APP}"

echo "==> Staging signed Grabber.app and /Applications symlink for DMG..."
# ditto preserves macOS extended attributes, symlinks, resource forks, and code signatures.
ditto "${BUNDLE_APP}" "${STAGE_DIR}/Grabber.app"
ln -s /Applications "${STAGE_DIR}/Applications"
codesign --verify --deep --strict "${STAGE_DIR}/Grabber.app"

echo "==> Creating compressed UDZO DMG at ${DMG_PATH}..."
rm -f "${TMP_DMG}"
hdiutil create \
  -volname "Grabber" \
  -srcfolder "${STAGE_DIR}" \
  -ov \
  -format UDZO \
  -imagekey zlib-level=9 \
  "${TMP_DMG}"

mv -f "${TMP_DMG}" "${DMG_PATH}"

echo "==> Verifying DMG integrity with hdiutil verify..."
hdiutil verify "${DMG_PATH}"

SIGN_ID="${APPLE_SIGNING_IDENTITY:-}"
SIGN_STATUS="Ad-hoc signed app inside unsigned DMG (local testing only — NOT Developer ID signed, NOT notarized)"
NOTARY_STATUS="Skipped (no Developer ID signing credentials configured)"

if [[ -n "${SIGN_ID}" && "${SIGN_ID}" != "-" ]]; then
  echo "==> Signing DMG with Developer ID identity: ${SIGN_ID}"
  codesign --force --timestamp --sign "${SIGN_ID}" "${DMG_PATH}"
  codesign --verify --strict --verbose=2 "${DMG_PATH}"
  SIGN_STATUS="Developer ID signed (.app and .dmg)"

  if [[ -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
    echo "==> Submitting DMG for Apple notarization (keychain profile: ${APPLE_NOTARY_PROFILE})..."
    xcrun notarytool submit "${DMG_PATH}" --keychain-profile "${APPLE_NOTARY_PROFILE}" --wait
    echo "==> Stapling notarization ticket to DMG..."
    xcrun stapler staple "${DMG_PATH}"
    xcrun stapler validate "${DMG_PATH}"
    NOTARY_STATUS="Notarized and stapled (profile: ${APPLE_NOTARY_PROFILE})"
    echo "==> Checking Gatekeeper assessment..."
    spctl --assess --type open --context context:primary-signature --verbose "${DMG_PATH}"
  else
    echo "    NOTE: APPLE_NOTARY_PROFILE is not set; skipping Apple notarization."
    NOTARY_STATUS="Skipped (APPLE_NOTARY_PROFILE not set)"
  fi
fi

# Re-verify that the original Grabber.app bundle remains intact and validly signed.
codesign --verify --deep --strict "${BUNDLE_APP}"

DMG_SHA256="$(shasum -a 256 "${DMG_PATH}" | awk '{print $1}')"
printf "%s  %s\n" "${DMG_SHA256}" "${DMG_NAME}" > "${DMG_PATH}.sha256"

echo ""
echo "==> Packaging complete"
echo "    .app:         ${BUNDLE_APP}"
echo "    .dmg:         ${DMG_PATH}"
echo "    .sha256:      ${DMG_PATH}.sha256"
echo "    SHA-256:      ${DMG_SHA256}"
echo "    Signing:      ${SIGN_STATUS}"
echo "    Notarization: ${NOTARY_STATUS}"
