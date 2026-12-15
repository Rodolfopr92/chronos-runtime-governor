# Step 2 — Lightweight client contract and real Craft integration pilots

Date: 2026-12-14. This round advances milestone 2 of NEXT_THREE_CRITICAL_STEPS.md, overlapping development with milestone 1 review as explicitly planned. No production deployment, license change, upstream PR, or source changes to an upstream repository. Chronos core remains independent of Craft and Astra.

## Prior gate

Step 1's active-worker crash test initially failed on a transient PermissionError while systemd recreated its private runtime directory. Polling now retries that transient condition (889cfc1); production permission checks were not relaxed. [Run 49411302010](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49411302010) at 889cfc1 passed all five ordinary CI jobs, including delegated active-worker crash/restart fixture and native desktop smoke. Independent sandbox/security review, hostile parser failure injection and production load measurements remain open. This does not certify deployment.

## SDK architecture and protocol

crates/chronos-client is a root-workspace crate with no dependencies, no unsafe code, and no dependency on chronos-core, Tokio, parsers or GUI libraries. Wire types are platform-neutral; actual transport is Linux-only. No Windows/macOS/browser fallback. Core manifest unchanged. Desktop and separate integrations/craft workspace depend on SDK by path. Both lockfiles updated without selecting new registry packages. SDK declares Rust 1.80, but the full project MSRV is not independently verified by stable CI.

- Client::discover reads a bounded current record and validates the generated session basename; Client::open reads a bounded token for a validated app ID. Trusted launcher supplies the runtime parent or session directory; no renderer-selected path or credential. Same-UID trust remains. No reconnect/replay after service restart. Explicit rediscovery needed. Client is not Debug, and Display errors do not echo tokens/wire bodies. Error::Io retains underlying io error for native diagnosis.
- submit takes an already opened regular File positioned at zero, size <=8 MiB. Blocking upload/admission; run off UI. The wire has bounded lines, strict job UUID shape, expected job identity/operation, numeric bounds, and rejects unexpected fields. Timeouts bound socket reads/writes using absolute deadlines; blocking filesystem I/O and Unix connect may still take longer. Staged file may change during reading; not an immutable snapshot guarantee.
- Job::request_status and cancel write S and C on the owned connection. Event types Accepted, Pending, Completed(typed profile), Cancelled and Failed; Pending is not precise queued/running state. Server limits controls. No UUID-as-credential or cancel-by-ID. Drop connection requests cancellation; completed work may win a race. No implicit retry.
- Client::start provides a bounded background helper for synchronous editor callback: one worker thread per cloned Client family, a two-event channel (accepted and terminal), try_recv for UI, cancellation flag. Cancellation during upload is observed after admission/timeout, not immediate file-read interruption; after admission polls in 100ms intervals and sends C. Drop background handle requests cancellation. No async runtime dependency. Repeated separately opened Client instances can create threads; server applies independent authoritative quotas. Native host owns job replacement and local UI priorities. Async hosts may call blocking API in a supervised blocking executor, not on an async worker/render frame.
- Read a line across short polling deadlines without discarding partial bytes (custom Wire buffer). Parse success only for exact operation and identity; no unbounded stdout or error reflection. CLI now uses SDK rather than duplicate wire parsing.

Additive v1 operations on fresh authenticated connections:
    CHRONOS/1 APP TOKEN caps 0\n
    CAPS 1 csv mail [monitor]\n
    CHRONOS/1 chronos-monitor TOKEN monitor 0\n
    STATE 1 AVAILABLE_SLOTS AVAILABLE_MIB COMPLETED FAILED CANCELLED TIMED_OUT\n
    APP NAME EFFECTIVE_SLOTS EFFECTIVE_MIB SESSION_ACTIVE\n
    ... at most 32 app rows ...
    END\n

Capabilities are scoped to that credential. The monitor-only registration name:monitor is mutually exclusive with parser operations; ordinary app token cannot monitor. Monitor returns aggregate counters and effective capacity, no job bodies, credentials, filesystem paths or raw errors. Capacity and governor snapshots are read sequentially, not an atomic cross-ledger snapshot. Session-active includes staging, not necessarily active execution. Global monitor does not grant cross-app cancellation. Scope changes are trusted-launcher policy, not security isolation between hostile same-UID programs.

## Original desktop

apps/desktop/src-tauri/src/lib.rs shared_service_snapshot command resolves XDG_RUNTIME_DIR/chronos-craft and chronos-monitor internally, uses SDK on a blocking executor with one outstanding request, no arbitrary renderer path. apps/desktop/src/SharedMonitor.tsx is opt-in, polls every two seconds with single-flight and generation guard, clears data on failure/disable. Explicitly read-only and separate from local laboratory governor and host diagnostics. Browser simulation and other OSes cannot present fake native authority. Example systemd unit now includes chronos-monitor:monitor. No global administrative cancellation, detailed job ledger or full native GUI monitor smoke yet; base GUI smoke does not establish panel correctness.

