# Next three critical milestones — Craft-wide Chronos

2026-12-14. Planning checkpoint, not implementation or certification. Chronos is a reusable, application-neutral execution authority; Astra is one consumer. Preserve base core, desktop and isolated Craft Cargo workspace. No upstream changes or licensing changes authorized here.

## Gate zero: restore full green baseline

Exact code 8a589a8, run 49406545239: real delegated sandbox/CLI service and descendant cleanup passed; core, frontend and full desktop passed; ordinary Craft formatting failed. Formatting corrected at ccad587. Subsequent run 49406845509 at 7343ac1: sandbox/core/frontend green; ordinary Craft Clippy failed at cgroup.rs:81 with collapsible_if under -D warnings. Full desktop still running at inspection. Fix nested if using a let-chain while preserving unconditional cgroup.kill attempts; rerun all five jobs and review exact logs before declaring new baseline. Do not suppress lint or misrepresent previous passing tests as current full CI.

## Milestone 1 — trustworthy supervised native authority

Critical prerequisite. Existing local service (service.rs), launcher, isolated.rs, cgroup.rs and test_craft_sandbox.sh are prototype, not audited production components.

Deliverables:
- Dedicated service lifecycle/discovery and single-instance ownership, trusted install paths, explicit capability checks, supervisor-controlled cgroup subtree and restart cleanup. Keep no-fallback behavior. Document required external supervisor and uninterruptible-task behavior.
- Define principals and threat model: existing private socket and tokens only separate cooperative same-UID clients for accounting. Add peer-credential validation, credential rotation and scoped operations; do not pretend UID or tokens alone distinguish mutually hostile programs with same UID. Use distinct OS identities or brokered capabilities where that threat model requires it.
- Bounded framing, staging and concurrent sessions; test slow uploads, malformed headers/body, control flooding, disconnects, cancellation and shutdown races, daemon restart. Decide explicit disconnect/cancel versus reconnect/durable-job semantics.
- Audit namespace mounts, file descriptors, trusted executable identity, least privilege, aggregate service memory/pids/staging limits and per-job cumulative CPU accounting separate from bandwidth. Adversarial probes for filesystem writes/reads, network denial, child creation and cleanup. No host security-policy weakening for CI.
- Independent security review, exact-version dependencies, sustained load and failure injection. No remote service or hostile-file guarantee until gate passes.

Acceptance: all five CI jobs green, real isolated worker tests, no unexpected cross-client result access, predictable admission and cancellation, no remaining worker cgroups or processes after supervised crash/restart, bounded staging and retained metadata. Explicitly fail or quarantine unavailable enforcement; never reclaim permit while a surviving group is observed. Document where hard OS guarantees do not apply.

## Milestone 2 — stable client contract and actual Craft adoption

Depends on milestone 1 for untrusted-input workflows. Client SDK and fixture development can overlap without deployment.

Deliverables:
- Versioned typed protocol/client crate separated from heavy Craft parser dependencies. Capability discovery, structured rejection/status, job identity, cancellation, timeout, backpressure, version negotiation, scoped results. Choose bounded reconnect semantics; no UUID-as-authentication. Async and synchronous-host submission APIs, nonblocking completion delivery.
- Pilot real GridCraft CSV import profiling and MailCraft attachment/message profiling (initially metadata-only). Inspect current native entry points and preserve local job priority/replacement; no duplicate parsing or blocking UI/audio callbacks. Build local integration branches or fixtures, not claims about unmodified upstream projects.
- Convert original Tauri desktop into optional service administration client: one authority, live per-app queue/resource accounting, cancellation with authorization; clearly label standalone simulation/local fallback. Keep core and adapters separate; no Astra dependency.
- Owner license decision and dependency/notice review before public distribution/upstream PR (current Portfolio Showcase license is restrictive).

Acceptance: two separately launched real application builds use the same service, no duplicate governors for managed operations, observable typed success/failure/cancellation in application UI, existing native application regression tests and real GUI workflow pass. Upstream compatibility and permission to distribute are separate gates.

