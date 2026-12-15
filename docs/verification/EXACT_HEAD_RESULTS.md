# Exact-head final verification

This is a documentation-only evidence branch. The source that was verified and remains on draft PR #1 is `4395ef60bff8eabc2d21fc1ac791c6b98345dd5e`; the starting revision was `54cb7fd50e1737f9371918fc15e7bfc65c166381`. Tested with Rust 1.100.1. These results supersede pending execution labels in the pre-run plan, not the historical records.

- **PASS:** [exact-head native CI, attempt 2](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49429151486/attempts/2), including the ordinary suites (80 unique tests, zero final ordinary failures), Clippy, release tests and example benchmarks, storage fault, real GUI, and strict integration. The [first X11 attempt](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49429151486/job/152149414707) timed out waiting for a window; a [same-SHA rerun](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49429151486/job/152151930086) passed real window startup and close, active/queued shutdown, deadline and restart. That remains an observed flake.
- **PASS:** [strict cgroup job](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49429151486/job/152149414797) for both application crash directions, descendant drain, supervised restart, legacy/current protocol tests and measured small-group OOM, CPU throttling and task limit. Short mixed benchmark: 24 worker observations, longest server admission wait 198,192 μs, peak worker-group charged memory 11,431,936 bytes.
- **PASS:** [real upstream CLI pilot](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49429151488). Both pinned local upstream builds exercised one strict authority, with an acknowledged active cancellation, Busy before admission, and one explicit successful retry per CLI.
- **PASS:** Real SQLite/WAL ENOSPC on a named 4 MiB tmpfs in the VM and [hosted CI](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49429151486/job/152152008706). Typed SQLite DiskFull; no partial metric pair; all 240 seeded rows remained and one explicit retry added exactly one pair.

## Strict sustained workloads

[Verified JSON artifact](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49429151488/artifacts/16828379601) · [committed machine-readable summary](strict-soak-summary.json). ZIP SHA-256: `574f52b397650e2431301ae7fb0074cafd8c527af2949a187f407faf888b3060`.

| Tier | Completed | GridCraft | MailCraft | Admission timeouts |
| --- | ---: | ---: | ---: | ---: |
| 5 s | 41 | 22 | 19 | 0 |
| 30 s | 247 | 125 | 122 | 0 |
| 120 s | 988 | 494 | 494 | 0 |
| 600 s | 4,953 | 2,477 | 2,476 | 0 |

Across all tiers, 6,229 submitted/admitted jobs produced matching results; zero failures, cancellations, rejections, unknown outcomes, or admission timeouts. No duplicate terminal results, retained worker groups, or runtime/staging leftovers. All eight reservations and 512 MiB of estimated-workspace budget returned after each tier. The 600-second tier had p95 end-to-end of 128.327 ms for GridCraft and 128.354 ms for MailCraft, 5.5 MiB peak authority RSS, and 1.883 MiB peak charged memory of one worker group. The reported CLI acceptance latency includes process startup and upload; server queue depth stayed zero under this workload. No production latency guarantee.

## Corrections, blockers and judgment

Initial hosted fixture failures were corrected: serialized the cgroup tests sharing one parent and used a v2 admission observer while retaining legacy data sessions. CI now asserts the actual compiler pin and lockfile hashes. No dependency update, merge, deployment, licensing, or upstream repo change.

**Keep the PR draft.** RustSec matched six advisories in the root lockfile and one in the Craft lockfile (shared SQLite advisory); npm flagged six entries in the full development/build tree and zero in its `--omit=dev` view. These are advisory matches, not demonstrated reachability. Open cases: other real-CLI cancellation/disconnect/restart cutpoints, live native monitor lifecycle, daemon staging/output ENOSPC and checkpoint while still full, production-profile exhaustion/overshoot and typed failure attribution, and professional review of deployment beyond trusted same-UID assumptions. See [the matrix](TEST_EXECUTION_MATRIX.md) and [defensive review](SECURITY_REVIEW.md) for scope. Two early fixture failures were fixed; the transient first X11 failure remains documented. A green functional run is not security certification.
