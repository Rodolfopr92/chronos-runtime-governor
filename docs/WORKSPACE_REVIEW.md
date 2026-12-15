# Chronos workspace foundation: review of rounds 1 and 2
14 December 2026. Scope: base main a99d7eff and initial workspace head d37e78a. This is a source review and CI-based validation, not a security certification.

## Verified baseline
[CI run 19](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49395267439) passed the full desktop Rust and frontend gates plus 9 Craft integration tests (13 Chronos Rust tests).
[CI run 22](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49396289646) core-fast passed formatting, locked Clippy, 16 core tests and the native example. Its Craft job compiled and ran 9 tests and both examples: CSV 83 bytes, 3 records, max 3 fields; EML 384 bytes, 2 leaves, one attachment candidate, 8 decoded attachment bytes. Both returned all 8 slots and 512 estimated MiB.
The actual runner supplies rustc and Cargo; the authoring container cannot resolve GitHub and lacks Rust. The integration Cargo.lock was captured from the successful runner's generated file and committed. CI now requires --locked, including release examples and the synthetic benchmark harness. Latest commits require their own run; earlier passes are not proof of later code.

## Findings and remediation
| Severity | Finding | Action |
| --- | --- | --- |
| High | Original history retention could evict running/queued jobs. | Prior round fixed terminal-only pruning; preserved. |
| High | Owned submission returned an ID before its cancellation record existed. | Synchronous registration under ledger lock before returning; regression test. |
| High | Dropping legacy run_guarded could strand a live job. | Drop guard finalizes active entries; regression test. Detached child work is still outside legacy contract. |
| High | Independent WorkspaceRuntime instances on one Governor could each allocate a full memory budget. | Shared weak admission registry and atomic reservation state; conflicting live policies rejected; regression test. |
| High | Dropping async wrappers around blocking work could release reservation early. | Workspace blocking closure itself owns reservation; cancellation is cooperative. Runtime shutdown still requires explicit drain; a class permit may be released before detached blocking work exits during runtime teardown. |
| Medium | Separate ledger, counter and event locks allowed incoherent transitions/event ordering. | One short synchronous ledger critical section; event sequence allocation and send serialized, terminal transition idempotent. Semaphore availability remains observational. |
| Medium | Separate slot/memory semaphores exposed partial reservation snapshots. | Atomic slot + memory transaction and RAII release; no new external dependencies. |
| Medium | Queue cancellation needed proof that task is never entered and budget is restored. | Regression test. |
| Medium | Pinned git SHA alone did not lock transitive dependencies. | Cargo-generated lockfile committed; locked CI. Dependency audit/notice inventory not yet done. |
| Medium | CSV/MIME memory budgets were guesses. | Added debug/release process-RSS and wall-time harness, five synthetic cases, 3 runs each; no hard enforcement. |
| High (open) | Desktop demo IPC and raw Governor APIs still allow unbounded active jobs and bypass workspace memory estimates; invalid pool configuration can panic. | Add bounded typed admission across public service commands; keep showcase simulation explicit. |
| High (open) | Desktop polls integrity_check, COUNT(*) and recursive vault scan every 750ms; overlapping requests and maintenance are possible. | Separate cheap cached telemetry from expensive on-demand/slow diagnostics, serialize maintenance and bound scans. |
| Medium (open) | SystemSampler owns a self-clone in an endless task, builds a System per sample, initially scans all processes; no stop handle. | Explicit sampler lifecycle and persistent targeted refresh; validate CPU delta accuracy, avoid missed-tick bursts. |
| Medium (open) | Legacy tests use fixed sleeps, no fuzz/stress/loom runs; synchronous ledger scans O(active + retained). | Deterministic clocks/barriers, bounded active ledger, load test and latency baseline. |
| High (open) | In-process parser can monopolize CPU or allocate beyond estimates. Input size, UTF-8 and MIME structural limits do not guarantee safety, authenticity, valid syntax, or file integrity. | Separate worker processes with actual OS memory/CPU/time constraints, sanitized typed results, process-tree reaping; no arbitrary commands. |
| High (open) | Independent processes and browser frames do not share a Governor; returned large results/cache allocations are outside reservation lifetime. | Native service authority with authenticated protocol and output quotas; browser scheduler separate; no global claims. |
| Medium (open) | Repository license is Portfolio Showcase, not a permissive open-source license. | Owner decision on internal/public distribution; preserve third-party notices and review transitive licenses. No license change. |

## Ecosystem source contracts and implications
- [craft-host Jobs](https://github.com/storytold/craft-libs/blob/main/crates/host/src/services.rs): spawn(name, Box<dyn FnOnce() + Send>) returns no admission result; ThreadJobs spawns a thread per task; InlineJobs is synchronous. Do not wrap every callback in fail-fast Chronos admission: a dropped closure can lose work and has no standardized retry result.
- [craft-host JobQueue](https://github.com/storytold/craft-libs/blob/main/crates/host/src/queue.rs): priority, replacement by key, own Cancel, lane scheduling, synchronous shutdown with timeout. A lane submits its next run from inside the current lane. Do not block a UI or worker waiting for a permit while holding another. Keep editor priorities/cancellation local; use explicit finite native operations at the integration boundary first.
- [craft-cloud-ui CloudBackend](https://github.com/storytold/craft-libs/blob/main/crates/cloud-ui/src/cloud/backend.rs): submit(Job, Post) returns immediately; results delivered as events. A future backend should return a typed failure on rejection and reconcile cancellation/timeout; never hold a permit while waiting for interactive login.
- [craft-sniff](https://github.com/storytold/craft-libs/blob/main/crates/sniff/src/lib.rs) detects leading signatures, not validity. It cannot reliably identify plain text or all ZIP-based office formats. Route by authorized type plus bounded format probes; never trust extension or sender media type alone.
- [craft-docx](https://github.com/storytold/craft-libs/blob/main/crates/docx/src/lib.rs) has package_title with bounded metadata inflation, a useful next isolated metadata worker. Full read brings a larger dependency graph and memory surface.
- [Astra Studio](https://github.com/Rodolfopr92/astra-studio) already owns editorial approval and publishing. Do not move revision ownership or publication authority into Chronos. MailCraft/Stalwart own communications transport; Astra Drive owns file ACL/versioning; agent tools must call scoped operations rather than launch commands.

## Architecture decision
Keep Chronos a native execution control plane. Future structure: minimal scheduler + admission + lifecycle contract, platform diagnostics optional, typed adapter crates, isolated worker host, authenticated local transport, separate browser host policy. Do not merge Craft's editor engines or duplicate its internal scheduler. The current separate Cargo workspace protects the declared older Chronos toolchain floor, but Rust 1.80 compatibility itself has not been demonstrated by CI (stable was used). No WASM target or live editor integration tested.

## Reproduction
    cargo test --locked -p chronos-core
    cargo clippy --locked -p chronos-core --all-targets -- -D warnings
    cargo test --locked --manifest-path integrations/craft/Cargo.toml
    cargo build --locked --release --manifest-path integrations/craft/Cargo.toml --examples
    python3 scripts/benchmark_craft.py release

The benchmark includes process startup and records maximum process RSS (KiB), not per-job heap or an enforced limit. Synthetic fixtures are not representative of all inputs. Test actual large customer-like documents only with permission, isolated workers, and separately calibrated hardware. No merge or deployment authorized by this review.
