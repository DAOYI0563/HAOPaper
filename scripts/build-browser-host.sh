#!/usr/bin/env bash
set -euo pipefail
haopaper_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$haopaper_root"
haopaper_target_dir=${CARGO_TARGET_DIR:-"$haopaper_root/target"}
if [[ "$haopaper_target_dir" != /* ]]; then
  haopaper_target_dir="$haopaper_root/$haopaper_target_dir"
fi
export CARGO_TARGET_DIR="$haopaper_target_dir"
export XWIN_CACHE_DIR="${XWIN_CACHE_DIR:-$HOME/.cache/cargo-xwin}"
cargo xwin build --locked --target x86_64-pc-windows-msvc -p haopaper-browser-host --release
mkdir -p apps/desktop/binaries "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release/binaries"
cp "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release/haopaper-browser-host.exe" apps/desktop/binaries/haopaper-browser-host.exe
cp apps/desktop/binaries/haopaper-browser-host.exe "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release/binaries/haopaper-browser-host.exe"
