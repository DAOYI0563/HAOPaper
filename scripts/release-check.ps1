# HAOPaper 完整发布检查（Windows 原生，替代原 release-check.sh）。
# 用法：powershell -ExecutionPolicy Bypass -File scripts/release-check.ps1
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --workspace --all-targets --locked -- -D clippy::correctness
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test --locked --no-fail-fast `
  -p haopaper-domain `
  -p haopaper-storage `
  -p haopaper-model-gateway `
  -p haopaper-judgment `
  -p haopaper-orchestrator `
  -p haopaper-literature `
  -p haopaper-compute `
  -p haopaper-report `
  -p haopaper-browser-host `
  -p haopaper-integrity `
  -p haopaper-artifact
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo run --locked -p haopaper-eval -- --all --mode mock --compare eval/baselines/v0.1.0.json
exit $LASTEXITCODE
