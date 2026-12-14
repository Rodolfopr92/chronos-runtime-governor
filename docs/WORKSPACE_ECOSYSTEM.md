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
- For external CLI workers, allowlist operation/format pairs and installed executable identities; stage authorized inputs; do not use a shell. Bound stdout/stderr and output files; terminate and reap entire process trees on cancellation. These workers are not implemented yet.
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

Next gates: green CI on the latest head, dependency review, benchmark representative CSVs and MIME, then isolate and profile DOCX metadata extraction. Only then consider a typed service for real editor and mail clients.

The desktop SQLite benchmark now uses cooperative job ownership and checks cancellation between queries. The desktop event bridge continues after lagged broadcast messages rather than permanently exiting; consumers still need snapshot-based reconciliation for lost events.
