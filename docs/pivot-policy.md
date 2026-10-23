# Pivot Policy

The following decisions require a human actor:

- merge a branch;
- prune a branch;
- change theory assumptions;
- expand the user-approved scope;
- declare an export complete.

Low-risk reruns can be automatic. A timeout never counts as approval.

Implemented v1: branch merge/prune can be requested as pending pivots and are
applied only after approval; export creates an `export_complete` pending pivot and refuses to export until
approved; approving `expand_scope` marks the proposal `approved_pending_brief`
but never edits the user brief automatically. Decisions store kind, target,
choice, reason, actor and timestamps.

Not yet implemented: a pending decision queue and the four non-branch pivot
actions. They should follow the same decision record and never mutate branch or
export state directly.
