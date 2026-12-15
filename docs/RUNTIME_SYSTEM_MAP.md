# Chronos runtime system map and independent-review handoff

2026-12-14. Branch: astra/workspace-runtime-foundation, PR #1. Original base a99d7eff, previous full review 6950116, stabilization f63acf3, current code b9c0287. No merge or deployment. This is an implementation map, not a claim of production readiness.

## Current component map

```text
React desktop (App.tsx, api.ts)
  | 750ms governor/system reads; 30s storage reads; explicit actions
  v
Tauri typed IPC (apps/desktop/src-tauri/src/lib.rs)
  | Governor::try_spawn_simulated / submit_blocking / cancel / snapshot
  | one storage command gate, held by worker
  +--> SystemSampler (sampler.rs): reusable sysinfo state, watch, history
  +--> Governor (governor.rs): ledger + counters + cancellation + events
         | try_register_with: active owners <=256, reject closing
         | HEAVY 1 / INGEST 2, queue deadlines from registration
         | acquire: token and admission closure gate promotion
         | RunningPermit: terminal -> class permit -> owner drain count
         +--> async cooperative finite task (no detached children)
         +--> actual spawn_blocking closure (owns RunningPermit)
              +--> HealthService (health.rs): serialized clone state
              |    SQLite + vault, TTL, paired metric transaction
              +--> WorkspaceRuntime (workspace.rs): shared Admission
                   | estimate + slot reservation, per Governor
                   +--> integrations/craft: pinned CSV/MIME bounded readers
BrowserSimulation (api.ts): independent fake scheduler, not native authority
```

The workspace reservation is acquired before Governor registration, not downstream of a running class permit. The above diagram expresses dependency and execution ownership, not strict reservation acquisition order. Craft's internal editor queues, actual browser WASM/GPU, Stalwart/MailCraft, cloud storage ACLs and Astra Studio are not controlled by this implementation.

## State and ownership invariants

- Registration is synchronous under one ledger mutex. ID is usable before returned; cancellation records and queued event exist.
- Active admission counts execution owners, not retained job snapshots. History pruning is terminal-only. Default history 100. Registry count 256; workspace memory/slot budgets are independent additional limits.
- One registration guard is moved into the running permit, and into the blocking closure when appropriate. Terminal transition is idempotent. Drop finalizes state, class permit drops, registration guard decrements outstanding count. No mutex held across await or user code.
- The watch count tracks core execution owners; shutdown does not merely check whether the visible ledger is empty. Closing is permanent for a Governor, shared by its clones. Closing and promotion share the ledger lock. Shutdown requests cancellation, waits for the count to reach zero, and returns false on deadline; it does not kill threads or reopen admission.
- Monotonic queue elapsed starts at registration. Nonzero policy cannot admit after deadline even if a semaphore is immediately ready on first poll. Zero retains immediate-acquisition semantics. Semaphore arrival order is poll order, not a formally guaranteed submission FIFO across runtimes.
- CooperativeJob::wait consumes the handle; dropping it detaches the observer. Legacy run_guarded drops its async future on cancellation. Neither API can account for detached descendants; use submit_blocking for blocking work. A completed committed effect is not retroactively cancelled.
- Async and blocking panics are mapped through JoinError and guard finalization. Panic=abort cannot be recovered this way.
- Native storage gate and workspace estimated reservation live in the closure, not its IPC observer. Actual blocking worker retains class permit and registration guard if its async runtime shuts down. A queued closure's captured reservation can be dropped immediately after the core owner on failure; drain is a core execution-owner guarantee, not an atomic snapshot of every adapter allocation.
- Event sequence allocated under ledger lock; event publication precedes class release. Raw semaphore availability is observational and can briefly lag terminal state. Clients reconcile with snapshots; broadcast lag is not lossless replay.

## Files and changes by round

| Round | Main source / correction |
| --- | --- |
| Initial | governor.rs: terminal-only retention, cooperative jobs; workspace.rs: admission, blocking adapters; tests/workspace.rs |
| Craft | integrations/craft: pinned real CSV/MIME parsers, bounded input, examples, fixtures; isolated Cargo workspace, actual generated lockfile; scripts/benchmark_craft.py |
| Review | governor.rs: single ledger, synchronous ID, RAII cleanup, monotonic events; workspace.rs: shared admission, atomic memory + slots, blocking reservation ownership |
| Original stabilization | sampler.rs: persistent targeted sysinfo, shared first reading and stop; health.rs: cache/serialize/transaction/checkpoint status/traversal cap; native IPC and App.tsx: single flight, slow scans, guarded maintenance; api.ts: simulated queue/timeout/history/benchmark identity |
| Current | d5a7a40 worker-owned class/lifetime + shutdown, 85af21b / bd0996c route consumers, 31eb49b lifecycle regressions, 542e99e close/promotion race, a204051 formatting, f46ea7e native diagnostic job, d355ca9 contract, b9c0287 formatting |

