# Workspace scheduling research

**Source baseline:** `2582be950ed62a62da9264cb58723842b0152beb`. **Decision:** retain strict FIFO as production default. Bounded bypass is a research comparison only. Do not change existing admission limits or identity registration on this evidence.

## Question and hypothesis

When memory reservations are asymmetric, a blocked FIFO head can leave enough budget for later small work. A limited skip could reclaim some idle capacity. It must not be added on the strength of small-job throughput alone: overrunning small jobs can still delay the head after the skip budget is spent, and a bursty client may gain disproportionate access to short service opportunities. With uniform estimates, skipping cannot help at all.

## Source observation

- [Workspace admission](../../crates/chronos-core/src/workspace.rs) validates the estimate against the client's budget; synchronously reserves both client and workspace capacity; blocks fail-fast requests when a fair queue exists; makes only the queue head eligible; and bounds the queue to 32 with one queued request per client. The wait path checks cancellation/shutdown and expiry before admission. It waits without either the class permit or workspace reservation.
- [Craft service](../../integrations/craft/src/service.rs) adds one active session per configured application per submission, admission timeout of two seconds, an eight-session listener envelope, and an eight-slot / 512 MiB default workspace. An early service Busy rejection and an admitted job are different. Upload, internal workspace queueing, governor scheduling, worker runtime, and terminal delivery cannot be reconstructed from only a CLI’s submit-to-JOB timer.
- [Strict operation registry](../../integrations/craft/src/profiles.rs) sets both CSV and MIME to the same 192 MiB estimate. Only two can overlap by the 512 MiB admission budget even when slots are free. The 160 MiB hard worker-group ceiling is a different quantity. Later small requests do not exist with these production profiles. Do not change estimates for the purpose of making a benchmark backfill.

## Credible options

| Option | Fit for Chronos now |
|---|---|
| Strict FIFO | Arrival-order reasoning and bounded rejection are straightforward; deliberate head-of-line under heterogeneous estimates. Preserves no-bypass invariants and is the control. |
| Bounded bypass plus aging | Can use capacity a blocked head cannot use, but age/count limits on additional bypasses do not bound the duration of already-running later work. The model caps at two bypasses per head and stops new bypasses once that head has waited 200 ms. This is not a promised production threshold or true reservation-backed backfill. |
| EASY / conservative backfilling | Estimate a reservation time for the first queued job or for all queued jobs, respectively, and admit work that does not delay those reservations. Improvements depend on trustworthy duration bounds; parser class budgets are not precise runtime prediction. [Mu'alem, Feitelson and Weil](https://www.cs.umd.edu/~hollings/cs818z/s99/papers/feitelson.pdf). |
| Weighted fair service / deficit round robin | Useful with registered principals and meaningful weights. Packet-cost accounting does not directly transfer to long nonpreemptive jobs consuming concurrent memory and CPU. Deficit units and correction for estimate error need an explicit policy. [Shreedhar and Varghese](https://web.stanford.edu/class/ee384x/EE384X/papers/DRR.pdf). |
| Dominant Resource Fairness | Useful cross-resource comparison once independent resources and principals are measurable and enforceable. Shares depend on chosen resources and allocation horizon; a slot or memory estimate is not measured consumption. [Ghodsi et al.](https://www.usenix.org/conference/nsdi11/dominant-resource-fairness-fair-allocation-multiple-resource-types). |
| Bounded priority / aging / separate interactive budgets | May isolate offline batch work from UI tail latency; it also fragments capacity and makes identities and priority assignment part of authorization. Require real product SLO evidence, then measure starvation of low-priority work and idle reserved capacity before considering adoption. |

Per-app lane fairness applies to trusted, authority-configured names, not mutually hostile same-UID processes. Weights are unsafe as principal fairness unless a launcher binds identities to the real actors and prevents allocation by naming aliases.

## Next native experiment

Use at least four trusted test application identities with equal strict profiles, independent clients, and a single live authority in a delegated CI unit. Explicitly separate the eight-session listener ceiling from the workspace's effective two concurrent strict reservations and keep monitor traffic bounded. Synchronize a held pair, queue both peers, verify observed waiting and order, release holders, and prove peak waiting is nonzero and admission/rejection accounting closes. Swap which identities burst. For strict class comparison, measured admission should be captured at the authority rather than inferred from the client's upload interval. Use controlled feeder processes and tests that never cancel or modify unrelated work. Do not attempt native heterogeneous comparison until a real alternate fixed trusted profile has passed resource and failure gates.
