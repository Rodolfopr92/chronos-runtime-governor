# Execution matrix

Start: `54cb7fd50e1737f9371918fc15e7bfc65c166381`. VM: Linux 6.18.64 x86_64, Rust/Cargo 1.100.1 and Node 24.24.0. The matrix distinguishes the start-revision tests from new fixtures tested locally during this change. Runner artifacts and SHA comparisons must match the actual checked-out PR head. Dates and earlier evidence are not substitutes for that comparison.

| ID | Status | Command or runner step | Observation / scope |
| --- | --- | --- | --- |
| BASE-CORE | PASS | `cargo test --locked [--release] -p chronos-core -p chronos-client` | 51 distinct tests passed under both profiles; about 25 s debug and 69 s release including initial build. |
| BASE-CRAFT | PASS | `cargo test --locked [--release] --manifest-path integrations/craft/Cargo.toml` | 22 distinct tests under both profiles; about 25 s and 70 s including builds; ignored strict tests do not count. |
| BASE-LINT | PASS | `cargo fmt --all --check`; Craft fmt; locked core/SDK and Craft Clippy with `-D warnings` | No diagnostics; roughly 7 s per Clippy suite after tests. |
| BASE-WEB | PASS | `npm ci && npm test && npm run build`; `python3 scripts/check_demo_inline_js.py`; `python3 scripts/validate_repository.py` | Four observer and three static JS tests; frontend build about 2.2 s. No native GUI implied. |
| BASE-LOCK | PASS | `bash scripts/verify_rust_pin.sh`; `cargo tree --locked -p chronos-client`; `git diff --exit-code -- Cargo.lock integrations/craft/Cargo.lock package-lock.json` | Compiler and local dependencies verified; committed lockfiles unchanged. |
| BASE-RELEASE | PASS | `cargo build --locked --release --manifest-path integrations/craft/Cargo.toml --examples --bins`; `python3 scripts/benchmark_craft.py release` with explicit GNU time | Five optimized example inputs; expected reservation recovery. Trusted examples, not a strict service. |
| VM-CGROUP | BLOCKED | `stat -f -c %T /sys/fs/cgroup`; `systemctl is-system-running` | No cgroup mount; systemd offline. No delegated execution here. |
| VM-GUI | BLOCKED | `pkg-config --modversion gtk+-3.0 webkit2gtk-4.1`; `command -v Xvfb` | Native development libraries and Xvfb missing. |
| FS-SQLITE | PASS | `CARGO_NET_OFFLINE=true unshare --user --map-root-user --mount --propagation private bash scripts/run_sqlite_enospc.sh` | Actual private tmpfs: errno 28 and SQLite DiskFull; both metric tables unchanged until one explicit retry. 32 ms in the test body. |
| FS-OTHER | BLOCKED | Remaining storage surfaces; exact setup TBD | No stage-specific ENOSPC coverage for daemon upload/input/output; checkpoint after recovery only. |
| RLIMIT | PASS | `python3 scripts/test_process_limits.py` | Actual denied address-space allocation and CPU-limited child termination with watchdog. Not a cgroup test. |
| STRICT-LEGACY | IMPLEMENTED, NOT EXECUTED | `CHRONOS CI / craft-sandbox` existing delegated suite | Existing strict v1/v2 regression, kernel accounting and supervised restart; historical parent evidence only until new CI completes. |
| STRICT-PEER-CRASH | IMPLEMENTED, NOT EXECUTED | Dedicated unit runs `scripts/test_strict_worker_recovery.py` | Both role orders. Deterministic trusted fixture launcher, real peer inside strict service. |
| STRICT-CLI-SOAK | IMPLEMENTED, NOT EXECUTED | `Craft upstream CLI pilots`, progressive strict step | Four tiers; no current strict numerical claim. |
| STRICT-CLI-CANCEL | IMPLEMENTED, NOT EXECUTED | Dedicated unit runs the same recovery script with `--pilots GRID MAIL` | Active cancel, Busy rejection, no duplicate admission and explicit successful retry. |
| CLI-OTHER | PARTIAL | Core/SDK wire tests and existing historical strict run | Pre-upload/waiting/after-admission-before-execution cancellation, completion races, reconnect, lost terminal and disconnect not all verified through actual upstream processes. No automatic replay. |
| CGROUP-KERNEL | IMPLEMENTED, NOT EXECUTED | `CHRONOS CI / craft-sandbox`, delegated kernel suite | Small disposable groups check OOM accounting, CPU bandwidth throttling, task-limit rejection, and teardown. |
| STRICT-LIMITS | PARTIAL | Existing policy/descendant suite plus local process-limit test | Actual cgroup memory, bandwidth, task count and group cumulative CPU exhaustion/overshoot unverified on this revision. |
| GUI-ACTIVE | IMPLEMENTED, NOT EXECUTED | `xvfb-run -a python3 scripts/smoke_native_workloads.py` after explicit fixture build | Real X11 tests wired; no current execution. |
| GUI-MONITOR | BLOCKED | Requires live authority and native display integration | Lifecycle harness does not establish panel stale/rotation semantics. |
| REVIEW | PASS | Independent defensive source review of `54cb7fd` | Code and configuration findings only; not exploitation evidence or external certification. |

## Exact-head baseline carried into advanced R&D

Commit `2582be950ed62a62da9264cb58723842b0152beb`, Rust 1.100.1: [native CI](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49439384990) and [pinned upstream strict CLI pilots](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49439383087) passed. GitHub reports artifact [16833862422](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49439383087/artifacts/16833862422) with SHA-256 `dfa784a10791dcdace590a2965116a7797f4834fd830b37afed09389f17a2c81`. The historical ZIP can be checked with `python3 scripts/reconcile_chronos_baseline.py ARCHIVE.zip`: fail closed on a digest mismatch and reconcile per-job, admission, completion and worker cleanup counts. These workflows do not apply to subsequent commits.

The earlier real-X11 startup flake on `4395ef6` remains part of the record: [initial job](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49429151486/job/152149414707) timed out before a visible window; the [same-SHA rerun](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49429151486/job/152151930086) passed. Cause not established. Keep live native monitor, strict production-profile failure attribution, storage surfaces, saturation and human review as separate gates.

The downloaded ZIP independently matched the digest. The committed [compact reconciliation](baseline-2582be9.json) confirms 41 / 244 / 982 / 4,914 completions (6,181 total), reconciled with admissions, authority completions and worker teardown observations, plus both lost-response trials. The raw jobs are intentionally anonymous; uniqueness was asserted by the original soak harness before emitting sanitized samples. No sustained queue was observed. The 600s trial's CLI end-to-end p95 was 128.636 ms GridCraft / 128.455 ms MailCraft. These are not admission-wait percentiles or production SLOs.
