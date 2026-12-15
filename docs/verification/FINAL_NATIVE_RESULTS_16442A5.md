# Native correction results: 16442a5

Baseline: `47ed8aae66aaa69b81c7e549710682fe6ac6cb2f`. Tested source: `16442a53b50c517f1d2a40ef7bfdad82b066a37f`. Hosted Ubuntu 26.04 x86_64, Rust 1.100.1 for ordinary jobs, separate compiler-floor workflow. Later test-harness-only commit `c04112af746a4a2089a55b6463b2b8eb5e696878` requires its own monitor result; the following results are explicitly not that revision's run.

| Evidence | Result |
| --- | --- |
| [Ordinary five-job CI (compiled SDK consumer, shell syntax, native window active/queued close)](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419287) | PASS |
| [Native live monitor](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419320) | FAIL before WebView session |
| [Strict upstream pilots, faults, storage, stability soak](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419304) | PASS |
| [Four-identity FIFO contention](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419319) | PASS |
| [Matched optimized A-B-B-A timing](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419353) | PASS |
| [Minimum Rust](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419291) | PASS |
| [Dependency inventory collection](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419334) | PASS (collection, not a cleanliness claim) |
| [Historical evidence reconciliation](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419312) | PASS |

- Queued disconnection: both actual CLIs reported `timeouts=0, abandoned=1`, no admission for the disconnected request, and valid half-closed peer received capacity. A transport close not yet observed can still race admission; no instantaneous guarantee.
- Supervisor: host strict trials exercise typed cumulative CPU/wall and legacy compatibility, plus generic classifications for ambiguous observations. The final-observation policy regression covers late success/accounting boundaries; do not infer the precise instant of child exit or claim an independently measured successful-exit-over-budget kernel race.
- Storage: real multi-chunk upload wrote one page then obtained definitive `storage-full` with zero admissions; SDK socketpair regression covers write failure followed by an explicit terminal rejection. Worker input-copy/output ENOSPC location is not directly attributable from the test; partial.
- Desktop: visible window and active/queued close passed; the preceding no-window incident was not reproduced, so its cause is unproven. The monitor namespace preflight and strict authority startup passed, with monitor scope denying CSV. WebView was not opened: tauri-driver logged a backend connection refusal while `GET /status` closed without a reply. The later test-only change adds bounded readiness handling; it does not manufacture a passing GUI assertion.
- FIFO: 600.196 seconds, 171 held-pair rounds, 684 admitted = 513 completed + 171 intentional failures, peak two waiting, depth two for 18.71% of elapsed time, 85–86 queued admissions per identity, all 8 slots reclaimed and no worker cgroups left. These are repeated bounded contention rounds, not uninterrupted saturation. Maximum client-measured submit→JOB was 1,303.29 ms; authority admission counter max was 1,194.387 ms, with a different timing boundary.
- Optimized A-B-B-A: same upstream CLI binaries, four 30-second arms on the same runner. Candidate workload medians were about 20 ms before JOB and 103–105 ms after JOB, with end-to-end medians overlapping the baseline. These are observed at the client; they do not isolate the polling interval or demonstrate an optimization.
- OOXML deferred while P0 monitor remains unverified. Independent human security review remains outstanding. Nothing was merged or deployed.

## Permanent sanitized measurements

The three archived ZIP SHA-256 values below were recalculated from downloaded bytes and matched the upload logs. Raw archives: [16852293471](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419353/artifacts/16852293471), [16853986440](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419319/artifacts/16853986440), [16855060563](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49484419304/artifacts/16855060563). The summary intentionally excludes document payloads, credential data, runner paths and job identifiers.

```json
{
  "fifo": {
    "revision": "16442a53b50c517f1d2a40ef7bfdad82b066a37f",
    "seconds_requested": 600,
    "elapsed_seconds": 600.1962124510001,
    "rounds": 171,
    "counter": {
      "admitted": 684,
      "completed": 513,
      "intentional_failures": 171,
      "peak_waiting": 2,
      "max_wait_us_reported": 1194387
    },
    "slots_recovered": 8,
    "worker_cgroups_remaining": 0,
    "per_identity": {
      "grid-b": {
        "queued_admissions": 85,
        "admission_ms": {
          "50": 805.18,
          "95": 1220.18,
          "99": 1303.29,
          "100": 1303.29
        }
      },
      "mail-b": {
        "queued_admissions": 86,
        "admission_ms": {
          "50": 802.9,
          "95": 1257.99,
          "99": 1264.95,
          "100": 1264.95
        }
      },
      "grid-a": {
        "queued_admissions": 86,
        "admission_ms": {
          "50": 804.25,
          "95": 1221.76,
          "99": 1265.59,
          "100": 1265.59
        }
      },
      "mail-a": {
        "queued_admissions": 85,
        "admission_ms": {
          "50": 1108.32,
          "95": 1218.27,
          "99": 1264.61,
          "100": 1264.61
        }
      }
    },
    "depth_two_ms": 112310.79000000007,
    "depth_two_percent": 18.71234567465204
  },
  "latency_median_ranges_ms": {
    "a": {
      "cli_start_to_job": [
        20.072,
        20.24
      ],
      "cli_job_to_exit": [
        102.982,
        105.603
      ],
      "cli_start_to_exit": [
        123.208,
        125.806
      ]
    },
    "b": {
      "cli_start_to_job": [
        20.101,
        20.246
      ],
      "cli_job_to_exit": [
        102.794,
        105.209
      ],
      "cli_start_to_exit": [
        122.83,
        125.098
      ]
    }
  },
  "strict_profile_trials": [
    {
      "fixture": "oom!",
      "status": "FAILED execution",
      "peer": true,
      "cpu": 91320,
      "recovery_us": 110909
    },
    {
      "fixture": "addr",
      "status": "FAILED execution",
      "peer": true,
      "cpu": 5074,
      "recovery_us": 110980
    },
    {
      "fixture": "cpu!",
      "status": "FAILED worker-cpu-budget",
      "peer": true,
      "cpu": 5008057,
      "recovery_us": 5105705
    },
    {
      "fixture": "pids",
      "status": "FAILED execution",
      "peer": true,
      "cpu": 15334,
      "recovery_us": 111098
    },
    {
      "fixture": "wall",
      "status": "FAILED worker-wall-deadline",
      "peer": true,
      "cpu": 5393,
      "recovery_us": 10096520
    },
    {
      "fixture": "wall",
      "status": "FAILED execution",
      "peer": true,
      "cpu": 5402,
      "recovery_us": 10096265
    },
    {
      "fixture": "out!",
      "status": "FAILED",
      "peer": true,
      "cpu": 5504,
      "recovery_us": 111376
    }
  ],
  "soak_completed": {
    "5": 39,
    "30": 244,
    "120": 984,
    "600": 4913
  },
  "archives": [
    {
      "id": 16852293471,
      "run": 49484419353,
      "sha256": "d49e1bc9b35dae6b65431d09eb38a16fdf6f862c35d98f150555c8ea434e6638"
    },
    {
      "id": 16853986440,
      "run": 49484419319,
      "sha256": "0f531f5a09ee9bb30414ea6f30f2e8108a3d4086c51dd0c1f3c869428598f29a"
    },
    {
      "id": 16855060563,
      "run": 49484419304,
      "sha256": "2647b5991c0ec7545173369be1402380808041583e43bc7b83e42d3b80803da3"
    }
  ]
}
```
