# Final native monitor verification addendum

**8/8 hosted workflows passed** for exact draft PR head `8029175b6a76be319ec995442a3d6b3c5e76af04`. The historical reconciliation workflow validates earlier archived results, not newer code. [Live monitor phase-by-phase report](https://github.com/RodolfoPR92/chronos-runtime-governor/blob/3c576c33796cf52cabcaaf8af8bdb9905fd84947/docs/verification/NATIVE_MONITOR_RESULTS_8029175.md) and [preceding focused correction report](https://github.com/RodolfoPR92/chronos-runtime-governor/blob/4c41b713eca9a982d65bc23f76df5a21cc007942/docs/verification/FINAL_NATIVE_RESULTS_C04112A.md) preserve the previous failures and distinction between tested and untested paths.

- [Reconcile archived CHRONOS baseline](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337327): SUCCESS.
- [CHRONOS dependency evidence](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337457): SUCCESS.
- [Chronos minimum Rust compatibility](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337411): SUCCESS.
- [CHRONOS native shared monitor](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337353): SUCCESS.
- [CHRONOS CI](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337422): SUCCESS.
- [CHRONOS optimized matched latency](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337574): SUCCESS.
- [Strict native admission contention](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337328): SUCCESS.
- [Craft upstream CLI pilots](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337348): SUCCESS.

- **Native monitor:** The real WebView observed one queued request and verified that it completed, with admission reply at 151.6 ms from fixture submission and no admission timeout. Stale and resumed readings, service loss, new generation, credential rotation, counter reset and independent authority survival all passed. The test did not relax production policy.
- **Strict native FIFO:** 602.776 seconds, 169 rounds, 676 admitted (507 completed plus 169 intentional worker failures), peak two waiting, queue depth two for 18.53% of elapsed time. Each identity received 84–85 queued admissions; all eight slots recovered and zero worker groups remained. This is repeated contention, not an uninterrupted full queue.
- **Strict real CLI:** Both upstream clients reported `timeouts=0, abandoned=1` and no admission for the disconnected queued request. Multichunk upload reported `storage-full` before admission. The separate stability soak completed 6,170 operations across four tiers (4,905 in the ten-minute tier) with no unclassified submissions or worker groups left. Cumulative CPU termination used 5.014704 CPU seconds against a 5-second budget in that single trial.
- **Optimized A-B-B-A:** End-to-end client median ranges were 121.895–125.134 ms for baseline and 122.451–125.270 ms for candidate. Client phase measurements overlap; no speedup or attribution to authority internals is established.
- **Still unverified:** Direct worker input-copy/output-staging errno at the exact boundary; a real successful exit in the supervisor's over-budget observation race; full internal latency attribution; independent human security review. OOXML was not included. All-green CI is not production certification.

Draft PR #1 stays open. No merge, deployment, publication or main changes. [Case-study engineering lessons](https://github.com/RodolfoPR92/astra-engineering-lessons-skill/blob/a28bf82ece36e2a166ea2cb873e5b39af8debbd4/references/chronos-rust-runtime-lifecycle.md).

## Sanitized artifact measurements

Recalculated the ZIP SHA-256 values from the downloaded bytes and matched them against the hosted upload logs: [FIFO](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337328/artifacts/16859758800), [upstream strict](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337348/artifacts/16861514364), [release latency](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49500337574/artifacts/16861715366).

```json
{
  "archives": {
    "16859758800": "baabf48f897c8a1194999744cf6619bd4aa05e3addeaa7460bed785d56089632",
    "16861514364": "284008d25da73450f42fbd514d7fab01790ef74e46ff6504457602eb8baebf3c",
    "16861715366": "661888f8c209e9d1348e1b7bc4c2ac33ee6865b1db1fbb6abc3bd1c560d44876"
  },
  "soak": {
    "soak-120.json": {
      "totals": {
        "completed": 982
      },
      "unclassified_submissions": 0,
      "remaining_worker_groups": []
    },
    "soak-30.json": {
      "totals": {
        "completed": 243
      },
      "unclassified_submissions": 0,
      "remaining_worker_groups": []
    },
    "soak-5.json": {
      "totals": {
        "completed": 40
      },
      "unclassified_submissions": 0,
      "remaining_worker_groups": []
    },
    "soak-600.json": {
      "totals": {
        "completed": 4905
      },
      "unclassified_submissions": 0,
      "remaining_worker_groups": []
    }
  },
  "latency": {
    "sources": {
      "a": "47ed8aae66aaa69b81c7e549710682fe6ac6cb2f",
      "b": "8029175b6a76be319ec995442a3d6b3c5e76af04"
    },
    "median_ranges_client_ms": {
      "a": {
        "cli_start_to_job": [
          20.025,
          20.276
        ],
        "cli_job_to_exit": [
          101.596,
          104.84
        ],
        "cli_start_to_exit": [
          121.895,
          125.134
        ]
      },
      "b": {
        "cli_start_to_job": [
          20.064,
          20.247
        ],
        "cli_job_to_exit": [
          102.153,
          105.009
        ],
        "cli_start_to_exit": [
          122.451,
          125.27
        ]
      }
    }
  },
  "strict_cpu_us": 5014704,
  "fifo": {
    "seconds": 602.775945327,
    "rounds": 169,
    "depth_two_percent": 18.526495767746393,
    "counter": {
      "admitted": 676,
      "completed": 507,
      "intentional_failures": 169,
      "peak_waiting": 2,
      "max_wait_us_reported": 1205346
    },
    "slots_recovered": 8,
    "worker_cgroups_remaining": 0,
    "per_identity": {
      "grid-b": {
        "count": 85,
        "ms": {
          "50": 804.86,
          "95": 1220.62,
          "99": 1266.44,
          "100": 1266.44
        }
      },
      "mail-b": {
        "count": 85,
        "ms": {
          "50": 1109.36,
          "95": 1221.69,
          "99": 1268.93,
          "100": 1268.93
        }
      },
      "grid-a": {
        "count": 84,
        "ms": {
          "50": 805.43,
          "95": 1241.18,
          "99": 1266.67,
          "100": 1266.67
        }
      },
      "mail-a": {
        "count": 84,
        "ms": {
          "50": 802.57,
          "95": 1243.22,
          "99": 1268.29,
          "100": 1268.29
        }
      }
    }
  }
}
```
