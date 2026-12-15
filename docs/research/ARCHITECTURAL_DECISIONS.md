# R&D architectural decisions

- **FIFO stays the production default.** The deterministic scheduling model found no benefit for the actual equal-reservation profiles. Hypothetical mixed estimates gained limited throughput at the cost of fairness or tail wait in some workloads. Reconsider only with matched optimized/native contention evidence, bounded bypass and explicit queue/cancellation invariants.
- **Keep connection ownership.** Bounded read-only reconciliation is a possible opt-in experiment for a concrete long-running operation. Persistent receipts do not make external side effects exactly-once. Never retry an unknown result.
- **Keep kernel facts separate from attribution.** Record post-drain cgroup counters and wait status, then classify only when typed evidence is sufficient. No wire changes on experimental grounds.
- **Do not silently raise MSRV or expand trust.** Remediate within the declared support envelope or document a focused decision. No heterogeneous enforcement until the native release gates are addressed.
