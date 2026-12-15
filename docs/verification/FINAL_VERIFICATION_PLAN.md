# Final native verification plan

Source baseline: [54cb7fd](https://github.com/RodolfoPR92/chronos-runtime-governor/commit/54cb7fd50e1737f9371918fc15e7bfc65c166381). Draft PR #1 only. Keep the authority application-neutral, preserve all existing ceilings and auth boundaries, and never replay unknown outcomes. Use disposable fixtures and dedicated units, not a live authority.

1. Lock the runner to the exact PR head and assert the repository compiler pin. Capture OS/toolchain/lock hashes.
2. Run ordinary debug and release tests, lint, formatting, frontend build, browser scheduler regressions and optimized examples.
3. On delegated Linux, rerun existing strict/legacy v1 + v2 checks and supervised restart. Verify worker death during real contention, then actual CLI cancellation/rejection/retry.
4. On the same dedicated runner, run strict actual-CLI workloads at 5, 30, 120 and 600 seconds, stopping escalation on failure. Save counts and measurement distributions.
5. Exercise native desktop startup, active close, deadline/retry and restart with a real display. Test real filesystem capacity without writing to the host root.
6. Review authorization, custody, accounting and CI defensively; track untested assumptions separately from established bugs.
7. Re-run on the final source SHA before any rollout recommendation.

Historical milestone and release docs remain evidence about their named revisions. The newer description in Step 3 and current source supersede older statements in the system map about absence of desktop shutdown and the service. The current strict worker also polls cumulative group CPU, which is different from a hard kernel total CPU cap.

- [Execution matrix](TEST_EXECUTION_MATRIX.md)
- [Strict soak](STRICT_SERVICE_SOAK_RESULTS.md)
- [Fault verification](FAILURE_INJECTION_RESULTS.md)
- [Native desktop](NATIVE_DESKTOP_VERIFICATION.md)
- [Defensive review](SECURITY_REVIEW.md)
- [Corrections and regressions](REGRESSION_AND_CORRECTIONS.md)
- [Acceptance report](FINAL_ACCEPTANCE_REPORT.md)
