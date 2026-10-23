# ADR-005: Human approval boundaries for pivots

- Status: accepted
- Date: 2026-10-24

The following actions require a human decision: merge a branch, prune a branch,
change the theory assumptions, expand the user-approved scope, and declare an
export complete. Low-risk reruns may be automatic. A timeout never counts as
approval; pending decisions remain pending.

Every decision stores the actor, choice, reason, timestamp and the evidence
snapshot it was based on.
