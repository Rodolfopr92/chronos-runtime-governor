# Native WebView monitor correction

**PASS** on exact draft PR head `8029175b6a76be319ec995442a3d6b3c5e76af04`. [Hosted Ubuntu 26.04 job](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337353/job/152388884900). The earlier [c04112a failure](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788496/job/152353355743) did not log the queued response; the [f71dc61 failure](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49498477350/job/152382552297) did not observe a queue in the live panel before the fixture deadline. Preserve both as historical failures.

The live panel refreshes every two seconds, equal to the authority's queue deadline. The fixture now connects the real WebView after the authority confirms the pending request. The initial poll sees the queue, then the test terminates one disposable holder and requires the queued job to complete, with one intentional failure for the terminated holder and full capacity recovery. It does not change the production admission deadline or strict worker policy. The production panel keeps the last authorized reading after a failed refresh, visibly stale alongside the error. Successful refresh replaces it, and deliberate monitor disconnect clears it.

Verified in the real native WebView: authorized connection, denied non-monitor operation, live completion count, queue visibility and successful handoff, stale display during a pause and fresh observation after resume, authority outage, credential rotation and new-generation counter reset, and authority survival after closing the desktop. Queue timings came from the same fixture client's monotonic clock, not internal authority tracing. This run is not a latency benchmark or a certification.

```text
native_monitor authorized_connection=1 read_only_denial=1 live_counter=1
native_monitor queue_frame=job pending_ms=30.4 visible_ms=79.5 release_ms=79.6 reply_ms=151.6 admission_timeouts_delta=0
native_monitor queue_visible=1 queued_job_completed=1 capacity_recovered=1
native_monitor stale=1 resume=1
native_monitor outage=1
native_monitor new_generation=1 rotated_credentials=1 reset=1
native_monitor live_counts=1 queue=1 stale=1 outage=1 rotated=1 reset=1 authority_survives_desktop=1 elapsed_seconds=23.893
```

Other exact-head runs at the time of this monitor check:

- [Reconcile archived CHRONOS baseline](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337327): success.
- [CHRONOS optimized matched latency](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337574): in_progress.
- [Strict native admission contention](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337328): in_progress.
- [Craft upstream CLI pilots](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337348): in_progress.
- [CHRONOS dependency evidence](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337457): success.
- [Chronos minimum Rust compatibility](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337411): success.
- [CHRONOS native shared monitor](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337353): success.
- [CHRONOS CI](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337422): success.

Local checks also passed: Python compile, diff whitespace check, all 7 frontend/static tests and the production frontend build. Earlier strict evidence and unresolved release issues are in the [preceding exact-head report](https://github.com/RodolfoPR92/chronos-runtime-governor/blob/4c41b713eca9a982d65bc23f76df5a21cc007942/docs/verification/FINAL_NATIVE_RESULTS_C04112A.md). No claim of final-head success for pending runs.
