# Source audit

The standalone repository was reconstructed from private internal runtime-governance prototypes.

| Public component | Extraction treatment |
|---|---|
| `crates/chronos-core/src/governor.rs` | Isolated admission control, job lifecycle, cancellation, and event broadcasting |
| `crates/chronos-core/src/health.rs` | Replaced product-specific storage paths with standalone SQLite and Vault demonstrations; redacted local paths |
| `crates/chronos-core/src/sampler.rs` | Retained background CPU and memory sampling behind a public snapshot type |
| `apps/desktop/src-tauri/src/lib.rs` | Reduced the trusted boundary to explicit CHRONOS commands |
| `apps/desktop/src/` | Rebuilt as an observer console rather than a product dashboard |

No private modules are needed to compile, test, understand, or demonstrate CHRONOS.
