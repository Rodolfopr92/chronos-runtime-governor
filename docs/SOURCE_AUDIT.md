# Source audit and extraction map

The standalone repository was derived from the CHRONOS material available in the Saturno backend/frontend repomix and its documented Omphalos provenance.

| Source capability | Standalone destination | Extraction treatment |
|---|---|---|
| `protocols/chronos/permits.rs` | `crates/chronos-core/src/governor.rs` | Generalized capacities and timeouts; added job lifecycle, cancellation, events, retention, and adversarial tests |
| `protocols/chronos/system_stats.rs` | `crates/chronos-core/src/sampler.rs` | Moved sampling into a background cache so frontend polling does not block for CPU deltas |
| `protocols/chronos/nest_health.rs` | `crates/chronos-core/src/health.rs` | Replaced Saturno paths/LibSQL with standalone SQLite paths; redacted local paths; retained integrity, WAL, Vault, metrics, and benchmark concepts |
| `commands/chronos.rs` | `apps/desktop/src-tauri/src/lib.rs` | Reduced to a small typed command surface with no arbitrary SQL/filesystem capability |
| CHRONOS React panels | `apps/desktop/src/App.tsx` | Rebuilt as an observer console with implemented workload lab, job ledger, health, performance, and architecture surfaces |
| Unwired INGEST permit | Synthetic ingestion workloads | Exercised directly so observers can verify pool concurrency |
| Initial health write-on-mount defect | Read-only `health_snapshot` | Persistence occurs only through `record_health_snapshot` |

No other Saturno modules are required to understand or run the showcase.
