# Workspace ecosystem: integration boundaries

## Native control plane

Chronos is a native resource-admission service, not a mail server, editor, credential authority, or filesystem authorization layer. A shared WorkspaceRuntime owns estimated-memory reservations and an outstanding-job cap; the Governor owns workload scheduling and observations. Trusted adapters classify operations and estimate their costs. No remote clients should select arbitrary executables, resource estimates or filesystem paths.

## Evidence and staged integration

| Interface | Upstream implementation inspected | Chronos role |
| --- | --- | --- |
| CSV | [craft-csv source](https://github.com/storytold/craft-libs/blob/7fcabbefc8cb167a6b024d67cffa137b997604c3/crates/csv/src/lib.rs) | First pinned native adapter, bounded inspection |
| MIME | [craft-mime source](https://github.com/storytold/craft-libs/blob/7fcabbefc8cb167a6b024d67cffa137b997604c3/crates/mime/src/lib.rs) | Bounded raw-message and attachment profiling; no extraction or delivery |
| DOCX | [craft-docx](https://github.com/storytold/craft-libs/blob/7fcabbefc8cb167a6b024d67cffa137b997604c3/crates/docx/src/lib.rs) | Future metadata extraction, separately benchmarked |
| Word | [wordcraft-cli](https://github.com/storytold/wordcraft/blob/main/apps/wordcraft-cli/src/main.rs) | Future typed text/info/conversion worker |
| Grid | [gridcraft-cli](https://github.com/storytold/gridcraft/blob/main/apps/gridcraft-cli/src/main.rs) | Future typed workbook inspection |
| PDF | [pdfcraft-cli](https://github.com/storytold/pdfcraft/blob/main/apps/pdfcraft-cli/src/main.rs) | Future isolated PDF worker |
| Browser | [craft-web-host](https://github.com/storytold/craft-libs/blob/main/crates/web-host/src/lib.rs) | Separate browser governor; not native permits |
| Storage | [craft-cloud](https://github.com/storytold/craft-libs/blob/main/crates/cloud/src/lib.rs) | Govern sync and indexing, not ACL decisions |
| Mail | [MailCraft JMAP](https://github.com/UCSLabs/mailcraft/blob/main/apps/mailcraft-web/src/jmap.rs) | Govern attachment extraction; do not proxy credentials |
| Workspace shell | [WorkCraft architecture](https://github.com/visoire/workcraft/blob/main/docs/ARCHITECTURE.md) | Integrate via a typed local service, not its terminal |

## Boundaries before full integration

- Keep the Craft dependency/toolchain isolated; only the isolated adapter workspace pulls it today. Keep revision pins and review all transitive dependencies and license notices. The integration Cargo.lock is now generated and committed; review dependencies and license notices before release.
- Native memory estimates are not RSS limits. Measure parser peak memory and derive conservative reservations. Run untrusted parsers in an OS-restricted worker with a wall-clock deadline and memory/CPU caps; do not rely on cooperative cancellation alone.
- For external CLI workers, allowlist operation/format pairs and installed executable identities; stage authorized inputs; do not use a shell. Bound stdout/stderr and output files; terminate and reap entire process trees on cancellation. A first Linux CSV/MIME single-child worker now exists, with per-process address-space/CPU limits, deadline and bounded output. Full process-tree enforcement and privilege isolation are still missing; see HIGH_PRIORITY_RUNTIME_2026-12-14.md.
- Browser editors need a separate host policy for tab/worker lifetimes, dirty documents, WASM linear memory and GPU resources. Chronos native counters cannot measure browser GPU usage. No browser-side governor is implemented here.
- Stalwart/MailCraft handle transport/account sync. Document revision history belongs in the workspace store, not the runtime. Astra Studio can consume approved revision IDs. Agents require scoped, authenticated tools and approval for external side effects.
- Expose a future local transport only after ownership, request authentication, input and output caps, cancellation and status semantics are explicit. No service port is opened by this branch.

## First runnable vertical slice

```sh
cargo run --manifest-path integrations/craft/Cargo.toml --example profile -- integrations/craft/fixtures/sample.csv
cargo run --manifest-path integrations/craft/Cargo.toml --example mail_profile -- integrations/craft/fixtures/sample.eml
cargo test --manifest-path integrations/craft/Cargo.toml
```

Expected sample summary: 3 records (including header), maximum 3 fields, comma delimiter. The quoted newline belongs to one record. This is a real parser call through Chronos, not a simulated sleep. Integration CI has its own job. The CSV integration passed formatting, Clippy and five tests in [CI run 8](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49394535993). The expanded CSV/MIME baseline subsequently passed full CI run 19 (see WORKSPACE_REVIEW.md). Later runtime review changes require their own verification. The authoring environment lacks Cargo.

Next gates: verify the native GUI close path, complete dependency review and secure worker process-tree isolation, and establish a typed local service contract with one real ecosystem consumer. Expand to DOCX/PDF only against that contract, not as an end in itself.

The desktop SQLite benchmark now uses cooperative job ownership and checks cancellation between queries. The desktop event bridge continues after lagged broadcast messages rather than permanently exiting; consumers still need snapshot-based reconciliation for lost events.

## Ecosystem direction checkpoint — 2026-12-14

Chronos is a reusable execution authority, not the Astra Workspace application. Preserve the original desktop as an administration and diagnostics client of the core. Keep Craft adapters in their separate Cargo workspace; do not move editor engines, mail accounts, document ownership, or agent orchestration into Chronos. Each subsequent core change should identify the ecosystem operation or reliability invariant it enables.

| Boundary | Current state | Next useful deliverable |
| --- | --- | --- |
| chronos-core | Native scheduler, shared admission, lifecycle, storage and sampler | Maintain compatibility and test execution ownership |
| Native desktop | Original Tauri client, drain hook implemented | Verify actual GUI startup/close, including busy-close follow-up |
| Craft native adapter | CSV/MIME parser calls and Linux limited worker | Secure worker boundary and typed operation contract |
| WorkCraft/ArtCraft | Upstream architecture studied; no live integration | One actual editor/attachment workflow through Chronos |
| MailCraft/Stalwart or independent communications layer | Candidate architecture; not selected/deployed | Authorized message/attachment ingestion, no transport duplication |
| Astra Studio, Muse, Thor | Ecosystem consumers, not wired to this branch | Scoped operation requests, result/status/cancel contract |
| Browser WASM/WebGPU | Separate execution domain, not covered by native governor | Host-specific policy and telemetry, not fictitious native permits |

The next cross-application vertical slice should be a local authorized CSV or EML input, a typed profile request to a single native Chronos authority, resource-limited worker execution, and a bounded result with job identity/status/cancellation returned to a real consumer. Do not expose remote hostile file processing until privilege and process-tree isolation are addressed. Cloudflare Workers are a separate deployment target; native subprocess controls are not available there.

Documentation index: [runtime map](RUNTIME_SYSTEM_MAP.md), [core stabilization](CORE_STABILIZATION.md), [workspace review](WORKSPACE_REVIEW.md), [two-pass retrospective](DOUBLE_REVIEW_2026-12-14.md), [native exit and limited workers](HIGH_PRIORITY_RUNTIME_2026-12-14.md), [initial runtime contract](WORKSPACE_RUNTIME.md). Historical reports retain their original evidence; latest status belongs to the PR and exact CI run. Transferable lessons: https://github.com/Rodolfopr92/astra-engineering-lessons-skill/blob/main/references/chronos-rust-runtime-lifecycle.md .

At this checkpoint, code run 77 (ad8c5fe) core-fast, frontend and complete Craft integration jobs passed; native embedded desktop build was in progress. This is not a GUI smoke success claim. No merge, deployment or new ecosystem dependency.

### Craft-wide integration checkpoint

See [CRAFT_ECOSYSTEM_INTEGRATION.md](CRAFT_ECOSYSTEM_INTEGRATION.md) for the source-level map across the office, creative, media and CAD applications, new shared application quotas and typed Linux CraftHost. The host facade is an in-process embedding contract, not yet the cross-process transport. Prior run 77 now fully passed, including Linux native GUI smoke. Keep Chronos application-neutral and use the Craft host interfaces rather than replacing their local job queues.

### Shared authority checkpoint

[CRAFT_SHARED_AUTHORITY.md](CRAFT_SHARED_AUTHORITY.md) describes the standalone Linux local service and strict worker path (delegated cgroup v2 + Bubblewrap). Real independent client processes and kernel descendant drain tests passed on code 8a589a8, run 49406545239 sandbox job. Existing desktop remains a separate consumer of base Chronos; it is not yet an admin client of this standalone service. Same-user trusted local clients only; upstream editors, distribution, other OSes, workload-specific policy and browser/GPU coordination remain open. No remote exposure or license change.

### Next three critical milestones

See [NEXT_THREE_CRITICAL_STEPS.md](NEXT_THREE_CRITICAL_STEPS.md) for the ordered native authority hardening, real Craft adoption, and heterogeneous resource governance roadmap, including the current CI blocker and acceptance gates.
