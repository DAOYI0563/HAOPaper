# ADR-001: Eval harness is independent of the product database

- Status: accepted
- Date: 2026-10-24

The evaluator creates its own temporary workspace and talks to the same public
command/domain APIs as the desktop app. It never reads or mutates the user's
production database. Baselines are JSON artifacts under `eval/baselines/`.

Consequences: eval runs can be reproduced on CI; a broken eval cannot corrupt a
research project; live eval runs require an isolated data directory.
