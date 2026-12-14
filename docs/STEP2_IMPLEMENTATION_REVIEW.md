# Independent-pass review of Step 2 implementation (author self-review)

2026-12-14. Scope only: new chronos-client SDK, additive service capability/monitor protocol, original desktop monitor, pinned Craft CLI overlay and pilot workflow. Review baseline 160094954d7a7deca78aee433b8da23a869f8caa; last SDK code d71357c. This is a self-review, not independent third-party audit. No source fixes, dependency upgrades, merge, deployment, or Step 3 work during this review.

## Findings ordered by priority

### P1 — cancellation write can discard an already-buffered success
crates/chronos-client/src/linux.rs:322–337, 381–392; integrations/craft/src/service.rs:482–507.
Background worker calls job.cancel()? before reading next reply. If server sent OK and closed its stream, writing C can fail with EPIPE even when OK remains readable. The ? returns transport error and drops the connection. This violates completion-wins semantics at consumer boundary. Reproduced Linux socketpair mechanism locally with Python: peer sends OK then closes; C write raises BrokenPipeError errno 32; recv still returns OK. Not a full Rust integration reproduction. Fix by treating failed cancellation send as ambiguous, draining a bounded valid terminal response before classifying transport failure; retain distinction between cancellation requested and acknowledged. Add deterministic mock socket test (send OK, close, request cancellation), real held-worker cancellation and completion race test. Do not suppress genuine transport errors or claim cancellation succeeded on write alone.

### P1 — early server rejection can be masked by upload error
SDK linux.rs:268–289; service.rs:381–444.
Server rejects auth/scope/size/busy before reading body. SDK writes body before reading any response. If server closes during body write, send()? returns I/O error; structured reason is lost. Python socketpair reproduction: peer reads header, sends ERR application-busy, closes; subsequent write raises EPIPE; recv still yields ERR application-busy. This is a mechanism reproduction, not compiled SDK test. Preferred fix: explicit negotiated header acceptance before body in a new protocol revision or opt-in extension, maintaining old v1 compatibility. Alternatively handle bounded simultaneous reads and writes and recover valid rejection when upload fails; do not indiscriminately retry. Test large upload rejected before body, wrong scope, busy and bad auth against actual service. Ensure legacy v1 clients remain valid.

### P2 — no explicit terminal job state
SDK linux.rs:371–393. Job has id/operation/deadline but no terminal flag or state; controls and additional reads remain legal after completed/failed/cancelled event; EOF reported as Protocol. No state-machine enforcement across responses. Add accepted/pending/cancel-requested/terminal/transport-unknown model with exactly one terminal outcome; forbid controls after terminal; prevent re-reading duplicate terminal. Preserve success after cancel race. Consider consuming wait API.

### P2 — cancellation during upload not observed promptly
SDK linux.rs:268–289, 317–330. Flag checked before submit and after admission, never while reading/sending upload. Documented limitation, but UI replacement can still submit now-obsolete document and consume worker capacity. Pass cancel flag into upload loop and bounded socket writes; close connection before admission on cancel; state distinguish never-admitted from unknown outcome. Blocking filesystem I/O may remain uninterruptible. Add held-upload and partial upload cancellation tests. No automatic retry.

### P2 — client trust/discovery and blocking deadline scope
SDK linux.rs:34–52, 143–180. File::open precedes regular-file metadata check; malicious or accidentally substituted FIFO can block on open; follows symlinks. UnixStream::connect is blocking before socket timeouts configured. Private trusted same-UID directory is existing precondition; not claimed cross-user compromise. Desktop monitor can occupy its one-flight blocking slot indefinitely under bad local configuration. Evaluate validating file/directory/socket ownership/type, nonblocking safe platform API or bounded external supervisor, authenticated server peer identity, clear timeouts. Zero external dependencies is a design preference, not a reason to accept unsafe or unbounded behavior. Do not claim checks alone eliminate TOCTOU or same-UID threat.

### P2 — protocol evolution and failure taxonomy
SDK lib.rs:40–94, linux.rs:182–205, 396–466; service.rs:501–507. CAPS 1 strict parser rejects unknown features rather than tolerating additive capability tokens; no negotiated min/max version or feature-handshake yet. Numeric bounds repeated across SDK and worker can drift. Failed event collapses worker failure/timeout/policy into one undifferentiated state; server currently maps all noncancel errors to FAILED. SDK has transport timeout distinct from execution outcome but no explicit unknown-result classification. Establish shared wire contract, versioned constants, sanitized stable failure codes, explicit unknown outcome after lost connection; document whether unknown feature ignored or version rejected. No requirement to expose raw worker error strings.

