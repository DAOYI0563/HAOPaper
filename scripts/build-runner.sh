#!/usr/bin/env bash
set -euo pipefail
haopaper_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$haopaper_root"
haopaper_target_dir=${CARGO_TARGET_DIR:-"$haopaper_root/target"}
if [[ "$haopaper_target_dir" != /* ]]; then
  haopaper_target_dir="$haopaper_root/$haopaper_target_dir"
fi
export CARGO_TARGET_DIR="$haopaper_target_dir"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
cargo build --locked --target x86_64-unknown-linux-musl -p haopaper-job-runner --release
mkdir -p apps/desktop/binaries "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release/binaries"
cp "$CARGO_TARGET_DIR/x86_64-unknown-linux-musl/release/haopaper-job-runner" apps/desktop/binaries/haopaper-job-runner-linux-x64
cp apps/desktop/binaries/haopaper-job-runner-linux-x64 "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release/binaries/"
