# Strict production-profile resource failure attribution

Status at design: IMPLEMENTED, NOT EXECUTED on a delegated runner. The observer and fixed test-only worker are injected into a disposable source archive; they are not part of the shipped worker or authority. The historical smaller-group kernel tests are a separate result, not evidence for these profiles.

## Question and method

Can a strict worker hit the **existing** resource limits, fail one operation and relinquish its entire group before Chronos reports the capacity free? The hypothesis is that production limits suffice, but a terminal status alone cannot identify the cause. We preserve the existing wire contract and observe three independent layers: production-path branch or wrapper status, cgroup-local raw counters captured after populated=0 and before removal, and a bounded, independent client's admission/terminal/capacity observations. This avoids altering production classification based on unproven assumptions.

| Case | Fixed experiment | Minimum evidence |
| --- | --- | --- |
| Memory | Three processes independently touch 64 MiB each; each stays under its 128 MiB address-space setting | Local OOM and OOM-kill counters increment for the 160 MiB group; failure and successful unrelated job |
| Address space | One process attempts to reserve 144 MiB without writing pages | Actual inherited 128 MiB `/proc/self/limits` value and fallible allocation denied; no group OOM kill. Allocation denial is not a captured errno |
| Cumulative CPU and rate | Three bounded CPU consumers within one worker group, none expected to individually reach five CPU seconds | Supervisor actually takes its five-second group-budget branch; final usage overshoot and CFS throttling recorded; both children actually started |
| Tasks | Repeat bounded spawn in one fixture until task denial, then reap spawned children | Raw EAGAIN and `pids.events`; neither alone establishes a cause for an arbitrary job |
| Wall | Sleep for at most twelve seconds | Ten-second supervisor branch, not a kernel deadline or CPU exhaustion |
| Input/output | V2 over-limit header only, then separate 1025-byte output fixture | Structured size rejection before any upload; attempted limit crossing, wrapper status and 1024-byte staging readback |
| Recovery | Real MailCraft operation via the service on the same authority after each CSV fixture | Correct parsed synthetic MIME profile, all 8 slots and 512 estimated MiB available, group absent |

The 512 MiB figure is an admission estimate, not measured RSS. Timings distinguish group creation age, supervisor trigger relative to worker spawn and outer client observation. Report these separate clocks, not an invented precise detection-to-kill interval. The job-to-reservation-observation duration is an upper bound on observed recovery. The peer runs after the fault on the same authority; this is not proof of concurrent peer latency nor sustained load. External watchdog and transient delegated cgroup must remain active throughout; do not run the fixtures directly on a workstation. No trusted fallback is allowed.

## Source reading and decision

The strict authority creates anonymous staging files, creates a dedicated subgroup, runs the trusted launcher, enters Bubblewrap, applies per-process rlimits, polls cgroup CPU and elapsed wall time, reaps the wrapper, then kills/drains the subgroup. When empty, it samples the opt-in resource observation and removes the cgroup before returning from the synchronous worker closure. Adapter/governor cleanup then ends the reservation and the service sends the terminal frame. The typed SDK currently exposes generic execution failure for these cases. Cancellation and wall/CPU checks can beat observing a concurrently terminated worker; a wrapper can transform the inner exit signal into an exit code. A test-only branch and counter observation can establish which branch ran under controlled conditions, not prove arbitrary real-world causal order.

Production decision: keep the v1/v2 taxonomy unchanged. If ongoing evidence supports an extension, make only explicit supervisor decisions typed first, preserve wrapper status and local raw observations as separate fields with missingness, and keep external SIGKILL/generic execution failure ambiguous without corroboration. OOM counters can be emitted for another member, `oom_kill` is not equivalent to local-limit enforcement, and a task-cap rejection may be recovered by the worker. Throttling denotes quota activity rather than cumulative budget failure. See [kernel cgroup v2 documentation](https://docs.kernel.org/admin-guide/cgroup-v2.html) and [Linux rlimit semantics](https://man7.org/linux/man-pages/man2/getrlimit.2.html).

## Hosted recipe

Execute from the candidate commit's repository root. Build with the verified exact repo pin; create the archive with `git archive HEAD | tar -x -C "$overlay"` in a newly created runner-temp directory, then:

```bash
python3 scripts/test_strict_profile_limits.py prepare-overlay "$overlay"
CARGO_TARGET_DIR="$overlay/target" cargo build --locked \
  --manifest-path "$overlay/integrations/craft/Cargo.toml" \
  --bin chronos-craft-service --bin chronos-craft-worker
sudo systemd-run --unit=chronos-ci-sandbox --wait --pipe --collect \
  --property=Delegate=yes --property=User="$(id -un)" --property=KillMode=control-group \
  --property=MemoryMax=640M --property=MemorySwapMax=0 --property=TasksMax=96 --property=CPUQuota=200% \
  --property=RuntimeMaxSec=100 --working-directory="$PWD" \
  /bin/bash "$PWD/scripts/test_craft_sandbox.sh" \
  python3 "$PWD/scripts/test_strict_profile_limits.py" run \
  "$overlay/target/debug/chronos-craft-service" "$overlay/target/debug/chronos-craft-worker" \
  "$RUNNER_TEMP/strict-profile-limits.json"
```

The fixture checks the delegated unit name and CPU affinity and the existing service runs its namespace startup probe. Retain the JSON and exact-head job log after execution; no PASS if either build or execution is skipped.

### Test observer correction

The worker's real file-size rlimit applies to every writable regular descriptor. A local controlled `prlimit --fsize=1024:1024` subprocess failed writing stderr to an already-full disposable regular file and succeeded with a pipe. Keep worker stdout as a regular file under the production limit; the separate test evidence observer drains stderr through a pipe into a bounded file outside the worker limit. This corrects a fixture artifact, not a production ceiling. Strict result still requires hosted execution.

## Successful-exit boundary and reservation ownership

For the wall limit, the production supervisor uses monotonic observation of the
successful direct-child status, not an inferred kernel exit timestamp. An
otherwise successful child first observed at or after the wall limit is
rejected, even if scheduler delay obscured the true exit time. A timely observed
exit does not imply a timely group drain: the host still owns and holds the
admission reservation through descendant cleanup and final group CPU sampling.
The group must be empty before measuring final usage, and final accounting must
succeed before an OK is possible. Drain time is not added to the direct child's
wall observation; it still delays terminal delivery and reservation release.
A stuck group can delay cleanup; no timeout turns this into a successful release.

The strict regression now adds bounded `over` and `late` fixtures. A one-shot
observer gate in the **test-only archived authority** ensures the production
poll loop's first status read sees an actual successful wrapper exit. Neither
resource limits nor production classification code are modified. The worker
returns a valid profile with exit 0 after either three processes each accrue
185 CPU ticks (100 Hz verified by the harness, each process below its five-second
RLIMIT_CPU) or after waiting 10.15 seconds with negligible CPU. The tests require
a typed terminal denial, the expected independent final kernel accounting,
empty worker groups, restored reservations, and a subsequent unrelated success.
Until the delegated runner completes, source/build validation alone is not
strict execution evidence.
