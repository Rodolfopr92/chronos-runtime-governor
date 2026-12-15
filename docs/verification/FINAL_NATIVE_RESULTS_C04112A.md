# Focused native correction: final-head evidence

Baseline `47ed8aae66aaa69b81c7e549710682fe6ac6cb2f`; current draft head `c04112af746a4a2089a55b6463b2b8eb5e696878`. All results in this document come from checks selected for that head; the historical reconciliation checks archived data rather than retesting the historical source. [Prior candidate report and history](https://github.com/RodolfoPR92/chronos-runtime-governor/blob/2ed8c24a6e20634c965829390fa5e898040202d8/docs/verification/FINAL_NATIVE_RESULTS_16442A5.md).

| Workflow | Status |
| --- | --- |
| [Ordinary CI (five jobs)](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788318) | PASS |
| [Native monitor](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788496) | FAIL |
| [Strict upstream Craft pilots](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788326) | PASS |
| [Strict native FIFO](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788463) | PASS |
| [Optimized A-B-B-A](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788427) | PASS |
| [Dependency scans](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788642) | PASS |
| [Compiler floors](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788586) | PASS |
| [Historical reconciliation](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788329) | PASS |

## Acceptance and scope

- **Verification infrastructure — FIXED AND VERIFIED for shell syntax, strict startup and native WebDriver readiness; FAIL for the full monitor gate.** All ordinary jobs passed, including Bash syntax and the native visible-window active/queued close test. The earlier incident of no visible window did not recur here; root cause remains unproven. The strict authority started. The live WebView opened, connected, displayed the first completed job, and observed one queued request; the monitor-scoped identity was denied CSV. The queued fixture then read a response that failed its expected `JOB` frame assertion. The harness did not log the terminal frame, so timeout versus another rejection is not established. Stale data, service replacement, credential rotation/reset, recovery and monitor close independence were not reached on this run. [Failing exact job](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788496/job/152353355743). Next isolated diagnostic: record a sanitized response kind and monotonic timestamps for enqueue, UI observation, thaw and next frame; distinguish queue rendering from post-thaw execution without extending the production admission deadline.
- **Queued disconnect — FIXED AND VERIFIED for observed close before admission.** Both actual CLIs reported one abandonment, zero timeouts and no admission for the disconnected request. The valid write-half-closed peer was admitted before the production deadline and reservations recovered. The brief race before transport close becomes observable remains possible; the deterministic priority case does not prove instantaneous detection for simultaneous release and disconnect.
- **Supervisor ordering — PARTIAL.** Final CPU accounting is checked before group removal/release; deadline decisions distinguish observed timing from inferred child exit. Unit policy coverage includes exact/over threshold, late observation and unavailable accounting. Exact strict CPU and wall failures yielded typed codes and subsequent peer success, including legacy generic behavior. The 5-second CPU case used 5.018012 CPU-seconds in this trial, not a worst-case bound. This does not independently reproduce a real successful child exit after exceeding a limit in the observation gap.
- **Typed SDK example — PASS.** Ordinary CI executed the opted-in example against a socket fixture; legacy strict upstream clients passed. Typed completion is distinct from failure/cancellation; no automatic fallback or replay.
- **Storage — PARTIAL.** Exact strict run filled the upload staging filesystem, recorded errno 28, returned explicit multi-chunk `storage-full` with zero admissions and passed a fresh job after recovery. SDK write-error/queued-rejection path has a socket regression. Direct errno at worker input-copy and output-staging boundaries remains unverified.
- **600-second contention — PASS.** 604.071 seconds and 166 held-pair rounds. 664 admitted, 498 completed, 166 intentional failures. Peak queue depth two; depth two occupied 18.11% of elapsed time. There were 82–84 queued admissions per identity and client submit-to-JOB maximum 1,261.07 ms. All eight slots recovered and no worker cgroup remained. This is repeated contention, not continuous saturation. Separately, actual upstream stability soak: 6,229 successful jobs over four tiers, 4,955 in the 600-second tier; zero unclassified submissions and zero remaining worker groups.
- **Optimized A-B-B-A experiment — PASS; latency causality PARTIAL.** The candidate median across workload/identity slices was about 20 ms from client start to JOB and 102–105 ms from JOB to exit; the candidate end-to-end medians ranged 122.619–125.363 ms versus baseline 124.090–126.352 ms. Same runner and same CLI builds, four 30-second arms; overlap and limited replication do not justify an optimization claim. These client boundaries do not break down post-admission timing by authority internals.
- **Dependencies — PASS for the exact scans.** Zero vulnerability matches in both Rust lockfiles and both npm views. Rust informational warnings remain; scanner cleanliness is not a human security audit.
- **OOXML — BLOCKED** on the open monitor P0 gate. No prototype was added. **Independent human review — BLOCKED** pending a reviewer. [Engineering lessons review branch evidence](https://github.com/RodolfoPR92/astra-engineering-lessons-skill/blob/6673ac807a5112b70056f91f18528a76571cb0a2/references/chronos-rust-runtime-lifecycle.md).

Keep [PR #1](https://github.com/RodolfoPR92/chronos-runtime-governor/pull/1) draft for independent review. Nothing was merged, deployed or published. This is not a passed release gate.

## Retained sanitized measurements

Artifact SHA-256 digests were recalculated from the downloaded ZIP bytes and match the hosted upload logs. [Archive 16854657385](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788642/artifacts/16854657385) · [Archive 16855253364](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788463/artifacts/16855253364) · [Archive 16855429940](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788326/artifacts/16855429940) · [Archive 16855726716](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49489788427/artifacts/16855726716)

```json
{
  "archives": {
    "16854657385": "1fcfb588e581489da313cddbeaad065c7381aea16e734a3369b3192298a46cf7",
    "16855253364": "26f5200c413490c0eb9aec4915fac11f16406b13f5b85caf7cd130a76837d2b9",
    "16855429940": "b34e0e09f7ab100d12dbced72296c186f869c3972497986e461544f09ecb3de0",
    "16855726716": "df0c4430d284471c8be79b50a9dcdad937bdae3d4a9abcf756d4bf4113a6b266"
  },
  "soak": {
    "soak-120.json": {
      "totals": {
        "completed": 988
      },
      "unclassified_submissions": 0,
      "remaining_worker_groups": []
    },
    "soak-30.json": {
      "totals": {
        "completed": 247
      },
      "unclassified_submissions": 0,
      "remaining_worker_groups": []
    },
    "soak-5.json": {
      "totals": {
        "completed": 39
      },
      "unclassified_submissions": 0,
      "remaining_worker_groups": []
    },
    "soak-600.json": {
      "totals": {
        "completed": 4955
      },
      "unclassified_submissions": 0,
      "remaining_worker_groups": []
    }
  },
  "latency": {
    "sources": {
      "a": "47ed8aae66aaa69b81c7e549710682fe6ac6cb2f",
      "b": "c04112af746a4a2089a55b6463b2b8eb5e696878"
    },
    "median_ranges_client_ms": {
      "a": {
        "cli_start_to_job": [
          20.037,
          20.243
        ],
        "cli_job_to_exit": [
          104.091,
          106.007
        ],
        "cli_start_to_exit": [
          124.09,
          126.352
        ]
      },
      "b": {
        "cli_start_to_job": [
          19.961,
          20.241
        ],
        "cli_job_to_exit": [
          102.488,
          105.282
        ],
        "cli_start_to_exit": [
          122.619,
          125.363
        ]
      }
    }
  },
  "limits": [
    {
      "fixture": "oom!",
      "expected_and_observed_status": "FAILED execution",
      "job_to_observed_reservation_recovery_us": 111635,
      "same_authority_peer_completed": true,
      "cpu_us": 90806
    },
    {
      "fixture": "addr",
      "expected_and_observed_status": "FAILED execution",
      "job_to_observed_reservation_recovery_us": 110815,
      "same_authority_peer_completed": true,
      "cpu_us": 4214
    },
    {
      "fixture": "cpu!",
      "expected_and_observed_status": "FAILED worker-cpu-budget",
      "job_to_observed_reservation_recovery_us": 5104338,
      "same_authority_peer_completed": true,
      "cpu_us": 5018012
    },
    {
      "fixture": "pids",
      "expected_and_observed_status": "FAILED execution",
      "job_to_observed_reservation_recovery_us": 110878,
      "same_authority_peer_completed": true,
      "cpu_us": 14078
    },
    {
      "fixture": "wall",
      "expected_and_observed_status": "FAILED worker-wall-deadline",
      "job_to_observed_reservation_recovery_us": 10089920,
      "same_authority_peer_completed": true,
      "cpu_us": 4429
    },
    {
      "fixture": "wall",
      "expected_and_observed_status": "FAILED execution",
      "job_to_observed_reservation_recovery_us": 10098053,
      "same_authority_peer_completed": true,
      "cpu_us": 4607
    },
    {
      "fixture": "out!",
      "expected_and_observed_status": "FAILED",
      "job_to_observed_reservation_recovery_us": 111021,
      "same_authority_peer_completed": true,
      "cpu_us": 4730
    }
  ],
  "scanners": {
    "npm-all.json": {
      "info": 0,
      "low": 0,
      "moderate": 0,
      "high": 0,
      "critical": 0,
      "total": 0
    },
    "npm-production.json": {
      "info": 0,
      "low": 0,
      "moderate": 0,
      "high": 0,
      "critical": 0,
      "total": 0
    },
    "rust-craft.json": {
      "count": 0,
      "warnings": {
        "unmaintained": 1
      }
    },
    "rust-root.json": {
      "count": 0,
      "warnings": {
        "unmaintained": 7,
        "unsound": 1,
        "yanked": 4
      }
    }
  },
  "fifo": {
    "seconds": 604.070928828,
    "rounds": 166,
    "depth_two_percent": 18.112061809078178,
    "counter": {
      "admitted": 664,
      "completed": 498,
      "intentional_failures": 166,
      "peak_waiting": 2,
      "max_wait_us_reported": 1193718
    },
    "slots_recovered": 8,
    "worker_cgroups_remaining": 0,
    "per_identity": {
      "grid-b": {
        "count": 83,
        "ms": {
          "50": 809.38,
          "95": 1219.72,
          "99": 1260.38,
          "100": 1260.38
        }
      },
      "mail-b": {
        "count": 84,
        "ms": {
          "50": 804.78,
          "95": 1219.53,
          "99": 1246.7,
          "100": 1246.7
        }
      },
      "grid-a": {
        "count": 83,
        "ms": {
          "50": 1093.21,
          "95": 1220.5,
          "99": 1261.07,
          "100": 1261.07
        }
      },
      "mail-a": {
        "count": 82,
        "ms": {
          "50": 804.9,
          "95": 1215.08,
          "99": 1257.53,
          "100": 1257.53
        }
      }
    }
  }
}
```
