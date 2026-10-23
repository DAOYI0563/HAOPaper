#!/usr/bin/env bash
set -euo pipefail
haopaper_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
haopaper_target_dir=${CARGO_TARGET_DIR:-"$haopaper_root/target"}
if [[ "$haopaper_target_dir" != /* ]]; then
  haopaper_target_dir="$haopaper_root/$haopaper_target_dir"
fi
export CARGO_TARGET_DIR="$haopaper_target_dir"
export XWIN_CACHE_DIR="${XWIN_CACHE_DIR:-$HOME/.cache/cargo-xwin}"
bash "$haopaper_root/scripts/prepare-nsis.sh"
export PATH="${XDG_CACHE_HOME:-$HOME/.cache}/haopaper-nsis/wrapper:$PATH"
export NO_COLOR=true
cd "$haopaper_root"
bash scripts/build-runner.sh
bash scripts/build-browser-host.sh
node scripts/browser-assets.mjs
cd apps/desktop
../../node_modules/.bin/tauri build --runner cargo-xwin --target x86_64-pc-windows-msvc --bundles nsis
