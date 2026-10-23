# HAOPaper Eval Harness

Deterministic, local evaluation for changes that affect the research workflow.

## Commands

```bash
# all mock tasks
cargo run -p haopaper-eval -- --all --mode mock

# one task
cargo run -p haopaper-eval -- --task project-create --mode mock

# compare against the checked-in baseline
cargo run -p haopaper-eval -- --all --mode mock \
  --compare eval/baselines/v0.1.0.json

# list tasks
cargo run -p haopaper-eval -- --list
```

Results are written to `eval/runs/<run-id>/result.json` and `report.md`.
`eval/runs/` is ignored by Git; baselines are tracked.

## Task layout

```text
eval/tasks/<id>/
├── task.json      # schema: eval/schema/task.schema.json
└── rubric.md      # human-readable acceptance criteria
```

A task is executed by the Rust evaluator. Adding a task requires both the
`task.json` declaration and an implementation branch in
`crates/eval/src/main.rs`.

## Baseline policy

- `eval/baselines/v0.1.0.json` is the current regression baseline.
- A baseline update must be a separate commit with the reason and the new
  result attached.
- `--compare` fails only when a previously passing task becomes failed or
  errored; new tasks and improvements are reported but do not fail the run.
- Mock tasks must not call external APIs. Live tasks are manual/nightly only.

## Current tasks

| ID | Domain | What it verifies |
| --- | --- | --- |
| `project-create` | general | project creation, initial message, duplicate request idempotency, chat task queue |
| `integrity-clean` | general | a clean archive passes integrity audit |
| `integrity-broken` | general | a missing reference is reported as Critical |
| `integrity-proof-gap` | general | a `proved` claim with open obligations is Critical |
| `message-idempotency` | general | duplicate `request_id` does not duplicate messages/tasks |
| `archive-guard` | general | a queued run blocks archive until cancelled |
| `settings-revision-guard` | general | stale settings revisions are rejected |
| `artifact-export` | general | artifact manifest, hash validation and tamper detection |
| `artifact-reproducibility` | general | two exports produce identical hashes and bytes |
| `run-control` | general | start/pause/cancel run transitions |
| `records-pagination` | general | record total/offset/limit and substring query |
| `settings-context-limit` | general | context_limit below 1024 is rejected |
| `branch-decisions` | general | root/child branch, evidence assignment, merge gate, prune/merge decisions |
| `policy-lifecycle` | general | draft/evaluate/promote/supersede/rollback policy variants |
| `pivot-queue` | general | pending pivot, approve/reject, one-shot decision lock |
| `policy-tool-gate` | general | promoted tool_policy blocks browser commands |
| `signal-receipt` | communications | SNR/BER simulation receipt survives audit and artifact export |
| `ml-heldout` | ml | held-out test/trunk/margin and merge reason survive in branch trace |
| `trace-dead-end` | optimization | pruned negative-result branch remains in trace |

The plan targets 12 tasks across communications/signal processing, ML and
optimization/statistics. This is the initial 19-task slice. The three domain tasks currently verify
domain payload/evidence preservation; real domain algorithm benchmarks remain
the Phase 1 open item.

## Data license

All committed eval tasks use synthetic or repository-local data. No
ScienceAgentBench, RE-Bench, password-protected data, or unlicensed full-text
papers are committed. Live eval against external datasets is a manual,
separately licensed operation.
