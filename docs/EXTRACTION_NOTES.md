# Extraction notes

This repository is a standalone showcase extraction rather than a direct copy of one product module.

## Lineage

- **Golden Nest** established the integrated local-first experimentation environment.
- **Omphalos** introduced CHRONOS as a workstation resource governor.
- **Saturno** separated HEAVY and INGEST permit pools, added Tauri IPC, Nest Health, system diagnostics, benchmark controls, and explicit read-versus-persist metric paths.
- **Standalone CHRONOS** removes product-specific names and dependencies, makes policy configurable, adds a job lifecycle ledger, cancellation, timeout tests, browser simulation, observer documentation, and a reusable Rust crate.

## Corrections made during extraction

- Initial health loading is read-only. Persisted metrics require an explicit action.
- Absolute local paths are redacted from renderer DTOs.
- System sampling runs in a background task instead of blocking every frontend poll.
- Ingestion permits are exercised through real synthetic workloads instead of remaining dead code.
- The public navigation contains only implemented surfaces.
