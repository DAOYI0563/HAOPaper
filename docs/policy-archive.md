# Policy Archive

Policy variants are versioned inference-time artifacts. Kinds:

- `theory_prompt`
- `context_compaction`
- `simulation_code`
- `route_policy`
- `tool_policy`

## Lifecycle

`draft → evaluated → promoted → superseded | rolled_back`

- A draft stores name, content and optional baseline.
- Evaluation stores a JSON metrics object. Promotion requires
  `metrics.passed = true`.
- Promoting a same-kind variant supersedes the previously promoted one.
- Rollback is terminal and keeps the evaluation and reason.
- Production Rust code is never modified by a policy.

## Current limit

The UI accepts metrics manually, can import a `haopaper-eval` `result.json`, and can compare two variants side by side.
Promoted `theory_prompt` and `simulation_code` variants are used by new theory
and simulation-code tasks; the record stores the policy id. Promoted `context_compaction` supports `{"budget_tokens": N}` or `{"ratio": 0.3}.
Promoted `route_policy` prepends a `ModelRoute` to settings. Promoted
`tool_policy` can disable named tools such as `browser`. Automatic invocation of `haopaper-eval` and a
strict baseline-diff gate are the next step; until then policy promotion is a
human-reviewed bookkeeping action, not an automated RSI loop.