See CORE_STABILIZATION.md, WORKSPACE_REVIEW.md, WORKSPACE_RUNTIME.md and WORKSPACE_ECOSYSTEM.md for earlier evidence. Do not treat older pending status as current.

## Independent agent test plan

1. Fetch PR #1 exact head; preserve other agents' uncommitted work. Record rustc -Vv, cargo -V, OS, Cargo.lock SHA, target triple. Root lock observed: Tokio 1.53.1, tokio-util 0.7.19, sysinfo 0.33.1, rusqlite 0.32.1, Tauri 2.11.5. CI stable rustc 1.100.1. Declared Rust 1.80 not verified.
2. Run formatting, locked Clippy and tests for root and isolated Craft, plus npm test/build. Check actual workflow job logs and exit statuses, not merely PR status. Do not replace a failed test with a weaker assertion.
3. Read tests/lifecycle.rs. Run cross-runtime teardown, shutdown rejection, registration-time deadline, blocking panic. Re-run 100 times with bounded harness and varied Tokio worker counts. Test shutdown concurrent with registration and promotion; no new running event after closure for previously queued jobs. Check both class capacity and ledger, plus workspace reservation after handles complete.
4. Inspect cancellation before first poll, between acquire and worker launch, during blocking work, after side effects, panic, observer drop and runtime destruction. Confirm no deadlock with watch sender/receiver and ledger locks. Test zero timeout with ready and contended semaphore. Use explicit barriers where possible; registration-delay test intentionally blocks current-thread runtime.
5. Test healthy/unhealthy storage with larger SQLite and nested vault fixtures; check exact count, transactional rollback, busy WAL, concurrent read/maintenance. Check health gate across IPC disconnect. Verify periodic diagnostics use INGEST and may wait or time out under contention; writes use HEAVY. Confirm UI shows errors and no stale success.
6. Test sampler CPU delta accuracy on Linux, Windows, macOS; repeated startup/stop, no first-sample stampede. Verify GUI window close behavior separately: Governor::shutdown exists but Tauri exit is not wired to a drain policy. Do not claim application-level graceful shutdown.
7. Recheck Craft CSV/MIME budgets and sample outputs; no new dependency introduced in this round. Run debug/release baseline, concurrent realistic inputs and hostile cases in isolation. RSS is whole process, not per-job limit. No benchmark here proves hard enforcement.
8. Audit public configuration bounds, retention size, error/label size, fairness, cancellation of externally spawned children, real OS worker isolation, process-tree reaping, authorization and output quotas before exposing remote API.
9. Run live GUI smoke and Windows/macOS packaging separately. Run rust 1.80 MSRV probe rather than infer from manifest; if deps fail, record actual minimum and discuss raising declared floor.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked -p chronos-core --test lifecycle
cargo test --locked --manifest-path integrations/craft/Cargo.toml
cargo build --locked --release --manifest-path integrations/craft/Cargo.toml --examples
python3 scripts/benchmark_craft.py release
npm test
npm run build
```

## Remaining boundaries

No hard RSS/CPU enforcement or external process host. Blocking code may ignore cancellation forever; shutdown deadline reports false. A runtime may still drop arbitrary user-spawned child tasks outside the API contract. No desktop exit/drain orchestration, service protocol, browser authority, full editor integration, production storage soak, or security certification. Core tests execute on GitHub Linux; no GUI or other OS test implied. License and external libraries unchanged. All code is on draft branch. See latest PR CI for final revision rather than assuming earlier passes cover later changes.

## Advanced R&D follow-up

See [research program](research/RESEARCH_PROGRAM.md), [architectural decisions](research/ARCHITECTURAL_DECISIONS.md) and [the reconciled 2582be9 evidence](verification/baseline-2582be9.json). Earlier outcomes above are historical. No change to the application-neutral authority contract or production scheduler.
