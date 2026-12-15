# Completion wake and consumer integration: final exact-head evidence

- Accepted baseline: `7060068a5b176e5fa88baf9af05f3c3fa7ba9071`.
- Final tested draft: `06971c3f62e11d5a239ac2430e33cfaf862b6292` ([PR #1](https://github.com/RodolfoPR92/chronos-runtime-governor/pull/1)). `main` remains `a99d7effe98a99871b6e157a08406c832056e90b`. No merge, release or deployment.
- **12/12 hosted workflows passed**, including the resource fixture and 600-second strict CLI soak. The only successor change from [7d6760f](COMPLETION_WAKE_EXACT_RESULTS.md) preformats each short fixture marker before writing it to shared stderr; the assertion and resource policy are unchanged. The prior failure remains historical evidence.
- Keep `CHRONOS_CRAFT_COMPLETION_NOTIFY=1` opt-in. Default poll behavior and wire contract remain unchanged.

## Strict optimized ABBA (PASS)

Unmodified baseline authority in A, opt-in candidate in B, same optimized actual GridCraft and MailCraft CLIs, both traced, delegated cgroup v2 plus Bubblewrap. Each arm ran for 30 seconds. Client percentiles pool both applications inside each arm (inclusive quantiles). Ready → observed is the range of per-application authority medians. CPU and peaks sample the authority process; context-switch counts sample the authority main thread only.

| Arm | Completed | Jobs/s | Client p50/p95/p99 ms | Ready → observed p50 ms | Cancel → CLI exit ms (Grid/Mail) | CPU s | Peak RSS KiB / FDs / threads | Voluntary / involuntary switches |
|---|---:|---:|---|---|---|---:|---|---|
| A1 | 246 | 8.20 | 124.904 / 128.702 / 129.406 | 83.203–85.690 | 101.832 / 104.144 | 0.65 | 3912 / 21 / 8 | 2951 / 2 |
| B1 | 517 | 17.23 | 38.872 / 43.982 / 87.698 | 0.022 | 52.413 / 52.489 | 1.22 | 4000 / 23 / 8 | 2950 / 1 |
| B2 | 524 | 17.46 | 38.955 / 43.852 / 87.410 | 0.021 | 52.354 / 52.432 | 1.2 | 4068 / 23 / 8 | 2951 / 5 |
| A2 | 246 | 8.20 | 124.981 / 128.476 / 129.078 | 83.905–86.010 | 102.412 / 106.048 | 0.64 | 3976 / 21 / 8 | 2950 / 1 |

1,533 completions and zero remaining worker groups. The candidate ran more work and used more absolute CPU. The measured gain is specific to these small strict CLI jobs; it does not establish application-wide latency, saturation fairness, or a worst-case cancellation limit. Earlier exact results are preserved separately; the three runs reproduced the direction of improvement, not an identical effect size.

## Other exact-head outcomes

- **Resource fixture PASS:** The cumulative CPU trial returned typed `worker-cpu-budget`, with 5,004,329 μs charged (4,329 μs over budget in this trial), 50 throttled periods, unpopulated worker group and healthy peer. The full corrected resource step passed; this is not a worst-case overshoot bound.
- **Strict CLI soak PASS:** 65 / 425 / 1,706 / 8,538 successful jobs for 5/30/120/600 seconds (10,734 total). No worker groups remained. Actual GridCraft and MailCraft lost-terminal trials each saw exactly one submission, zero observed duplicate executions and successful peer work.
- **FIFO PASS:** the two-waiter residence fractions were 27.5%, 21.2%, 25.3%, 23.7% at 5/30/120/600 seconds, all above the unchanged 15% threshold. The 600-second tier recorded 664 admissions, 498 completions and 166 intentional failures, recovered all eight slots and left no worker cgroups.
- **Eight-role monitoring PASS within sampled scope:** 498 workload completions and two workload Busy outcomes; 15/15 recovery reads succeeded. CAPS and ADMISSION each returned Busy twice immediately after eight accepted Unix streams were sampled. The two STATE Busy replies followed zero-stream samples and were marked unrefreshed, not stale; the prior exact run separately captured one STATE Busy after eight sampled streams. FD samples are not atomic with probes, and neither run establishes guaranteed desktop freshness or justifies a separate control lane.
- **Strict singleton PARTIAL:** concurrent contender rejected with a live populated predecessor group, followed by clean supervised replacement. A contender arriving during an already-incomplete strict drain was not observed; the distinct ordinary deliberate-incomplete-drain fixture does not establish that strict ordering.
- **Workspace consumer PASS:** standalone SDK build, strict real DOCX inspection/discovery/capability refusal/authority unavailability and active cancellation; mock lost-reply path demonstrates Unknown, no automatic replay, and explicit later distinct recovery. The actual upstream lost-terminal tests above are separate. No Workspace modifications. [Standalone fixture and commands](https://github.com/RodolfoPR92/chronos-runtime-governor/blob/06971c3f62e11d5a239ac2430e33cfaf862b6292/docs/integration/WORKSPACE_SDK_CONSUMER_FIXTURE.md).

## Reproducibility and artifacts

Use the workflows at the exact tested commit. The [ABBA job log](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638042/job/152825404251) records commands, optimized-build setup and per-arm summaries; the [upstream job log](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638064/job/152825403992) records the scoped systemd commands and the fault and soak gates. Raw ABBA includes both source SHAs, compiler/runner data, binary hashes and arm/cancellation records.

| Artifact | ZIP SHA-256 | Verification |
|---|---|---|
| [strict-completion-wake-ab](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638042/artifacts/16920314808) | `fa0518c9b7ed70822fecd086dc40efb2331bcdf194ac4788f4f2401549b4ddcb` | Downloaded and verified |
| [strict-fifo-evidence](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638072/artifacts/16921131483) | `cb675f481e7daf34f54ce591907efa790516e62fc73d28f29bf9ecddd4dfd51b` | Downloaded and verified |
| [chronos-strict-evidence](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638064/artifacts/16922700045) | `cc496d354dca0b8922e29ad9a9f1c7df60617ebe119d761f7c05fb38166de939` | Downloaded and verified |
| [strict-representative-load](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638075/artifacts/16919921336) | `a492b6d7c713e23c9149716c9fe23dc0cec5454abba6514ea55ea9a380cb8221` | GitHub metadata |
| [strict-eight-role-capacity](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638075/artifacts/16919831600) | `9cf5c029fc366982973eac298d80f27706768d65f3efb7b3a07e48d333dd88a2` | Downloaded and verified |
| [strict-office-contention](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638119/artifacts/16920780545) | `1a7d3685f3e0755c13f9accd020ed5cf2081bb8b9390310e882005d26f5b7f4f` | GitHub metadata |

| Workflow | Run | Status |
|---|---|---|
| Reconcile archived CHRONOS baseline | [49623638036](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638036) | PASS |
| Strict monitoring under ordinary load | [49623638075](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638075) | PASS |
| CHRONOS native shared monitor | [49623638184](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638184) | PASS |
| Chronos minimum Rust compatibility | [49623638177](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638177) | PASS |
| Strict Office mixed admission | [49623638119](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638119) | PASS |
| CHRONOS dependency evidence | [49623638051](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638051) | PASS |
| CHRONOS CI | [49623638095](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638095) | PASS |
| Craft upstream CLI pilots | [49623638064](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638064) | PASS |
| Strict native admission contention | [49623638072](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638072) | PASS |
| CHRONOS optimized matched latency | [49623638074](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638074) | PASS |
| Strict authority phase latency | [49623638046](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638046) | PASS |
| Strict completion wake A/B | [49623638042](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49623638042) | PASS |

[Engineering lessons (immutable)](https://github.com/RodolfoPR92/astra-engineering-lessons-skill/blob/45520713fc1d4d64f9800836ded32f8e3b77f172/references/chronos-rust-runtime-lifecycle.md). Further Chronos development should follow concrete consumer requirements. This is not production certification or a substitute for independent human security review.
