# Scheduling experiment results

**Status: PARTIAL — executable model passed; strict native contention comparison not run.** Source anchor `2582be950ed62a62da9264cb58723842b0152beb`.

## Reproduce

`node scripts/experiments/simulate_workspace_admission.mjs > scheduling-model.json`. Dependency-free ECMAScript; the exploratory run used V8. Two exploratory V8 runs produced byte-identical compact JSON; compare canonical JSON by running the file twice. The simulator checks per-identity session ownership, capacity every tick, terminal accounting and drain. This is simulated optimized-engine activity, not a benchmark of an optimized Chronos build.

## Method and scope

Same seeded open-loop arrival trace for both policies (64-bit xorshift seed `0x4348524f4e4f53`); 12 identities, 120 logical seconds, 10 ms ticks. One application session per identity, at most eight accounted slots, 512 MiB estimated memory, 32 waiters and two seconds before queue timeout. A queued cancellation changes admission only, never cancels an already-executing job. Slow-reader lease extensions are modeled after execution returns reservations. The model does not implement the eight-session socket/listener envelope, Tokio wake ordering, I/O, class-governor permits, real staging, measured memory or kernel enforcement. Peak queue 10 therefore indicates model saturation, not proof that the production eight-session service can reach ten waiting clients. Equal profiles use the actual 192 MiB reservation; other scenarios use hypothetical fixed classes of 192/96/32 MiB. Selected low-reservation jobs run 12× longer in the overrun scenario; not a resource-limit experiment.

Completed within the 120-second window is the throughput numerator, excluding the drain. Execution duration is the supplied service time, separate from admission wait. Wait percentiles include admitted work only; maximum queue age includes timeouts and cancellations as a bounded starvation indicator. HOL ticks count eligible-tail observations behind a non-fitting head at least once on that tick, not bypass instances. Jain indices use (1) per-identity counts of completed jobs in the window and (2) per-identity ratios of completion to offered attempts. The second deliberately penalizes an oversubmitting caller; it is not a measure of unfair service by itself. [Jain, Chiu and Hawe](https://www.cs.wustl.edu/~jain/papers/ftp/fairness.pdf).

| Scenario | Completed in window FIFO → skip | Admission p95 ms | Admission p99 ms | Completion Jain | Actual skips |
|---|---:|---:|---:|---:|---:|
| Equal cost | 688 → 688 | 1750 → 1750 | 1800 → 1800 | .9999 → .9999 | 0 |
| Equal, slow reply consumers | 681 → 681 | 1750 → 1750 | 1820 → 1820 | .9961 → .9961 | 0 |
| Sustained mixed | 1265 → 1298 | 940 → 940 | 1060 → 1090 | .9483 → .9430 | 7 |
| One identity bursts | 1231 → 1233 | 970 → 980 | 1090 → 1100 | .9505 → .9504 | 4 |
| Idle/burst with queued cancellation | 583 → 611 | 960 → 950 | 1180 → 1120 | .9540 → .9344 | 45 |
| Mixed, service-time overruns | 982 → 1010 | 1430 → 1430 | 1730 → 1690 | .9598 → .9553 | 28 |

Sustained mixed reserved memory utilization moved 90.25% → 91.47%, occupied slot utilization 40.11% → 40.78%, and HOL ticks 8,825 → 8,473. Both overrunning scenarios saw two admission timeouts; in the idle/burst case 90 FIFO and 100 alternate requests were cancelled in the queue. Model assertions verify every offered attempt as completed, same-identity busy, queue-full, deadline or queued cancellation, and no leftover reservation. Per-identity percentile, execution distribution and rejection data are in [the JSON output](scheduling-model.json). No production pacing thresholds follow from these traces.

## Decision

Retain FIFO. Equal-reservation strict-profile behavior provides no opportunity for this alternative. The synthetic mixed gain (2.6%) trades away tail/fairness measures; burst-only throughput is almost unchanged. A bounded skip cannot promise not to delay the head: with 384 MiB held, a waiting 192 MiB job cannot run, but a 96 MiB tail fits. If one holder frees 192 MiB while that tail is still running, 224 MiB remains and the head fits. A simpler counterexample uses three running 128 MiB jobs (384 MiB held): without a tail, completion of one opens 256 MiB; with one 96 MiB tail it opens only 160 MiB and the 192 MiB head still waits. The skip counters do not predict that tail's finish time. Reconsider only after a real heterogeneous profile and reproducible native contention evidence; evaluate protected head reservations rather than promoting this simulation policy.