### P2 — pilots not yet actual editor adoption
scripts/prepare_craft_pilot.py, integrations/craft/pilots/profile.rs, .github/workflows/craft-pilots.yml. Overlay adds explicit metadata subcommand; does not invoke upstream import engine or editor queues, does not test UI generation/replacement, no real GUI cancel. Source pins verified, actual build still running. GridCraft craft-libs revision differs from worker; no parser parity assertion. Build not --locked because SDK path addition; review lock delta and pin allowed change, then build --locked. Workflow path filter does not explicitly include SDK/service changes: add crates/chronos-client/**, integrations/craft/src/**, manifest/lock and test harness paths so future main changes do not inadvertently bypass pilot gate; PR changed-files semantics may still trigger while overlay included. Build both upstream CLIs and run ordinary regression tests before labeling complete. Preserve upstream sandbox checks and no upstream modifications.

### P3 — monitor semantics and coverage
apps/desktop/src/SharedMonitor.tsx:22–42, 55–61; apps/desktop/src-tauri/src/lib.rs:45–85; service.rs:396–422. Read-only monitor and per-request gate are sensible. Sequential global governor, workspace and per-app observations not atomic; effective capacity is min(global, app), not individual remaining quota; active session includes staging and can become false while cancelled worker drains. UI already labels effective capacity and session, but needs sampling time, authority generation, explicit stale/unavailable indicators and clear distinction between active jobs and sessions. Native detection is Tauri-only, not Linux-only; Windows/macOS users see a connect button that cannot succeed. No actual GUI service-monitor smoke, no cross-app administrative cancel, no job list. Keep original local governor independent and label its own metrics. Do not add global admin cancel until authorization policy settled.

## What is good / preserve
- SDK zero third-party dependencies confirmed via cargo tree; forbid unsafe preserved.
- No dependency on core/Tokio/parser GUI; transport Linux-only, shared wire DTOs portable.
- Bounded response line handling preserves partial bytes across polling deadlines; checks job UUID shape, exact result identity, operation, field counts, numeric limits.
- Background helper bounds cloned-family thread creation and events; server remains authoritative. No automatic retry.
- Scope-specific read-only monitor no raw errors/bodies/tokens, fixed native discovery path, generation guard and one-flight polling. No fake fallback.
- Pilot source exact pins, clean checkout check, additive command after existing GridCraft sandbox handling. No import semantic rewrite or upstream push.

## Verification at review
Run 49412363058 exact d71357c: core-fast success, 4/4 SDK tests and 38/38 core tests, SDK Clippy and cargo tree success; ordinary Craft integration (including optimized builds) success; delegated sandbox and frontend success; full native desktop job at npm build, still incomplete. Run 49412539541 at 16009495: core-fast/frontend/sandbox success; optimized Craft and native desktop in progress. Upstream pilot run 49412539501 at 16009495 building actual upstream CLI packages; no verified success/failure yet. Historical Step 1 all-five green at 889cfc1 remains valid, not Step 2 completion evidence. No Cargo/rustc in local review container. Two local Python socketpair reproductions were run and both printed BrokenPipeError errno 32 followed by still-readable terminal/rejection. They establish socket behavior and source-level failure mechanism, not end-to-end SDK reproduction.

## Fix order
1. Fix the two P1 wire/lifecycle issues together; choose compatible protocol strategy explicitly. Add targeted Rust mock and real service tests including failure injection. Do not auto-retry unknown outcomes.
2. Implement job terminal state, upload cancellation, review bounded native connect/discovery and protocol failure taxonomy; run exact-head tests/lint and old-client compatibility.
3. Verify real upstream CLI builds/normal CLI regressions and lock deltas; include SDK changes in pilot trigger. Then GUI pilots, desktop monitor live smoke and explicit admin authorization, not Step 3 yet.

No implementation changes in this review. Review file is committed for handoff. Existing milestone docs and engineering lesson records retained.

## Follow-up implementation

See [STEP2_PROTOCOL_CORRECTIONS.md](STEP2_PROTOCOL_CORRECTIONS.md) for the v2 compatible protocol correction, terminal state, cancellable transfer, native discovery, shared limits, typed failure and monitoring changes. Real delegated v1/v2 integration passed at fe60fd4. Exact latest-head and upstream pilot verification remain separate. No Step 3.
