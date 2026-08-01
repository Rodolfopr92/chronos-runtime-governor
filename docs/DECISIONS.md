# Engineering decisions

## ADR-001: separate HEAVY and INGEST pools

One global semaphore creates false contention. CHRONOS separates workload classes whose memory and I/O profiles differ.

## ADR-002: renderer is observational

The frontend can request, cancel, and display. It cannot allocate permits, execute SQL, inspect arbitrary paths, or sample the operating system directly.

## ADR-003: sample in the background

CPU deltas require time between refreshes. The sampler runs outside command polling and caches snapshots.

## ADR-004: read and persist are separate operations

Continuous UI polling must not create database writes. A historical metric row is written only after an explicit record action.

## ADR-005: browser demo is clearly labeled simulation

A public observer should be able to understand the behavior without compiling Rust, while the repository remains honest about which environment owns real authority.
