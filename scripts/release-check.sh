#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D clippy::correctness
cargo test --locked --no-fail-fast \
  -p haopaper-domain \
  -p haopaper-storage \
  -p haopaper-model-gateway \
  -p haopaper-judgment \
  -p haopaper-orchestrator \
  -p haopaper-literature \
  -p haopaper-compute \
  -p haopaper-report \
  -p haopaper-browser-host \
  -p haopaper-integrity \
  -p haopaper-artifact
cargo run --locked -p haopaper-eval -- --all --mode mock \
  --compare eval/baselines/v0.1.0.json
