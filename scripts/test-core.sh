#!/usr/bin/env bash
set -euo pipefail
export XWIN_CACHE_DIR="${XWIN_CACHE_DIR:-$HOME/.cache/cargo-xwin}"
haopaper_toolchain_env=$(mktemp)
trap 'rm -f "$haopaper_toolchain_env"' EXIT
cargo xwin env --target x86_64-pc-windows-msvc > "$haopaper_toolchain_env"
source "$haopaper_toolchain_env"
unset CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUNNER
cargo test --target x86_64-pc-windows-msvc \
  -p haopaper-domain -p haopaper-storage -p haopaper-model-gateway -p haopaper-orchestrator -p haopaper-literature -p haopaper-compute -p haopaper-report -p haopaper-browser-host -p haopaper-integrity "$@"
