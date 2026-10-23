# Research Branch Model

Branches are project-scoped hypotheses. Each branch stores a title, a testable
hypothesis, a falsifier, parent, status and research revision.

## Status

`proposed → active → merged | pruned`

`blocked` may return to `active`. A merged/pruned branch is terminal and cannot
receive new evidence or evaluation. The root branch is `root-<project_id>` and
cannot be merged or pruned.

## Evidence

Records, tasks and artifacts carry `branch_id`. Missing ids resolve to the root
branch. `AssignBranch` moves objects to a branch and records the refs in the
branch. A merge requires:

1. an active non-root branch;
2. a locked held-out `test_metric` > `trunk_metric + merge_margin`;
3. at least one simulation result on the branch;
4. a passed integrity report on the branch;
5. a persisted human merge decision/reason.

## Migration

Schema v7 adds `branch_id` columns and backfills the root branch. The migration
uses a staged copy, `integrity_check` and `foreign_key_check`; the previous
database remains under `upgrades/`.

## Comparison

The branch page compares up to four branches. It shows status, test/trunk/margin,
evidence count, the latest theory record and the latest simulation-code record
for each selected branch. Excerpts, not a line-level diff, are shown.

## Current limit

Simulation code and result directories are branch-scoped
(`simulation/branches/<branch>/<attempt>` and `results/<branch>/<attempt>`).
Records and receipts carry `branch_id`.
