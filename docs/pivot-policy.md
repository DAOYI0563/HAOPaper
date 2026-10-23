# Pivot Policy

The following decisions require a human actor:

- merge a branch;
- prune a branch;
- change theory assumptions;
- expand the user-approved scope;
- declare an export complete.

Low-risk reruns can be automatic. A timeout never counts as approval.

Implemented v1: branch merge/prune can be requested as pending pivots and are
applied only after approval, with kind, target, choice, reason, actor and
timestamps. The branch page shows the decision history.

Not yet implemented: a pending decision queue and the four non-branch pivot
actions. They should follow the same decision record and never mutate branch or
export state directly.