## Actual upstream source review and pilot

Pinned [GridCraft 0a714912](https://github.com/storytold/gridcraft/tree/0a7149122223aeceef92076189c9a6ab55c7f03b) v0.20.0:
- crates/xlsx/src/csv.rs read_csv_with_report returns Workbook + report; crates/engine/src/io.rs open_bytes_with dispatches by format, CSV parse options and warnings; crates/engine/src/cmd/file.rs invokes open_bytes_with and handles encryption/reservation. Do not replace that with a metadata summary. Upstream file import allows different sizes, delimiter/format semantics and currently uses craft-libs 842aedc3b7fdd1500d095ba4fd62a7b60e8b04da, while Chronos workers pin 7fcabbef. No identical behavior claim.
- apps/gridcraft-cli/src/main.rs blob 43cba58d dispatches commands after existing sandbox and launch-profile argument validation. Pilot inserts a new Linux-only chronos-profile command alongside info/convert; does not bypass earlier checks or touch existing command semantics.

Pinned [MailCraft 1f3717f70](https://github.com/UCSLabs/mailcraft/tree/1f3717f707395379d699bc4a6cd979c43e7e05d6) v0.18.0:
- crates/mime/src/lib.rs has its own RFC MIME model/parser and mailbox-independent parse/write; crates/ui-egui/src/jobs.rs manages per-mailbox job lifetime and obsolete completions. Keep mailbox authorization, import, persistence, message identity and credentials in MailCraft. Chronos metadata profile is not mailcraft-mime-model or security classification.
- apps/mailcraft-cli/src/main.rs blob e58beb38 main dispatches run(args); pilot handles explicit chronos-profile then preserves ordinary run. No transport/credential duplication.

integrations/craft/pilots/profile.rs is a small authored overlay module using SDK capability negotiation and typed result; scripts/prepare_craft_pilot.py refuses nonclean or wrong-revision checkout, validates exact anchors and modifies only supplied disposable checkout. No upstream commit or push. .github/workflows/craft-pilots.yml checks out both pinned upstream repos in separate directories, overlays, builds actual native CLI packages, then scripts/test_craft_pilots.py invokes both independently against one strict daemon in dedicated delegated CI unit with synthetic CSV/EML. Upstream build lockfiles need local path SDK insertion and may resolve versions; not a claim of fully locked upstream build. This is actual upstream CLI source integration, not normal import/attachment feature or GUI integration. Source-only pilot until build and live run actually pass. Do not distribute restrictive licensed SDK without owner decision.

## Verification

- Prior step 1 full green baseline: 889cfc1 / run 49411302010, all five jobs. Initial SDK revisions had rustfmt failures; exact runner diffs applied in 82fa99b and a0f43cc. Run 49411983104 at a0f43cc sandbox job passed expanded SDK/monitor/background submission test and active-worker crash; core-fast and frontend passed. Ordinary Craft lint flagged unnecessary_sort_by; corrected at a90fd25. Full desktop still in progress at observation.
- SDK ordinary tests: cross-job/type/extra-fields rejection, partial line survives read polling timeout, S/C control bytes and terminal cancel, oversized response/invalid numeric counts. core-fast now explicitly runs SDK test, Clippy and cargo tree in addition to original core. Delegated service tests use scoped capability discovery, unauthorized monitor rejection, read-only aggregate snapshot, actual background SDK CSV and old independent CLI clients. Newest SDK unit changes d71357c require their own CI.
- Actual upstream pilot workflow at a90fd25, [run 49412223445](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49412223445), was in progress at inspection. Later commits can cancel prior pilot runs because workflow intentionally cancels superseded PR builds. Check exact latest run before claiming application build success. No local Rust compiler. No real editor window integration performed.

## Acceptance still open

1. Latest complete CI (including SDK lint/test, sandbox, native desktop and real upstream CLI pilot) must pass. Verify exact commit and lockfile, inspect failed builds and dependency graph.
2. Real GUI integration into GridCraft CSV inspection and MailCraft message/attachment inspection: choose an explicit operation and authorized immutable or revision-pinned file; run asynchronous host job; deliver success/error/cancel to correct still-current document/mailbox generation, preserve UI queue priority and stale result handling. No automatic import duplication, no UI blocking, no unsafe fallback. Test actual cancellation during expensive work and actual editor GUI flow.
3. Desktop full administration, authorized cancellation separate from read-only monitor, live job list and per-app telemetry semantics. Test stale requests and GUI monitoring against service, not just startup.
4. Licensing decision, dependency notices and independent step-1 audit before public adoption or untrusted deployment. Keep native service one authority; WASM/GPU separate milestone 3.

No merge, license change, public distribution or production deployment. Preserve all previous docs and engineering lessons.
