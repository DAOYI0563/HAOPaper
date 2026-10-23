# ADR-002: Research artifact v1 schema

- Status: accepted
- Date: 2026-10-24

Artifact v1 is a directory with `manifest.json`, `PAPER.md`, `logic/`,
`trace/`, `evidence/`, `src/` and `integrity_report.json`. Every file except
`manifest.json` is listed in the manifest with a SHA-256 hash and size. Paths
are relative. Export is deterministic: timestamps come from the frozen snapshot,
not wall-clock time.

The existing HTML/Markdown report remains the human-facing export. The artifact
is the canonical machine-readable evidence graph and must validate before the
export is recorded as complete.
