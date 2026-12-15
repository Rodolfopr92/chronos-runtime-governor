# Completion notification: exact results at 7d6760f2

Verified baseline: `7060068a5b176e5fa88baf9af05f3c3fa7ba9071`. Tested candidate: `7d6760f2c5e9e3879c586345a92abb4020af101c`. This is evidence for this revision, not its successors. The Linux eventfd path stays opt-in (`CHRONOS_CRAFT_COMPLETION_NOTIFY=1`); the default and wire protocol are unchanged. The only change from the first measured candidate `2ad2e22` was a FIFO fixture, not production code. See the [earlier ABBA result](COMPLETION_WAKE_AB_2AD2E22.md).

## Strict optimized ABBA: PASS

Actual GridCraft and MailCraft CLIs, Bubblewrap and delegated cgroup v2, Ubuntu runner x86-64 kernel 7.0.0-1020-azure, Rust 1.100.1. Same optimized upstream binaries; both sides enabled instrumentation. Baseline A uses the unchanged baseline authority (marker 0); candidate B uses the opt-in authority (marker 1). Each arm ran for 30 seconds. Pooled CLI latency uses inclusive quantiles across both applications within each arm. Authority wake latency is a separate metric (range of CSV and MIME medians).

| Arm | Completions | Jobs/s | CLI p50/p95/p99 ms | Ready → observed p50 ms | Authority CPU s | Peak RSS KiB / FDs / threads | Main-thread voluntary / involuntary switches | Cancel → CLI exit ms (Grid/Mail) |
|---|---:|---:|---|---|---:|---|---|---|
| A1 | 247 | 8.23 | 124.803 / 128.180 / 128.873 | 86.345–87.489 | 0.54 | 4008 / 21 / 8 | 2975 / 1 | 104.903 / 107.788 |
| B1 | 518 | 17.27 | 36.775 / 44.167 / 87.029 | 0.018–0.019 | 1.01 | 4052 / 24 / 8 | 2950 / 4 | 52.060 / 51.990 |
| B2 | 524 | 17.46 | 36.834 / 42.736 / 82.826 | 0.019 | 1.05 | 4012 / 23 / 8 | 2951 / 6 | 52.260 / 51.913 |
| A2 | 247 | 8.23 | 124.737 / 128.410 / 128.931 | 86.258–88.216 | 0.52 | 3992 / 22 / 8 | 2976 / 1 | 107.962 / 102.154 |

1,536 successes and no leftover worker groups, staging entries or runtime files. Active cancellation was acknowledged; explicit retry after Busy succeeded. More CPU was used per 30-second candidate arm alongside more than double the completions; this is not evidence of absolute CPU savings. The narrow fixture and two hosted replicates are not a general performance guarantee. No fairness conclusion from ABBA; FIFO is covered separately.

## Focused regressions and remaining limitations

