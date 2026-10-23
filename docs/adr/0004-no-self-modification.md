# ADR-004: No production code self-modification

- Status: accepted
- Date: 2026-10-24

RSI is restricted to inference-time artifacts: prompts, skills, route/context
policies and simulation source code. The production Rust orchestrator, schema,
migrations and security boundaries are never edited by a model at runtime.

Policy variants are drafted, evaluated, human-approved, promoted and rollbackable;
they are not compiled into the binary automatically.
