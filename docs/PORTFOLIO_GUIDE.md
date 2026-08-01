# Five-minute reviewer guide

## Minute 1: understand the claim

Open the README and dashboard screenshot. CHRONOS is a runtime governor, not a generic monitoring dashboard.

## Minute 2: inspect the core

Read `crates/chronos-core/src/governor.rs`:

- configurable pools;
- async permit acquisition;
- timeout and cancellation;
- retained job ledger;
- event broadcast;
- tests for serialization, concurrency, timeout, cancellation, and failure cleanup.

## Minute 3: inspect the trust boundary

Read `apps/desktop/src-tauri/src/lib.rs` and `apps/desktop/src/api.ts`.
The renderer invokes typed commands. Rust owns storage, system metrics, and permits.

## Minute 4: run the no-install demo

```bash
python3 -m http.server 8080 --directory demo
```

Launch contention and cancel a running workload.

## Minute 5: inspect the evidence

- `docs/CONCURRENCY_MODEL.md`
- `docs/EXTRACTION_NOTES.md`
- `crates/chronos-core/src/health.rs`
- `.github/workflows/ci.yml`
