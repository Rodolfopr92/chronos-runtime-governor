# Correctness invariants
Existing evidence is a test witness, not a proof. Newly added regressions are marked **new**.

| Invariant / owner | Enforcement and evidence | Residual check |
|---|---|---|
| 1. No double release; workspace | Scoped reservation Drop, independent grant/registration tracking. Existing release suites; **new** failed-submission rollback. | Formal interleavings and panic paths. |
| 2–3. Available capacity within [0, configured]; workspace/governor | Admission checks and locked counters; existing FIFO, budget and release suites, **new** active-cap and no-runtime cases. | Wider property traces and overflow. |
| 4. At most one terminal; governor and SDK | Terminal transition plus finished flag, existing lifecycle/parser tests and actual CLI. | Exhaustive cross-process races not proven. |
| 5. No improper FIFO bypass; workspace/browser | Ticket-head check; existing mixed Office/strict FIFO and browser tests. | Heterogeneous large-N scheduling, separate from policy correctness. |
| 6. Expired requests cannot promote; workspace/browser | Monotonic deadline check, **new** browser exact-boundary/delayed callbacks; mutations killed. | Host suspend/resume policy and browser scheduling throttling. |
| 7. Cancellation cannot reclaim live work; governor/isolated | Worker-owned lease and drain, existing supervised and blocking tests. **New** incomplete-drain lock witness. | New exact strict execution reachability. |
| 8. Unknown outcome never auto-replayed; SDK | Submit/terminal unknown classification, actual lost-response fixture at baseline, SDK unit tests. | Additional terminal transport cutpoints. |
| 9. No overlapping incompatible owners; authority/cgroup | Retained singleton through runtime drop, **new** incomplete-drain regression plus hosted pathname check; startup cgroup recovery. | Cross-process supervisor replacement during stubborn descendants. |
| 10. Unsupported required policies fail closed; policy/cgroup | Portable validations plus **new** representability check before mutation. | Kernel-backed edge profile, future backend-specific validation. |
| 11. Missing required accounting is not success; isolated | Required strict reads; earlier fault and limit fixtures. | Fresh direct unavailable-accounting case. |
| 12. Parsing/result bounds; worker/SDK/Office | Bounded input/output/archive limits and typed parsing tests. | Independent corpus/regression coverage for more supported package shapes. |
| 13. Cleanup failure cannot become success; supervisor | Empty-group confirmation and typed failure; existing strict lifecycle. | Controlled real removal failures and crashed supervisor. |
| 14. Known successful terminal beats cancellation; SDK and authority | Buffered terminal read after cancel write, existing actual CLI + SDK test. | More race interleavings and accepted unobserved cutpoints. |
| 15. Distinguish observed, stale, unavailable and inferred; monitor/sampler | **New** monotonic freshness; failed poll retains old observation and surfaces failure; estimated reservations are not measured memory. | Missing process value still represented as zero (CH-010); native control timing unquantified. |

Closure increment: targeted WM delivery and trace order add witnesses for orderly desktop exit; independent lock contender subprocesses add a singleton witness distinct from supervised strict replacement. Post-admission disconnect accounting distinguishes known authority totals from an unobservable disconnected-client terminal. The seeded admission test checks production API transitions, not exhaustive scheduling.
