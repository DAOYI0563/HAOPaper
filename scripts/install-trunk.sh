#!/usr/bin/env bash
set -euo pipefail
haopaper_trunk_version=0.21.14
haopaper_tools_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)/.tools"
mkdir -p "$haopaper_tools_dir"
haopaper_trunk_archive=$(mktemp)
trap 'rm -f "$haopaper_trunk_archive"' EXIT
curl --fail --location --proto '=https' --tlsv1.2 \
  "https://github.com/trunk-rs/trunk/releases/download/v${haopaper_trunk_version}/trunk-x86_64-unknown-linux-gnu.tar.gz" \
  -o "$haopaper_trunk_archive"
tar -xzf "$haopaper_trunk_archive" -C "$haopaper_tools_dir" trunk
"$haopaper_tools_dir/trunk" --version
