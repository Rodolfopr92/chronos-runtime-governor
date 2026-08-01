# Extraction notes

CHRONOS was extracted from private internal prototypes and rebuilt as a standalone public showcase.

The public repository preserves only the reusable engineering ideas:

- bounded HEAVY and INGEST workload pools;
- queue timeouts and backpressure;
- cancellation and failure-safe permit release;
- typed Tauri IPC;
- background system sampling;
- read-only health polling separated from persisted snapshots;
- redacted storage diagnostics.

No private product modules, customer data, local paths, or internal repository names are required to understand or run the project.