## Milestone 3 — heterogeneous workload policy and portable execution backends

Depends on representative application workloads measured through milestone 2, not arbitrary limits copied from CSV/MIME.

Deliverables:
- Typed resource profile/operation registry: CPU, estimated and enforced memory, I/O, wall deadline, output/storage and GPU budget; classify interactive vs finite offline work. Use per-operation measured defaults and host overrides; keep real-time audio and frame loops local.
- Fair admission across apps: bounded queues, explicit priority/aging or weighted fairness, reserved interactive headroom, starvation prevention, cancellation, overload and observable rejections. Preserve actual worker ownership and terminal-before-release invariants.
- Measured feedback: cgroup CPU/memory/pressure and I/O, queue latency, duration, p95/p99, peak resource use, overhead against direct Craft baselines; do not equate RSS to charged group memory or quota to utilization.
- Platform-neutral capability contract, Linux backend first, Windows Job Object backend and macOS capability-specific controls only after verifying supported enforcement. Browser WASM workers/WebGPU use separate host resource coordination, not native process semantics; no pretend hard GPU/OS quota. GPU device/scheduling APIs and actual VRAM measurement require their own investigation.
- Expand measured workload coverage from CSV/MIME to office metadata/export, then media/CAD offline jobs. No all-format promise.

Acceptance: representative mixed app benchmark demonstrates bounded resource usage, bounded or explicitly rejected wait, starvation prevention and measured overhead versus direct execution. Capability discovery accurately reports unsupported limits; unsupported strict mode fails closed. Platform-specific tests required before claiming support.

## Order and stopping rules

1. Gate zero + milestone 1 first; do not ship unreviewed service.
2. Build milestone 2 SDK/pilot in parallel with review, but no broader integration release until safety and license gates are satisfied.
3. Measure actual workloads before changing scheduling policies; implement portability and GPU/browser in distinct tracks, not one universal scheduler.

All three are proposed milestones, not completed features. Maintain source/CI provenance and append transferable verified lessons to astra-engineering-lessons-skill; preserve historic findings. No estimate of duration or claim of production readiness.

## Step 1 implementation checkpoint

See [STEP1_NATIVE_AUTHORITY_HARDENING.md](STEP1_NATIVE_AUTHORITY_HARDENING.md). Substantial implementation and initial delegated test success; exact-head CI, active-worker crash and resource-load tests, production supervisor verification, and independent security audit remain open. Do not mark complete or advance deployment before gates pass.

## Step 2 implementation checkpoint

See [STEP2_CRAFT_CLIENT_INTEGRATION.md](STEP2_CRAFT_CLIENT_INTEGRATION.md). Step 1 has a complete green CI baseline at 889cfc1, but independent audit remains open. New dependency-free client crate, scoped discovery/read-only monitor, native desktop panel and pinned upstream CLI pilot overlays are committed. Actual upstream build and GUI import/attachment integration, authorized global admin cancellation and latest full CI remain separate gates. No production deployment.

## Step 3 first native increment

See [STEP3_HETEROGENEOUS_GOVERNANCE.md](STEP3_HETEROGENEOUS_GOVERNANCE.md): original core bounded FIFO admission, typed policy/backend contracts, strict Linux limits and cgroup counters, real mixed benchmark (24 jobs) and portable backend map. Code d4d55ba passed 41 core +8 SDK tests and mixed delegated service benchmark, newer monitor mapping pending exact CI. Same conservative CSV/MIME policies retained; host overrides, actual heterogeneous media/GPU, portability, GUI adoption and independent security review remain open. No production release.

## Advanced R&D follow-up

See [research program](research/RESEARCH_PROGRAM.md), [architectural decisions](research/ARCHITECTURAL_DECISIONS.md) and [the reconciled 2582be9 evidence](verification/baseline-2582be9.json). Earlier outcomes above are historical. No change to the application-neutral authority contract or production scheduler.
