# CHRONOS release test plan

**Scope:** the original CHRONOS repository, PR #1 (`astra/workspace-runtime-foundation`), starting from `550c36e4747eb970b88025487d55570515f0a6b5`. Use disposable synthetic files, one shared authority for cross-app tests, and a clean checkout. Do not point this plan at a live service or user data.

There are three distinct execution paths: the static browser simulation, the trusted Linux worker with per-process limits, and the strict native service with delegated cgroups. Passing a test on one does not qualify the others. Tests marked **partial** below are still release gates for the strict service.
The [14 December VM report](RELEASE_TEST_RESULTS_2026-12-14.md) records results for this round.

## Release gates

| Priority | Test | Pass condition | Coverage in this VM round |
| --- | --- | --- | --- |
| P0 | Worker crash and deadline | Exactly one terminal result for the failed job; no retained slot, reservation, or worker; the queued peer completes without restarting the authority. | **Partial.** Trusted Linux worker crash through the actual child process, and existing wall-deadline/cancel tests; strict service worker fault still needs delegated Linux. |
| P0 | Cross-app fairness | Under load, neither app bypasses a queued peer. Report idle/loaded p95 admission wait and timeouts for both directions; agree on a product latency budget before using those results as a release threshold. | **Partial.** Deterministic synthetic GridCraft/MailCraft admission in both directions and a trusted real-worker burst probe. Strict service fairness with real CLI traffic remains open. |
| P0 | OS limits | Confirm actual CPU/memory/task enforcement and process-tree cleanup without taking the other app down. | **Partial.** Existing trusted-worker test observes actual per-process CPU/address-space limits. No delegated cgroups were available here. |
| P0 | Graceful shutdown and authority restart | Closing stops accepting work; active and queued work follow the shutdown contract. After replacement, a new client reconnects and completes; interrupted work is surfaced, not silently replayed. Do not assume queue durability. | **Partial.** Core shutdown and draining exercised. Supervised service crash/restart still needs the delegated systemd host. |
| P0 | Native client outputs | Pinned GridCraft and MailCraft must produce expected CSV/MIME profiles through the same strict service. Cancel one submission through the supported path, retry, and check terminal results and cleanup. | **Partial.** Exact profile checks using the real trusted worker; no fresh strict two-CLI or end-to-end cancel/retry result in this VM. |
| P1 | Admission boundaries and races | Exact memory ceiling accepted; +1 rejected. 32 waiting jobs admitted to the bounded queue; the 33rd is rejected; cancellation/timeout/completion leave one terminal event per registered job and restore all reservations. | **Passed locally.** New boundary coverage plus existing lifecycle and event tests. |
| P1 | Input and recovery | Invalid input fails cleanly, then known-good large CSV and MIME fixtures produce the expected profile. Do not assume strict CSV or MIME validation. | **Passed locally.** Invalid UTF-8 CSV followed by a 30,000-record CSV and MIME with a known attachment. |
| P1 | Storage fault and retry | A failed metric write leaves neither row committed; when the same storage becomes available again, a retry adds exactly one pair. | **Passed locally** for a controlled SQLite write failure; actual filesystem-full test remains open. |
| P1 | Toolchain and compatibility | Build with the exact pinned compiler and unchanged lockfiles. Check each component's compiler floor independently. Run packaged desktop and previous published SDK interoperability if supported. | **Partial.** Pin, SDK/core tests and wire tests; current VM lacks Tauri Linux system prerequisites, and no separate previous SDK binary was tested. |
| P1 | Packaged desktop and static demo | Open/close the installed desktop with active work on a display. Separately verify the static demo's bounds, deadlines, cancellation, and terminal retention. | **Partial.** Static script behavior passed with deterministic timers and stub DOM; no fresh native window close or full-browser rendering test. |
| P2 | Longer workload soak | Run pinned real clients against the strict service across idle and burst intervals; record p95 queues, timeouts, memory after idle, and worker cleanup. | **Partial.** Earlier 600-second trusted/in-process soak plus this round's opt-in trusted child-process workload. Neither substitutes for a strict-service run. |

## Local commands

```sh
rustc -V
cargo fmt --all --check
cargo test --locked -p chronos-core -p chronos-client
cargo test --locked --release -p chronos-core -p chronos-client
cargo clippy --locked -p chronos-core -p chronos-client --all-targets -- -D warnings
cargo test --locked -p chronos-core --test release_admission -- --nocapture
cargo fmt --manifest-path integrations/craft/Cargo.toml --all --check
cargo test --locked --manifest-path integrations/craft/Cargo.toml
cargo clippy --locked --manifest-path integrations/craft/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path integrations/craft/Cargo.toml \
  --test release_recovery mixed_worker_process_burst_soak -- --ignored --nocapture
cargo build --locked --release --manifest-path integrations/craft/Cargo.toml --examples --bins
# Needs GNU time in PATH, or set CHRONOS_TIME_BIN to its absolute path.
python3 scripts/benchmark_craft.py release
npm ci
npm test
npm run build
python3 scripts/check_demo_inline_js.py
python3 scripts/validate_repository.py
```

On a suitable Linux runner follow the existing dedicated-unit procedures in `.github/workflows/ci.yml` and `.github/workflows/craft-pilots.yml`; do not bypass strict setup or substitute a less-isolated path. The previously green [CHRONOS CI run](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49416542246) and [pinned upstream CLI pilot](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49416542322) apply to the parent revision only.

For release-grade measurement, record the commit, lockfiles, compiler, execution path, actual client pins, host constraints, workload, pass/fail counts, latency and whether the test used a real display or cgroups. Report blocked checks separately from failures.

## Final native verification

The [final native verification plan and evidence](verification/FINAL_VERIFICATION_PLAN.md) extend the VM round. Consult its execution matrix before transferring any historical result to a newer revision.
