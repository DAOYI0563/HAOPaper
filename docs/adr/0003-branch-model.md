# ADR-003: Branch data model and migration

- Status: accepted (v1; execution isolation is metadata-only)
- Date: 2026-10-24

Branches are project-scoped research hypotheses. Each branch has a parent, a
status (`proposed`, `active`, `merged`, `pruned`, `blocked`, `archived`), and
its own dev/test evidence. Records, tasks and artifacts are branch-scoped; the
root branch is backfilled for existing projects. A merge requires held-out
evidence, an integrity report and a human pivot decision.

Migration must be additive and reversible: new columns/tables only, backfill in
a transaction, and keep a pre-migration backup.
