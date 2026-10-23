# Performance baseline

Measured on the development Linux container, debug build, 2026-10-24.

| Scenario | Result |
| --- | --- |
| 101 branches + 1000 records: tree query + snapshot + export | 14 ms |
| 101 branches returned | 101 |
| snapshot record page | 100 |
| exported archive records | 1000 |

The regression test is `crates/storage/tests/performance.rs`; it fails if the
combined tree/snapshot/export path exceeds 10 seconds. This is intentionally a
loose guard against pathological regressions, not a benchmark of model calls.

Not measured yet: Windows cold start, installer size, idle memory, real
WebView2 rendering, remote simulation throughput.
