# Research Artifact Schema v1

An artifact is a directory. `manifest.json` is the root index; every other
file is listed with a relative path, byte size and SHA-256.

```text
artifact/
├── PAPER.md
├── manifest.json
├── logic/{claims,experiments,related_work,assumptions}.md
├── trace/exploration_tree.json
├── evidence/receipts.json
├── src/README.md
└── integrity_report.json
```

## Manifest

Required fields: `schema_version`, `artifact_id`, `project_id`, `run_id`,
`research_revision`, `created_at`, `files`, `records`, `claims`,
`integrity_report`.

- `artifact_id` is deterministic: `artifact-<project_id>-r<revision>`.
- `created_at` is the frozen snapshot time, not wall-clock time.
- `files[]` paths must be relative and must not escape the artifact directory.
- `records[]` carries record id/revision/kind/branch_id.
- `claims[]` is the machine-readable claim index.
- `integrity_report` is a relative path to the embedded report.

## Validation

`haopaper-artifact::validate` checks schema, path safety, existence, size,
SHA-256 and the embedded integrity report. `validate` does not mutate the
artifact. The validator is also exposed by the `artifact-export` eval task.
