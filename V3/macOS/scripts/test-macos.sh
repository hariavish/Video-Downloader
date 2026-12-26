#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
RUN_LIVE_E2E=false

for arg in "$@"; do
  case "${arg}" in
    --live-youtube)
      RUN_LIVE_E2E=true
      ;;
    *)
      echo "Unknown option: ${arg}" >&2
      echo "Usage: $0 [--live-youtube]" >&2
      exit 2
      ;;
  esac
done

fail() {
  echo "[Grabber V3 macOS Tests] ERROR: $*" >&2
  exit 1
}

if [[ -f "${HOME}/.cargo/env" ]]; then
  # shellcheck disable=SC1091
  source "${HOME}/.cargo/env"
fi

command -v node >/dev/null 2>&1 || fail "node not found."
command -v npm >/dev/null 2>&1 || fail "npm not found."
command -v cargo >/dev/null 2>&1 || fail "cargo not found."

cd "${PROJECT_DIR}"

echo "==> 1/5 Running frontend audit & contract tests..."
npm test

echo "==> 2/5 Building frontend production bundle..."
npm run build

echo "==> 3/5 Checking Rust formatting..."
cargo fmt --manifest-path src-tauri/Cargo.toml --check

echo "==> 4/5 Running strict Clippy (-D warnings)..."
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --features custom-protocol -- -D warnings

echo "==> 5/5 Running Rust unit & integration tests..."
cargo test --manifest-path src-tauri/Cargo.toml --features custom-protocol

if [[ "${RUN_LIVE_E2E}" == "true" ]]; then
  echo "==> Running live YouTube E2E tests (requires internet)..."
  cargo test --manifest-path src-tauri/Cargo.toml --test live_youtube_e2e --features custom-protocol -- --ignored --nocapture
fi

echo "==> All requested macOS checks passed."