- **PASS, FIFO:** The held-pair observation window increased from 650 to 850 ms to make the intended queue residency observable. No admission limit or 15% pass threshold changed. Observed dual-waiter fractions were 21.1%, 24.5%, 23.6%, 24.4% (5/30/120/600s). The 600s run recorded 680 admissions, 510 completions and 170 intentional failures, recovered all 8 slots and left zero worker groups.
- **PASS, monitoring under load:** Eight configured authorized CSV/MIME/DOCX roles, 512 completed jobs, 15/15 recovery reads successful. At eight sampled accepted Unix streams, Busy was observed twice for CAPS, twice for ADMISSION and once for STATE. Two other STATE probes returned Busy after a sample of zero; the FD sample and exchange are not atomic. No stale event crossed the harness threshold of 1.5 seconds. This does not imply guaranteed UI freshness or justify a new control listener.
- **PARTIAL, singleton:** The strict contender was denied while a live predecessor had a populated worker group; after graceful drain, replacement executed successfully. Earlier ordinary regression exercised deliberate incomplete drain. A contender arriving specifically during an already-incomplete **strict** drain was not witnessed.
- **PASS, standalone consumer:** SDK-only fixture exercised direct strict DOCX metadata, capability refusal, unavailable authority and active cancellation. Mock lost-reply case exercised unknown outcome, no automatic replay and explicit later distinct recovery. Separate real strict GridCraft and MailCraft cases also observed a lost terminal reply with one submission each, no duplicate execution and cleanup.
- **PASS, strict opt-in soak step:** 63 / 402 / 1,641 / 8,251 successful jobs (5 / 30 / 120 / 600 seconds), 10,357 total, no leftover worker groups. The upstream workflow itself failed its separate resource fixture.
- **FAIL, resource fixture:** Two concurrent Rust children emitted fragments into the same pipe; the captured log reads `QARES worker QARES worker cpu-child-startcpu-child-start` and the intact-line count failed. The same log reports CPU termination at 5,000,728 μs sampled, 5,006,286 μs final, 50 throttling periods and an unpopulated worker group. This establishes those specific observations, not a pass for the failed step or later unexecuted resource assertions. The follow-up `06971c3f62e11d5a239ac2430e33cfaf862b6292` makes the fixture emit each short marker with one formatted buffer/write; it changes neither service behavior nor assertions. Review its own workflow results separately.

## Workflow and reproducibility

| Workflow | Run | Conclusion |
|---|---|---|
| Reconcile archived CHRONOS baseline | [49617312862](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312862) | PASS |
| CHRONOS dependency evidence | [49617312850](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312850) | PASS |
| Strict Office mixed admission | [49617312803](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312803) | PASS |
| Chronos minimum Rust compatibility | [49617312852](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312852) | PASS |
| Strict monitoring under ordinary load | [49617312784](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312784) | PASS |
| CHRONOS native shared monitor | [49617312953](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312953) | PASS |
| CHRONOS CI | [49617312841](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312841) | PASS |
| Strict authority phase latency | [49617312979](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312979) | PASS |
| CHRONOS optimized matched latency | [49617312778](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312778) | PASS |
| Strict completion wake A/B | [49617312764](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312764) | PASS |
| Strict native admission contention | [49617312849](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312849) | PASS |
| Craft upstream CLI pilots | [49617312768](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312768) | FAIL (fixture marker interleaving; see below) |

Replay the exact workflow definitions and their scoped systemd commands from the tested SHA; in particular [strict ABBA logs](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312764/job/152802718408) and [upstream fault and soak logs](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312768/job/152802924336). The standalone fixture [documents exact commands](https://github.com/RodolfoPR92/chronos-runtime-governor/blob/7d6760f2c5e9e3879c586345a92abb4020af101c/docs/integration/WORKSPACE_SDK_CONSUMER_FIXTURE.md). Raw archives independently downloaded and checked with SHA-256:

| Archive | SHA-256 |
|---|---|
| [Matched ABBA](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312764/artifacts/16916633400) | `9d70e94bf2ab0ebd9fcc40efab65508d2b066b729da7e153301e6daa2aa9a488` |
| [FIFO](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312849/artifacts/16917237857) | `e2be328a3c557c4dae8b3971a8b11565bcffc1d754f3d8c3c24ae0d84e25b2e4` |
| [Eight-role load](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312784/artifacts/16917955572) | `0a0761f945e12a056ba45fa03e0674e76c4305138e280d352e697170ce5741d3` |
| [Actual CLI lost terminal and soak](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49617312768/artifacts/16919302233) | `55b2b0a6a40a91419fdc9d7bc1cf9a482484849f6b070e59b2f49356f0a6f7af` |

[Engineering lessons](https://github.com/RodolfoPR92/astra-engineering-lessons-skill/blob/45520713fc1d4d64f9800836ded32f8e3b77f172/references/chronos-rust-runtime-lifecycle.md). Workspace remained read-only and Chronos main stayed unchanged. No merge, release or deployment. Keep application-driven integration next, not a default-on change or a production certification.
