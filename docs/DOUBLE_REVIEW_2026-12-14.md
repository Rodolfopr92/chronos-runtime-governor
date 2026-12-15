# Chronos two-pass retrospective and regression review

Date: 2026-12-14. Original base a99d7eff, incoming head 9de9672 (70 commits ahead of main), review code head 569e30b (78 commits ahead). Scope: original core/desktop and all major implementation rounds on PR #1; source comparison, prior evidence recheck, then adversarial re-review of invariants. This is not a line-by-line replay/build of every intermediate commit. Main, licensing, dependencies and application schema unchanged.

## Pass 1: retrospective across development rounds

| Revision / evidence | What was rechecked | Result |
| --- | --- | --- |
| Original main a99d7eff | Governor, sampler, health, desktop interfaces; public API and diagnostic semantics | Original history eviction, unbounded demo admission, detached blocking tasks, excessive diagnostics and sampler lifecycle defects previously corrected; additional original defects below. |
| Initial workspace foundation, run 5 | Live retention, cooperative jobs, memory estimates | Architecture survives; later ownership corrections supersede original async wrapper. |
| Craft introduction, run 19 | CSV/MIME bounded readers, pinned dependencies, shared admission and examples | Previous full CI success; no new adapters added. Limits are logical, not sandbox guarantees. |
| Atomic ledger/shared authority, runs 22/27/30/33 | Registration, event ordering, idempotence, shared slot/memory state, lockfile and benchmarks | Retained. Single ledger lock; terminal-only pruning; shared admission within one Governor. Run 33 full green. |
| Original stabilization, runs 39/41/45/47 | Sampler/health/IPC/UI/browser simulation | Run 47 full green. Some residual stale-data and SQLite issues below. |
| Blocking ownership and shutdown, runs 52/57 | Worker-owned permit, cross-runtime shutdown test, queue deadlines, closure/promotion synchronization | Run 57 exact incoming head 9de9672 now confirmed all four jobs green. No desktop exit/drain policy or OS isolation. |

Incoming [CI run 57](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49400262023) verified core-fast, full Linux desktop Rust, frontend, Craft integration including optimized builds and synthetic benchmark harness. Prior documentation snapshots saying that run was pending were correct at their time; this report supersedes the status, not their historical evidence. Root resolved Tokio 1.53.1, tokio-util 0.7.19, sysinfo 0.33.1, rusqlite 0.32.1, Tauri 2.11.5; rustc 1.100.1 Linux runner. No Rust 1.80 proof.

## Pass 2: try to invalidate earlier assurances

| Finding | Origin / effect | Correction and test |
| --- | --- | --- |
| Missing SQLite database could be recreated by inspection | Original Connection::open defaults include CREATE, so a lost DB can become an empty healthy-looking DB | Only initialize_demo uses CREATE; all other operations open existing DB. Failed fresh scan invalidates cache; test removes DB and checks fresh/cached/benchmark errors without recreation. 7354afd, 140fa0f. |
| SQLite prefix filter was too broad | Original LIKE 'sqlite_%' interprets underscore as wildcard, excluding valid sqliteExample table | lower(name) NOT GLOB 'sqlite_*'; regression creates sqliteExample and verifies both counts. |
| WAL path converted OS path to display string | Original lossy path conversion on non-UTF-8 Unix paths, metadata errors silently became 0 | Append suffix to OsString; only missing optional WAL counts as zero; regular-file/other errors propagate. Unix regression. |
| Unexpected sampler worker termination looked like successful cached data | Introduced by previous persistent sampler/cache correction | Closed watch channel with no explicit stop returns error; explicitly stopped sampler may return historical reading. Test injects sender loss after valid sample. 2c08de1. |
| Sampler startup depends on ambient Tokio context | Original and prior revision call spawn from synchronous Tauri setup; a host thread without entered runtime can panic | start_on(&Handle, ...) uses host-provided runtime, preserving start for async callers. Tauri 2.11.5 RuntimeHandle::inner exposes Tokio Handle; synchronous-host test added. 6dfe256, a55c97a. GUI startup still untested. |
| Independent telemetry requests were joined | Previous single-flight refactor used Promise.allSettled; one stalled sampler call blocks job updates | Separate governor and system flights, independent errors, sample timestamp. d5abd71. No new DOM test yet; frontend build and existing behavior tests are not proof of stalled IPC handling. |
| Active jobs hidden after row 12 | Previous active-first sorting did not eliminate fixed 12-row truncation | All active rows accessible; terminal history fills remaining space up to 12. d5abd71. GUI interaction still untested. |
| Unbounded metadata in real-job APIs | Demo labels capped but cooperative/legacy real labels not; configurable retained count unlimited; errors could be huge | 256-byte labels on all admitted jobs, retained history <=10,000, stored error prefix <=4096 UTF-8 bytes. Tests reject oversized input and history; check UTF-8 prefix. 8cf1235. The cap is policy, not measured RSS. |
| A truncation fix can retain the allocation it meant to bound | New review initially used String::truncate, which changes length without necessarily shrinking capacity | Copy bounded UTF-8 prefix into new String, dropping old message. 569e30b. Caller-facing error remains original, and transient error construction is not bounded. |

