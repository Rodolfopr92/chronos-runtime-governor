# Architecture

CHRONOS is split into four explicit authority layers:

1. **React presentation** expresses user intent and renders snapshots.
2. **Typed Tauri IPC** constrains the renderer to named commands and DTOs.
3. **`chronos-core`** owns policy, permits, job lifecycle, cancellation, system sampling, and storage diagnostics.
4. **Local machine resources** remain behind Rust authority.

```mermaid
flowchart LR
    UI[React observer console] -->|typed commands| IPC[Tauri command boundary]
    IPC --> GOV[CHRONOS governor]
    GOV --> H[HEAVY pool: 1]
    GOV --> I[INGEST pool: 2]
    H --> WORK[Analytical and AI workloads]
    I --> LOAD[Ingestion workloads]
    IPC --> HEALTH[Health service]
    IPC --> SAMPLE[Background system sampler]
    HEALTH --> DB[(SQLite authority)]
    HEALTH --> VAULT[(Parquet evidence vault)]
```

The browser-only demo mirrors the interaction model but does not claim native authority. The README and interface label it clearly as simulation.
