# Original Chronos stabilization and regression review

Scope: the original desktop/core application, not new Craft formats. Start from reviewed workspace head 6950116. Its [CI run 33](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49397135001) passed all four jobs. Keep the development PR unmerged until latest head passes.

## Changes

- Governor: validate external pool capacity through try_new; existing new constructor remains compatible and panics on invalid configuration. Limit active jobs to 256 across fallible registration, including desktop demo commands. Demo input is bounded to 256 UTF-8 label bytes and 60 seconds. Legacy spawn_simulated retains its UUID return type; rejected demo work becomes a terminal failed ledger entry rather than spawning unchecked tasks. The fixed limits are conservative policy decisions, not measured capacity limits.
- Running job transitions: finish the ledger state before dropping the class permit, including unwinding/dropped legacy futures via RAII. The concurrent event regression now checks occupancy against the actual pool capacity. Terminal event publication precedes permit release, so a snapshot may briefly show a terminal entry with the permit still unavailable. Running jobs must never be inferred from permits alone.
- Sampler: preserve a System instance and CPU delta history, refresh only current process CPU/memory, avoid catch-up bursts and duplicate first-sample requests. Last owner drop or explicit stop prevents future sampling; one in-flight OS refresh may finish. History retained at most 10,000 snapshots. Latest cached reading remains available after stop; its timestamp exposes age.
- Storage: serialize all operations across HealthService clones, cache recent completed scans, invalidate after writes/maintenance, use a transaction for paired metrics. Respect SQLite checkpoint busy result, bound busy wait to 2s, fail instead of silently reporting partial vault traversals, bound traversal to 100,000 entries. Existing fresh snapshot API remains fresh.
- Desktop: split fast (750ms) telemetry from slow (30s) storage diagnostics, native cache 25s to avoid matching poll/TTL cadence. Coalesce refreshes, expose separate errors and last checked timestamp. Bound native storage commands with one outstanding gate retained by the blocking closure; run recording, optimize and checkpoint under Heavy alongside the benchmark. Maintenance cancellation is checked before side effects, not during VACUUM or checkpoint; successful committed work remains successful. Disable overlapping UI maintenance and prioritize active rows; cancellation text explicitly means requested, not stopped.
- Browser simulation: retain copied snapshots, FIFO queues, actual queue deadlines, terminal-only pruning, bounded admission, and benchmark result tied to the same completed simulated job. Browser numbers remain synthetic. Replaced placeholder frontend test with four behavior tests.

## Verification evidence
- [Run 39 core-fast](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49398133742/job/152040216113): formatting, locked Clippy, 25 Rust tests and native example passed after sampler/storage/governor/desktop changes.
- [Run 39 Craft](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49398133742/job/152040215934): existing nine Craft tests, examples and debug/release benchmark harness passed against changed core.
- [Run 41 frontend](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49398292903/job/152040777695): four browser behavior tests, TypeScript/Vite build and repository validation passed.
- Later changes to class-permit ordering and legacy demo rejection require final-head CI. Previous successful jobs do not prove those changes. Local GUI/manual tests not performed.

## Remaining risks and compatibility
- The runtime still uses estimated memory reservations, not actual OS enforcement; process shutdown/draining and detached child work require stronger contracts. A blocking worker may outlive runtime teardown. SQLite maintenance cannot be interrupted mid-query here.
- Health cache is local to service clones, not independent processes; external writers can change storage during a scan. Diagnostic row counting and integrity scans may still be expensive; the 30s cadence and entry cap bound repetition, not query cost. Demo vault files are synthetic placeholders, not validated Parquet data.
- No benchmark proves 40x CPU savings: steady polling frequency falls from roughly 80 to 2 expensive requests/minute, a 40x scheduling reduction, not measured CPU/RSS savings.
- No live Tauri window, Windows/macOS, minimum Rust 1.80 toolchain, long soak, or production-sized storage tests performed. Existing license and schema remain unchanged; no merge, deployment or new Craft dependency.

## Reproduce
    cargo test --locked -p chronos-core
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace
    cargo test --locked --manifest-path integrations/craft/Cargo.toml
    npm test
    npm run build
