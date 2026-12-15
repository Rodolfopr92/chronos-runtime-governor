# Native baseline closure and heterogeneous workload increment

## Accepted starting evidence

Source: `8029175b6a76be319ec995442a3d6b3c5e76af04`. [Exact-revision archive and verified artifact hashes](https://github.com/RodolfoPR92/chronos-runtime-governor/blob/4313d4a5365f9e6a666c12a84dc5ba38654c7519/docs/verification/FINAL_NATIVE_ADDENDUM_8029175.md).

- All eight hosted workflows passed at that revision. Live monitor admitted the visible queued fixture in 151.6 ms from client submission, with no timeout; the lifecycle assertions include stale and resumed observations, outage, rotated credentials, counter reset, and independent authority ownership.
- Both upstream clients abandoned their pending request before admission with no timeout in the ordered trial; that does not exercise simultaneous release and disconnect.
- 602.776 seconds of repeated held-pair native contention: 676 admitted, 507 completed, 169 intentional failures; all eight slots recovered, zero groups left. Queue depth two occupied 18.53% of the run. This is not continuous saturation.
- The upstream stability soak had 6,170 completed operations across four tiers (4,905 in the 600-second tier), no unclassified outcomes and zero worker groups remaining. Multi-chunk upload ENOSPC was explicit; worker-boundary errno was not the same evidence.
- The independently inspected optimized ABBA artifact contained 988 successes, with medians around 125 ms end to end. Candidate start-to-JOB ~20.18 ms, JOB-to-exit ~104.58 ms and mean charged CPU ~6.57 ms are different measurement domains, not additive authority timings. No clear speedup was established.

The original native window startup failure (run [49478087540](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49478087540/job/152314506298)) did not recur in the accepted exact revision. An initialization race is plausible, not established as cause. Do not rewrite it as a verified product defect or a verified fix.

See [future backend capability boundaries](../research/FUTURE_BACKEND_BOUNDARIES.md). No additional backend is implemented by that report.

## Increment implementation and status before hosted execution

- Concurrent release/close uses a rendezvous with both real upstream CLI pilots. The fixture distinguishes abandonment from a job registered then cancelled, including the core's pending versus running cancellation counters, and verifies clean budget and a fresh peer operation. See [race contract](../research/CAPACITY_RECLAMATION_CLIENT_RACE.md).
- The strict resource overlay defers only observation in the two targeted trials so a real child exits successfully with valid output after crossing the CPU or observed wall budget. The existing supervisor must reject that result. The direct-child execution bound and descendant-drain ownership are separate; charged cumulative CPU is checked after drain. See [resource attribution](../research/RESOURCE_FAILURE_ATTRIBUTION.md).
- Strict 4 MiB tmpfs coverage validates phase-specific kernel ENOSPC at input copy and stdout write; the protocol retains generic execution classification. The trusted worker's checked stdout path returned the reserved ENOSPC status when run against local `/dev/full`; that narrower check is not evidence of cgroup cleanup or tmpfs input-copy failure.
- [Authority tracing](../research/AUTHORITY_PHASE_LATENCY.md) records separate authority and worker timings under explicit opt-in, plus matched optimized trace-off/on/on/off workflows. No wakeup or architecture optimization is claimed. Separate capability requests and actual parser duration inside Bubblewrap are not directly timed.
- [Strict OOXML](STRICT_OFFICE_PHASE_C.md) adds a separate package inspector and a dedicated v2 scope. No default CSV/MIME scope or existing ceilings were changed. Office's 320 MiB reservation is distinct from its 160 MiB kernel memory cap. The mixed fixture tests FIFO head-of-line blocking instead of adding weighted scheduling. Known legacy wire operations retain their behavior. The Rust SDK enables the new enum variants only with its additive opt-in ooxml feature. The default API retains exhaustive CSV/MIME matching for unchanged upstream consumers.
- Locked local Core/SDK, Craft and Office tests passed, as did all-target Clippy for SDK/Craft/Office on pinned Rust 1.100.1, shell/Python/YAML syntax and diff hygiene. Office/Craft dependency resolution did not replace any previously locked Craft package version. Local library tests do not substitute for strict native execution.
- Hosted strict regressions, resource/disk evidence, timings, mixed workload and fresh advisory scans are pending. Audit results and raw-artifact links are recorded separately against the actual tested source, not inferred from these local checks.

The first hosted candidate failed unchanged upstream GridCraft compilation because the OOXML enum variant was initially unconditional. The Office run passed the workload assertions but failed telemetry reconciliation; its input included the strict startup probe. The follow-up uses an SDK feature opt-in, and starts Office telemetry at the READY boundary. The result artifact is written before accounting assertions so future failures preserve diagnostic counts.
