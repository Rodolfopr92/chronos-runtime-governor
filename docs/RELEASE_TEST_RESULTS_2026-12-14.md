# VM release test results, 14 December 2026

Starting PR head: `550c36e4747eb970b88025487d55570515f0a6b5`. Tests ran on x86_64 Linux with Rust 1.100.1 and Node.js 24.24.0. See [the release test plan](RELEASE_TEST_PLAN.md) for reproduction and remaining acceptance gates.

## Confirmed and fixed

- **Static demo scheduler:** the baseline accepted 39 waiters after 40 HEAVY submissions, did not promote the oldest waiter immediately after cancellation, and retained completed jobs without a bound. The fix enforces eight waiting jobs per class, a 15-second queue deadline, FIFO promotion, cancellation timer cleanup, and 12 retained terminal rows. Active jobs remain visible; the browser remains a simulation. Three tests fail against the baseline and pass with this change; `npm test` now runs them.
- **Rust floor and build reproducibility:** the previous 1.80 workspace claim did not hold with the locked core or desktop dependencies. Use exact Rust 1.100.1 by default. The separately verified Linux minimums for the parent lockfiles were SDK 1.80, core 1.85, desktop 1.88, and Craft 1.95. Those are component floors, not new requirements to upgrade the source language, and were not re-run for all platforms. Neither lockfile changed.
- **Benchmark portability:** the VM did not install GNU time at `/usr/bin/time`. The benchmark now resolves it on PATH or accepts `CHRONOS_TIME_BIN` with a clear message when unavailable. Verified both the missing-tool diagnostic and a complete benchmark using an extracted GNU time binary.
- **No production Rust scheduler change:** the new core, worker, and storage coverage passed without a native scheduler rewrite. The GUI and strict sandbox were not modified.

## Local verification

**80 unique automated tests passed in the standard VM suites:** 51 core/SDK (also passed in release mode), 22 Craft, and seven JavaScript (four desktop observer tests and three static demo scheduler tests). The opt-in worker-process soak passed separately. Two strict/kernel-dependent Craft tests were skipped; the default suite also skips the opt-in soak. Clippy, formatting, the frontend build, and repository validation passed.

- The fairness fixture gave one app a 95 MiB estimated reservation; a second app requested 10 MiB and queued. A 1 MiB fail-fast request could otherwise fit into the spare slot and budget but was rejected behind the queued peer. Both app orderings were exercised with 24 samples each. The observed p95 was below 1 ms idle and 25 ms for MailCraft under GridCraft pressure / 27 ms in reverse, with no timeouts. These fixture observations are not production latency guarantees.
- With one trusted-worker slot, an isolated fixture child stopped itself while a MIME profile waited. The failed CSV had one terminal failure, the queued real MIME worker returned the expected output, and the workspace returned to one slot and 144 MiB available. Existing wall-deadline/cancellation tests cover a single trusted process, not a cgroup.
- A rejected invalid UTF-8 CSV was followed by a valid 30,000-record CSV and the known MIME attachment fixture; both returned expected profiles. A failed SQLite metric write rolled back both rows and retrying after removal of the test fault wrote exactly one pair.
- The earlier 600-second in-process test registered 79,638 jobs, completed 74,951, and cancelled 4,687 after registration, with exactly one terminal state per registered job. That historical workload measured 5.0 MiB peak process RSS. The separate 30-second trusted worker-process burst probe completed 2,241 jobs (1,119 CSV, 1,122 MIME), with zero admission timeouts and full recovery of the slot and reservations. Submission/admission p95 was 15.0 ms for CSV and 34.4 ms for MIME. It did not measure process-tree memory and is not comparable to the earlier RSS measurement.

## Optimized parser examples

The locked release examples and Craft binaries built. Both sample CSV/MIME profiles returned the expected values and restored all reservations. Three runs per synthetic case; wall time includes process startup and is noisy on a shared VM. Peak RSS is for the parser-example process, not the strict service or whole worker tree.

| Fixture | Median wall time | Highest peak RSS |
| --- | ---: | ---: |
| Small CSV | 3.55 ms | 1,832 KiB |
| 100,000-record CSV | 21.45 ms | 4,260 KiB |
| CSV with a 7 MiB field | 51.64 ms | 16,276 KiB |
| Small MIME | 3.87 ms | 1,952 KiB |
| MIME with a 4 MiB decoded attachment | 33.17 ms | 11,688 KiB |

## External gates

No delegated cgroup v2 mount or running systemd was available in this VM. The two kernel-dependent tests stay explicitly skipped here. The current VM also lacks native Tauri GTK/WebKit development files and a usable display/browser binary. Treat exact-revision native GUI, strict resource enforcement, supervised restart, strict real-CLI cancel/retry, and filesystem-full behavior as unverified here; do not infer a pass from trusted-worker or simulated coverage. A separate strict Linux run remains necessary before broad rollout.
