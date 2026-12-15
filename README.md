<p align="center">
  <img src="docs/assets/chronos-hero.svg" width="100%" alt="CHRONOS Runtime Governor">
</p>

# CHRONOS Runtime Governor

[![CHRONOS CI](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/workflows/ci.yml/badge.svg)](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/workflows/ci.yml)


**A standalone, local-first runtime control plane for analytical and AI workloads on memory-constrained workstations.**

CHRONOS is an engineering showcase. It exists to make one capability immediately inspectable: deciding **which work may run, when it may run, how it is observed, and how the system recovers when work fails or is cancelled**.

<p align="center">
  <img src="docs/assets/dashboard.png" width="100%" alt="CHRONOS dashboard">
</p>

## What an observer can verify

| Capability | Evidence |
|---|---|
| Rust async concurrency | Tokio semaphores, broadcast events, cancellation tokens |
| Backpressure | Configurable capacities and queue timeouts |
| Failure safety | RAII permit release on completion, failure, timeout, and cancellation |
| Full-stack boundary design | React → typed Tauri IPC → Rust authority |
| Native observability | Background CPU and memory sampling |
| Data discipline | Read-only polling separated from persisted metrics |
| Storage diagnostics | SQLite integrity, WAL, row counts, Vault file aggregation |
| Product communication | Interactive browser demo, reviewer guide, architecture docs |

## The 30-second model

```mermaid
flowchart LR
    A[User intent] --> B[Typed IPC]
    B --> C{CHRONOS policy}
    C -->|1 permit| D[HEAVY]
    C -->|2 permits| E[INGEST]
    D --> F[Analytics · AI · solvers]
    E --> G[CSV · XLSX · Parquet]
    C --> H[Job ledger · cancellation · events]
```

- **HEAVY** serializes high-memory analytical and inference work.
- **INGEST** allows two bounded ingestion jobs to overlap.
- Queue timeouts prevent indefinite waiting.
- Cancellation stops queued work and requests cooperative cancellation of blocking jobs; capacity is reclaimed when work exits.
- Native admission bounds active jobs to 256; the default pools remain 1 HEAVY and 2 INGEST.
- Fast telemetry is independent of cached storage diagnostics. Storage maintenance is serialized and governed.
- The renderer never owns permits or direct storage access.

## Run the interactive no-install demo

```bash
python3 -m http.server 8080 --directory demo
```

Open `http://localhost:8080`, run the contention demo, and cancel a workload. This surface is explicitly labeled **browser simulation**.

## Run the native application

Requirements: the pinned Rust toolchain in `rust-toolchain.toml`, Node.js 20+, and the platform prerequisites for Tauri 2. With the tested Linux lockfiles, the component floors are Rust 1.80 for the standalone client SDK, 1.85 for the core, 1.88 for the desktop, and 1.95 for the separate Craft workspace. The default toolchain pin is not the minimum for every component.

```bash
npm install
npm run tauri:dev
```

The native app uses the real Rust governor, operating-system sampling, SQLite health diagnostics, and local Vault inspection. See [core stabilization](docs/CORE_STABILIZATION.md) for regression tests, verification evidence and limits. Memory hints and workspace reservations are estimates, not hard OS resource ceilings.
See the [release test plan](docs/RELEASE_TEST_PLAN.md) for reproducible checks and remaining rollout gates.

## Repository map

```text
crates/chronos-core/       reusable Rust governor and diagnostics
apps/desktop/src/          React observer console
apps/desktop/src-tauri/    trusted Tauri command boundary
demo/                      zero-install interactive simulation
docs/                      architecture, decisions, lineage, reviewer guide
scripts/                   repository validation
```

## Tests that matter

The Rust tests target behavior rather than decorative coverage:

- HEAVY jobs serialize;
- two INGEST jobs run concurrently;
- a third INGEST job queues;
- queue timeout reaches a terminal state;
- cancellation releases capacity;
- failed workloads release capacity;
- storage diagnostics redact absolute local paths.

```bash
cargo test --locked --workspace
npm test
python3 scripts/validate_repository.py
```

## Lineage and extraction

CHRONOS was extracted from private internal prototypes and rebuilt as an independent showcase with no product-specific modules required. See [`docs/EXTRACTION_NOTES.md`](docs/EXTRACTION_NOTES.md).

## Status

**v0.1.0 showcase foundation.** The architecture and demonstration path are complete enough for public technical review. Signed release binaries, priority scheduling, and long-run benchmark reports remain roadmap work.

## Purpose

This is not a commercial product listing. It is a focused proof of systems capability by **Rodolfo P. Rodrigues**.
