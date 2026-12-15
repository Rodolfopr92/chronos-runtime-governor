# Chronos as a reusable Craft runtime infrastructure

2026-12-14. Previous verified code baseline ad8c5fe, [run 77](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49402508845): all four jobs passed, including actual Linux X11 window open/close and isolated Craft worker tests. This round targets Craft generally, not just Astra; main and license unchanged. No upstream Craft source modified.

## Source map

The upstream sources were read on their respective default branches unless specified; these are observed workspace manifest dependencies, not exhaustive transitive graphs or claims of native integration. Craft integration remains pinned to craft-libs revision 7fcabbefc8cb167a6b024d67cffa137b997604c3.

| Project / source | Relevant shared capability observed | Appropriate Chronos boundary |
| --- | --- | --- |
| [WordCraft](https://github.com/storytold/wordcraft/blob/main/Cargo.toml) | craft-docx, craft-pdf, craft-xlsx, craft-mime, MCP | bounded metadata, conversion, indexing |
| [GridCraft](https://github.com/storytold/gridcraft/blob/main/Cargo.toml) | craft-xlsx, craft-pdf, craft-host, MCP | import/export, workbook inspection; keep interactive calculation local |
| [DeckCraft](https://github.com/storytold/deckcraft/blob/main/Cargo.toml) | craft-pptx, craft-media, craft-audio/video, PDF | bounded export/render batches, media processing |
| [PdfCraft](https://github.com/storytold/pdfcraft/blob/main/Cargo.toml) | PDF, DOCX, PPTX, image codecs, MIME | isolated document parsing and conversion |
| [PhotoCraft](https://github.com/storytold/photocraft/blob/main/Cargo.toml) and [VectorCraft](https://github.com/storytold/vectorcraft/blob/main/Cargo.toml) | PDF, vector/image assets, codecs | export/thumbnail batches; do not intercept every frame |
| [FilmCraft](https://github.com/storytold/filmcraft/blob/main/Cargo.toml) | media source, audio/video, image codecs, sniff | background transcode/proxy/export; long jobs need different limit policy |
| [SoundCraft](https://github.com/storytold/soundcraft/blob/main/Cargo.toml) | media catalog, audio/video, host, MCP | offline mix/export/analysis; never schedule real-time audio callbacks through remote queue |
| [LightCraft](https://github.com/storytold/lightcraft/blob/main/Cargo.toml) | image codecs, media/video, PDF print | bounded offline export; interactive GPU resources separately |
| [CADCraft](https://github.com/storytold/cadcraft/blob/main/Cargo.toml) | host, image codecs, PDF, MCP | geometry import/export, offline rendering; preserve interactive model engine |
| [DesignCraft](https://github.com/storytold/designcraft/blob/main/Cargo.toml) | file-formats, PDF, DOCX, XLSX, PPTX, images, host, MCP | cross-format inspection and conversion, not editor ownership |
| [MailCraft](https://github.com/UCSLabs/mailcraft/blob/main/apps/mailcraft-web/src/jmap.rs) | browser JMAP fetch, scoped credentials and cancellation | authorized attachment/message processing; not credential authority |

Other Craft applications can use the same finite operation contract. No GPU/video/audio or CAD adapters implemented yet. The 128 MiB AS / 5 CPU seconds / 10 wall seconds policy applies only to current small CSV/MIME workers, not arbitrary exports, AI inference, or interactive workloads.

## Host integration seams

- [craft-host services.rs](https://github.com/storytold/craft-libs/blob/main/crates/host/src/services.rs), blob 0d0e9748: Jobs::spawn returns (), supports InlineJobs, ManualJobs and native ThreadJobs. It has no typed rejection return. Thread creation failure can drop the closure. Do not transparently replace it with fail-fast Chronos admission.
- [craft-host queue.rs](https://github.com/storytold/craft-libs/blob/main/crates/host/src/queue.rs), blob 94eee273: VISIBLE/NEAR/BACKGROUND priority, key replacement, cancellation, configurable lanes, newest/oldest tie order, owner-driven inline work on WASM. Native default lanes are cores minus one clamped to 2..8 (fallback 4). One lane can submit another from inside its own job. Avoid blocking on a second permit while holding one, duplicating priorities, or silently dropping a lane. New typed Chronos interface should govern explicit finite expensive operations, leaving editor queue semantics intact.
- [craft-cloud-ui backend.rs](https://github.com/storytold/craft-libs/blob/main/crates/cloud-ui/src/cloud/backend.rs), blob d5479f33: Job/Event/Post and CloudBackend::submit separate UI frame from blocking provider operations. A later adapter needs explicit terminal error delivery for rejection, cancel and timeout; do not hold resources while waiting for user authorization.
- [craft-web-host](https://github.com/storytold/craft-libs/blob/main/crates/web-host/src/lib.rs), blob 15d3ecca: shared host message protocol. File/Blob support does not give OS process authority to WASM. Browser policy, worker memory, GPU quotas and dirty document lifecycle remain separate.
- [craft-file-formats](https://github.com/storytold/craft-libs/blob/main/crates/file-formats/src/lib.rs), blob 0c290d93, and [craft-sniff](https://github.com/storytold/craft-libs/blob/main/crates/sniff/src/lib.rs): identification/capabilities not validation; eventual operation registry should allow only actually supported combinations, not all identified formats.
- Existing office CLIs can supply typed finite operations later; don't hand arbitrary commands or script interpreter access to remote callers.

## This round: shared application quotas and native host

Core workspace.rs now supports trusted stable application IDs via WorkspaceRuntime::client(name, limits). Existing unscoped constructor/API retained. A single AdmissionState mutex atomically checks/reserves both the global and per-client slots + estimated memory. RAII returns both budgets. Reopening a name with identical limits shares the same quota; incompatible policy rejected; a scoped view cannot create additional clients. IDs restricted to ASCII letters/digits/hyphen/underscore, max 64 bytes. Registry max 64 stable IDs for the lifetime of the admission authority. Entries are not removed/reconfigured independently; this deliberately avoids identity reuse races. Trusted root may submit unscoped jobs. No authentication or security boundary between mutually untrusted Rust callers. Case-sensitive IDs must be assigned by a trusted host. Global memory still estimated; quotas cap individual usage but do not reserve headroom or guarantee fairness if quotas sum above global capacity. Workload class permits are still separate.

integrations/craft/src/host.rs: Linux CraftHost is a typed native embedding facade (not a socket server). Host registers app with quota, fixed installed worker, explicit Tokio Handle. Caller passes authorized regular File at byte zero and operation enum ProfileCsv/ProfileMail; no caller-selected executable, paths, parser flags, or memory estimates. It enters the host runtime only during synchronous submission, returns a HostJob with identity, explicit cancel and async typed completion. Existing worker path enforces Linux per-process limits. Host does not silently fallback to in-process parsing. Dropping observer detaches work, and host runtime must be alive and driven. No async wait on a synchronous UI callback. No stable wire protocol/status replay yet.

Tests: core tests/workspace.rs three new tests (shared duplicate name, independent global contention, scoped registry/policy bound); integration tests/host.rs two new tests (real CSV and MIME subprocesses from separately named client facades with no ambient Tokio context, repeated clone rejection, typed identity, cancellation/rejection budget recovery). These emulate host clients, not actual unmodified GridCraft or MailCraft processes. No external dependency added.

## Next milestones

1. Verify latest locked CI and preserve preceding GUI/worker evidence.
2. Provide a host-neutral local transport with authenticated client registration, scoped job IDs and status/cancel/result, bounded requests and output; never expose host registration authority to remote clients. Separate native process-tree/privilege isolation work from UI priorities. Do not expose hostile files before hardened sandbox.
3. Connect one real Craft application/CLI operation to that transport with rejection/retry and cancellation mapped into its own UI queue. A shared authority across separately launched processes is essential; separate embedded Governors do not share budgets.
4. Extend typed operations by measured workload class (office metadata, thumbnails, conversions, exports, offline media/AI). Make policies host-configurable per workload and platform; benchmark contention, cancellation latency, memory and CPU. Preserve realtime UI/audio paths.
5. Browser-specific host adapter for WASM/GPU and workers; no fake OS enforcement. Cloudflare deployment is separate, not a native subprocess environment.

License caution: Chronos currently uses a Portfolio Showcase license, not a standard open-source license, and chronos-craft is publish=false. Public Craft integration/distribution requires owner licensing decision and dependency/notice review. No upstream PR or release here.

Verification commands: cargo fmt --all --check; cargo clippy --locked -p chronos-core --all-targets -- -D warnings; cargo test --locked -p chronos-core; cargo test --locked --manifest-path integrations/craft/Cargo.toml; full existing CI. Initial quota revision failed formatting only; corrected from runner diff. Check exact head for test results. Historical docs remain intact.

## Verified results

Code checkpoint 092c4d30, [run 49404014677](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49404014677): core-fast passed formatting, locked Clippy, all 38 Rust tests (21 unit, 4 lifecycle, 13 workspace) and example; all three named-quota regressions passed. Frontend passed. Craft job passed formatting, locked Clippy, its full test step (including the two new native host integration tests) and native example execution. Optimized examples and full desktop job/GUI smoke were still running at last observation. In-progress job logs unavailable; use completed test-step result rather than inventing individual log lines or timings. Earlier run 77 remains the full green baseline. No new dependency, deployment, upstream fork or merge. The engineering lesson has been appended in the separate repository.
