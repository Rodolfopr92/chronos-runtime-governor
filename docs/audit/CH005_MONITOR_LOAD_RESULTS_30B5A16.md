# CH-005: monitoring under ordinary strict workspace load

**Verdict: retain the session cap.** This run found no control-plane unavailability with four ordinary authenticated clients, two equally sized worker reservations, and sequential read-only polling. It did not hold all eight listener slots or sustain a nonempty queue during the probe samples. CH-005 is measured for this operating point, not closed for listener saturation or longer real work.

Exact tested draft source `30b5a16b4d561aa7d4fe8540a1384433f61083a4`; previous audited code `027e25b2d97d2bef74b5e4a0bf510df72416de8d` was green in all ten prior workflows. The successor contains only the benchmark, its workflow and methodology, with no production code or cap changes. [Method](https://github.com/RodolfoPR92/chronos-runtime-governor/blob/30b5a16b4d561aa7d4fe8540a1384433f61083a4/docs/audit/CH005_MONITOR_LOAD_METHOD.md) · [Hosted benchmark job](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49596786110/job/152728850697) PASS · [raw ZIP](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49596786110/artifacts/16907027525), 15,830 bytes. Recomputed ZIP SHA-256 matched `06a7443f06b9182f7d0051b8d29554d45a2fac65558d3c4a2852e07a48c7e5ff`. Artifact source matched exact commit, kernel `7.0.0-1020-azure`.

## Control response and outcomes

All 141 scheduled probes returned valid responses: 21 idle and 120 loaded (47 each of STATE / CAPS / ADMISSION). Protocol Busy, timeout, transport and invalid replies were each zero. Recovery read 15/15 valid snapshots across all five arms. Each row is `p50 / p95 / p99 / max` client-observed end-to-end in milliseconds. Small samples make p99 equal to max; not a production tail estimate. Connection median under load was about 0.04–0.05 ms; authenticated exchange includes server accept and reply, not isolated authentication overhead.

| Arm | Probes per operation | STATE | CAPS | ADMISSION |
|---|---:|---|---|---|
| Idle | 7 | 5.726 / 9.502 / 9.502 / 9.502 | 9.952 / 10.053 / 10.053 / 10.053 | 10.176 / 10.199 / 10.199 / 10.199 |
| On 1 | 20 | 5.390 / 9.562 / 9.933 / 9.933 | 9.982 / 10.030 / 10.050 / 10.050 | 10.122 / 10.177 / 10.198 / 10.198 |
| On 2 | 20 | 6.004 / 10.198 / 10.345 / 10.345 | 9.970 / 10.056 / 10.159 / 10.159 | 10.117 / 10.225 / 10.406 / 10.406 |

Idle window recorded 4.526 s from start to last poll; nominal window 5 s. Loaded windows lasted 15.069–15.110 s, including the last job finishing.

## Job and resource accounting

| Arm | Jobs | Jobs/s | Job p50 / p95 / p99 / max ms | Peak queued | Maximum admission wait | Unit CPU s | Authority RSS KiB / FDs / threads |
|---|---:|---:|---|---:|---:|---:|---|
| Off 1 | 542 | 35.878 | 111.952 / 113.051 / 114.117 / 128.635 | 2 | 16.293 ms | 6.024 | 4104 / 23 / 11 |
| On 1 | 541 | 35.805 | 111.975 / 113.059 / 119.829 / 159.144 | 2 | 46.324 ms | 6.008 | 4104 / 23 / 10 |
| On 2 | 540 | 35.835 | 111.969 / 113.094 / 128.026 / 143.122 | 2 | 30.864 ms | 6.039 | 4176 / 23 / 10 |
| Off 2 | 542 | 35.890 | 111.953 / 113.086 / 114.230 / 133.950 | 2 | 21.522 ms | 6.071 | 3984 / 25 / 10 |

2,165 jobs completed with validated results, zero unknown, rejected, timed-out or abandoned jobs. Each client completed 135–136 jobs per loaded arm. All arms drained and restored eight slots / 512 MiB with zero surviving worker groups. No unit CPU throttling, max-memory or OOM event. Unit memory peak was 21,905,408 bytes cumulatively; not an isolated per-arm or worker peak. The observed polling arms averaged 35.820 jobs/s vs 35.884 without (~0.18% lower), nearly identical medians and wider job tails in the polling arms. Two short repeats cannot establish a causal overhead or worst-case bound.

Each loaded arm's high-water mark reached two queued requests, but 0/40 sampled loaded ADMISSION probes saw a nonzero queue. This is transient contention, not sustained concurrent queue occupation demonstrated at probe time. If longer real workloads expose repeated Busy or stale monitoring, measure authenticated polling during persistently occupied workspace queues under an agreed control availability target before considering a narrower policy change.

## Other checks on this revision

The dedicated monitor-load benchmark passed; the separately launched [ordinary CI desktop smoke job](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49596784719/job/152728846620) failed because the desktop process did not exit within 20 seconds after the close test. Four other jobs in that workflow passed. This fixture-only commit did not modify the desktop or smoke script; one timeout is not enough to diagnose cause or classify it as flaky. No blanket exact-head CI-green claim. The benchmark result does not depend on the desktop smoke test.
