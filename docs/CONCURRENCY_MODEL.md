# Concurrency model

## Separate pools

CHRONOS does not use one global lock.

- **HEAVY** has one permit because analytical compute, solvers, and local inference can each produce large transient memory spikes.
- **INGEST** has two permits because bounded ingestion jobs can safely overlap without blocking the analytical lane.

## Lifecycle

Every tracked job follows:

`queued → running → completed | failed | cancelled | timed_out`

Permit ownership is represented by `OwnedSemaphorePermit`. Dropping the permit releases capacity, including failure and cancellation paths.

## Backpressure

Permit acquisition is wrapped in a policy timeout. A workload that cannot enter the pool becomes `timed_out` rather than waiting forever.

## Cancellation

Each job receives a `CancellationToken`. Cancellation can interrupt both queue waiting and running tasks. The UI cannot mutate a permit directly.
