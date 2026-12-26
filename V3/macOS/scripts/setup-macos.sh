#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

fail() {
  echo "[Grabber V3 macOS Setup] ERROR: $*" >&2
  exit 1
}

if [[ "$(uname -s)" != "Darwin" ]]; then
  fail "setup-macos.sh must be run on macOS (detected $(uname -s))."
fi

echo "==> Checking Xcode Command Line Tools..."
if ! xcode-select -p >/dev/null 2>&1; then
  fail "Xcode Command Line Tools are not installed. Run: xcode-select --install"
fi

echo "==> Checking Node.js and npm..."
command -v node >/dev/null 2>&1 || fail "Node.js is required (>= 20). Install via Homebrew: brew install node"
command -v npm >/dev/null 2>&1 || fail "npm is required."
NODE_MAJOR="$(node -e 'process.stdout.write(String(process.versions.node.split(".")[0]))')"
if [[ "${NODE_MAJOR}" -lt 20 ]]; then
  fail "Node.js >= 20 is required (found $(node -v)). Run: brew upgrade node"
fi

echo "==> Checking Rust toolchain..."
if [[ -f "${HOME}/.cargo/env" ]]; then
  # shellcheck disable=SC1091
  source "${HOME}/.cargo/env"
fi
command -v rustc >/dev/null 2>&1 || fail "Rust is not installed. Run: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
command -v cargo >/dev/null 2>&1 || fail "cargo not found on PATH."
command -v rustup >/dev/null 2>&1 || fail "rustup not found on PATH."

HOST_ARCH="$(uname -m)"
if [[ "${HOST_ARCH}" == "arm64" ]]; then
  echo "==> Ensuring Apple Silicon Rust target (aarch64-apple-darwin)..."
  rustup target add aarch64-apple-darwin
else
  echo "==> Ensuring Intel Rust target (x86_64-apple-darwin)..."
  rustup target add x86_64-apple-darwin
fi

echo "==> Optional Homebrew native tools check..."
BREW_BIN=""
if command -v brew >/dev/null 2>&1; then
  BREW_BIN="$(command -v brew)"
elif [[ -x /opt/homebrew/bin/brew ]]; then
  BREW_BIN="/opt/homebrew/bin/brew"
elif [[ -x /usr/local/bin/brew ]]; then
  BREW_BIN="/usr/local/bin/brew"
fi

if [[ -n "${BREW_BIN}" ]]; then
  echo "Homebrew detected at ${BREW_BIN}."
  HAS_FFMPEG=false
  HAS_YTDLP=false
  (command -v ffmpeg >/dev/null 2>&1 || [[ -x /opt/homebrew/bin/ffmpeg ]] || [[ -x /usr/local/bin/ffmpeg ]]) && HAS_FFMPEG=true
  (command -v yt-dlp >/dev/null 2>&1 || [[ -x /opt/homebrew/bin/yt-dlp ]] || [[ -x /usr/local/bin/yt-dlp ]]) && HAS_YTDLP=true
  if [[ "${HAS_FFMPEG}" == "false" || "${HAS_YTDLP}" == "false" ]]; then
    echo "Tip: For native Apple Silicon FFmpeg/yt-dlp performance you can optionally run:"
    echo "  ${BREW_BIN} install yt-dlp ffmpeg"
    echo "(Grabber can also download SHA-256-verified yt-dlp_macos and static FFmpeg/FFprobe automatically inside the app.)"
  fi
else
  echo "Homebrew not detected (optional). Grabber will download SHA-256-verified tools into ~/Library/Application Support/com.grabber.v3/tools."
fi

echo "==> Installing frontend npm dependencies in ${PROJECT_DIR}..."
cd "${PROJECT_DIR}"
if [[ -f package-lock.json ]]; then
  npm ci
else
  npm install
fi

echo "==> Setup complete. Next steps:"
echo "  Run tests:        bash scripts/test-macos.sh"
echo "  Launch dev build: npm run tauri:dev"
echo "  Build .app/.dmg:  bash scripts/package-macos.sh"