## Rechecked invariants and unresolved conditions

- Actual blocking closure owns class permit and registration guard across runtime teardown. Shutdown counts owners, not terminal records; queued promotion checks closing under ledger lock. No new change to this code in the present round except metadata bounds.
- Event sequence and terminal-before-permit semantics retained. Snapshots can show transient mismatch between raw semaphore availability and ledger. Guard completion and task destructor ordering across panic/cancellation deserve further stress testing.
- All WorkspaceRuntime instances tied to one Governor share live admission state. Independent Governors/processes, detached descendants, returned values and allocator caches remain outside estimated budget. Queue timeout is not execution timeout; zero-duration policy deserves dedicated ready/contended tests. Tokio semaphore poll-arrival order is not strict submission FIFO.
- Storage is serialized within HealthService clones, not across independent constructors/processes. Existing DB uses read-write without CREATE, not read-only mode. Cached data may remain valid for its TTL after an external deletion until fresh scan detects it. Startup is explicitly allowed to initialize demo storage. No claim of filesystem sandboxing, external transactional consistency, or SQLite query deadlines.
- Sampler closure detection is not a watchdog for hung OS calls. Timestamp enables age inspection; no automatic freshness SLA or forced stop. UI separate flights stop unrelated requests from being blocked, but a permanently pending IPC remains pending. Tauri exit policy remains unimplemented.
- Browser simulation remains synthetic and does not govern actual native work. Browser wall clock timing and suspended tabs may differ from native deadlines; queue deadline promotion under delayed timers remains a follow-up. DOM-level tests for independent polling and all active rows are outstanding.
- CSV/MIME logical input bounds and metadata-only results remain; upstream parser can still consume CPU/memory before cancellation checkpoint. Neither a format sniff nor a MIME attachment hint is trust/validation. No new parser or dependency.
- Root CI still uses stable rather than verified MSRV. Cross-platform, process enforcement, GUI launch/exit, load/soak, adversarial parser tests and security review remain open.

## Verification and independent review

New tests: missing database/cache invalidation, sqliteExample counting, Unix path suffix, unexpected sampler worker loss, synchronous host startup, bounded job metadata (6 added core tests). Previous 29 core tests retained. CI run 58/61/63 stopped at rustfmt (SQL string layout), corrected in 140fa0f; no compilation claim for those failed Rust jobs. Latest review run [65](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49401317684) at 569e30b must be checked for actual status; documentation commits may subsequently change head.

Official exact API: https://docs.rs/tauri/2.11.5/tauri/async_runtime/enum.RuntimeHandle.html ; Tokio runtime handle from locked dependency 1.53.1. Verify against actual versions.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked -p chronos-core --test lifecycle
cargo test --locked --manifest-path integrations/craft/Cargo.toml
npm test
npm run build
```

Next independent agent should read this report alongside RUNTIME_SYSTEM_MAP.md, CORE_STABILIZATION.md and WORKSPACE_REVIEW.md; preserve other agents' work; record head SHA, lockfile and toolchain; challenge every new invariant with targeted reproducer. Do not certify latest head based on older run or infer GUI startup from a successful Rust compile. Do not merge until full CI and appropriate local native smoke tests.

### Verified follow-up

[Run 64](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49401284144) at 140fa0f: core-fast passed all 35 Rust tests, Craft job passed 9 tests, examples and both measurement profiles, frontend passed. [Run 65 core-fast](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49401317684/job/152051613242) at 569e30b: formatting, locked Clippy, all 35 Rust tests (21 unit, 4 lifecycle, 10 workspace) and native example passed, including all six new tests. Frontend job passed. Full desktop and optimized Craft checks of 569e30b still pending at this observation. Earlier complete run 57 is the known-good full baseline. No native GUI execution claimed.
