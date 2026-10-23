# Eval Guide

`haopaper-eval` is a local, deterministic evaluator. It never reads or mutates
the production workspace.

```bash
cargo run -p haopaper-eval -- --all --mode mock
cargo run -p haopaper-eval -- --all --mode mock \
  --compare eval/baselines/v0.1.0.json
cargo run -p haopaper-eval -- --task branch-decisions --mode mock
```

Tasks live in `eval/tasks/<id>/task.json` with a `rubric.md`. The Rust runner
implements each task. Modes: `mock` is CI-safe and offline; `live` is reserved
for manual runs.

Baseline policy:

- `eval/baselines/v0.1.0.json` is the regression baseline.
- A passing task that becomes failed/errored fails the comparison.
- New tasks and improvements do not fail the comparison.
- Baseline updates are separate commits with the reason and new result.

Current tasks cover project creation, idempotency, archive guards, settings,
records pagination, integrity, artifact validation/reproducibility, branch
lifecycle/margin and policy lifecycle. Domain-specific SIG/ML/OPT tasks remain
the Phase 1 open item.
