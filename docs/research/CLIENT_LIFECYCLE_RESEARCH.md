# Client lifecycle and explicit reconciliation

Source baseline: `2582be950ed62a62da9264cb58723842b0152beb`. The upstream pilots are finite CSV and MIME profiling commands, not normal graphical editor workflows. The authority is local and trusted; these observations are not a wider protocol security certification.

## Existing behavior and test claims

The service reserves a per-application session before v2 `READY`, writes the upload to an anonymous temporary file, rewinds only after all bytes arrive, then calls bounded FIFO admission. It publishes `JOB` after registration, and holds a cancellation guard for early transport return. Clients waiting for a v2 acceptance cannot infer execution solely from an EOF after the complete body; missing terminal responses after admission are also explicitly unknown. Monitor snapshots and a client-written cancel request are not terminal acknowledgements. See [service](../../integrations/craft/src/service.rs), [Linux SDK](../../crates/chronos-client/src/linux.rs), and the [CLI overlay](../../integrations/craft/pilots/profile.rs).

| Cutpoint | Classification and evidence |
| --- | --- |
| Active cancellation, Busy before body, fresh explicit invocation after acknowledged cancellation | PASS at the baseline by [strict pilot CI](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49439383087). |
| Server completed but final reply lost | PASS at baseline for both actual CLI pilots, [exact gate](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49439383087/job/152184574992#step:11:1). One execution, no replay. |
| Active upload owner disappears after admission | IMPLEMENTED, NOT EXECUTED: disposable test kills only its child pilot, without sending any cancel bytes; a supervisor fixture verifies real worker-group cleanup and a peer continues. |
| New explicit CLI invocation during clean service outage and following clean replacement | IMPLEMENTED, NOT EXECUTED: the same test checks unavailable result, fresh generation/credential and successful distinct input after rediscovery. Clean replacement is not the same as hard crash while the same client awaits a result. |
| Hard supervised replacement with active raw client | Existing narrow scenario: [raw socket supervision test](../../scripts/test_supervised_crash.py). Prior native CI verifies replacement/cleanup, rotation, and old-token rejection for that raw client; not live CLI reconnect or CLI unknown-outcome handling through process crash. |
| Before upload completes; mid-staging disconnect; awaiting admission; admitted yet not executed; simultaneous successful completion and real pilot cancel; crash before acceptance; live CLI around hard restart; partial terminal frames at CLI layer | UNVERIFIED in actual upstream CLIs. Some constituent SDK races and malformed-frame handling have unit coverage, not pilot integration evidence. |

The new experiment `scripts/test_craft_client_lifecycle.py GRID_CLI MAIL_CLI` must run only after existing locked Craft worker and pinned upstream pilot builds, through `scripts/test_craft_sandbox.sh` inside the exact delegated `chronos-ci-sandbox.service` unit. Retain its private synthetic fixtures and normal host limits. A post-admission disconnect in this deterministic fixture produces one server-side cancellation; the dead client receives no acknowledgement and this does not license client-side retry. Replace the service only after the first authority has drained, and invoke a **different** workload following explicit discovery. The held process tree is an isolated QA fixture; both real pilot peer/recovery profiles use the actual worker and strict policy. The script reports the tested SHA and per-app observations; it provides no production claims before execution.

## Is durable reconciliation worthwhile?

Hypothesis: short read-only profile calls benefit from current connection ownership (bounded staging and prompt cancellation on disconnect), while long output-producing jobs may benefit from an optional, bounded receipt that lets an explicitly reconnecting same-principal client reconcile an uncertain result without replaying it. [RFC 9110 §9.2.2](https://www.rfc-editor.org/rfc/rfc9110.html#name-idempotent-methods) is an analogy for conservative retry, not a specification for Chronos. [SQLite WAL](https://www.sqlite.org/wal.html) provides transaction and checkpoint behavior, not atomicity across a database and external side effects.

| Alternative | Resolves | Does not resolve / cost |
| --- | --- | --- |
| Connection-owned only | Simple local custody; disconnection requests cancellation; no durable payload | Client cannot recover a lost acknowledgement after execution. |
| Receipt returned with job ID | Explicit lookup if the caller received the ID | Cannot resolve lost receipt itself; authority restart requires durable mapping. |
| Client-generated, application-scoped idempotency key plus bounded terminal record | A fresh explicit lookup can find a retained result even if acceptance was lost | Cannot prove an external operation completed once across a crash unless its side effects and ledger are coupled. Define identity, mismatched-input rejection, generation/fence, expiry, and storage pressure behavior. |
| Retain terminal results only in memory, bounded by size and lifetime | Same-generation reconnect can recover a lost result without durable writes | Restart or eviction leaves unknown. |
| Persist bounded terminal metadata, not uploaded document bodies | Supports some cross-generation read-only reconciliation | SQLite/storage failures matter; write ordering and external effects remain critical. |

Decision: retain connection ownership. Revisit only for an actual long-running operation with defined output custody and recovery semantics. If piloted, add **lookup only** for retained matching keys; unknown, expired, conflicting, or incomplete entries must not produce silent replay. Design crash-cut tests around receipt issuance, result commit, receipt loss, credential rotation, expiry and ENOSPC before recommending a production protocol change. Preserve v1/v2 behavior in the meantime.

## Queued disconnect and late cancellation follow-up

At source base `a1c080e72dc06b75884262827a9bf53ed78e8a8c`, the strict workflow now adds both real CLI pilots to a queued-disconnect experiment. The two worker groups retain their reservations until the disconnected waiter is removed. The test records whether it timed out or was abandoned and asserts no admission at this cutpoint. It does not cover the race in which a reservation becomes available before removal. The lifecycle fixture also requests cancellation only after governor completion has been observed; the client must still return the matching successful terminal result whether its cancel write is sent or delivery is unknown. These follow-up trials are implemented and locally syntax-checked, not strict-verified until CI runs.
