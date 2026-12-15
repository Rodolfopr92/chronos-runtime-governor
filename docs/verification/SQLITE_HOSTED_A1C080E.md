# Hosted SQLite verification at a1c080e

Exact tested source: `a1c080e72dc06b75884262827a9bf53ed78e8a8c`, verified as the still-draft, unmerged [PR #1](https://github.com/RodolfoPR92/chronos-runtime-governor/pull/1) head. Supplements the [local upgrade and MSRV experiment](SQLITE_MSRV_EXPERIMENT_A1C080E.md). This evidence-only addendum does not change the PR.

| Gate | Result |
|---|---|
| [CHRONOS CI](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49461637882) | PASS, all five jobs, including ordinary desktop, delegated Linux and real SQLite ENOSPC. WAL transaction recovery: errno 28, SQLITE_FULL, 12 ms test report. Checkpoint recovery: 271,952 B before, 0 B after, 10 ms, disposable 4 MiB tmpfs. |
| [Actual strict upstream Craft pilots](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49461637849) | PASS, including resource enforcement, client lifecycle, real upload ENOSPC before admission and progressive soak. Submitted job rows, admitted totals and terminal completions reconcile: 41 / 243 / 976 / 4,896 at 5 / 30 / 120 / 600 s, total 6,156. Zero unclassified submissions, remaining worker groups or pending admission peak. Still stability, not saturation. |
| [Dependency evidence](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49461637892) | PASS for evidence collection. RustSec DB `e38d1f9528843c0beafa140dfd9f646e74728dec`, cargo-audit 0.23.0: zero vulnerability matches in each Rust lockfile. Root retains 7 unmaintained, 1 unsound and 4 yanked warnings; Craft retains 1 unmaintained warning. npm nonproduction inventory has 3 affected development entries (1 moderate, 2 critical); npm production-only has 0. |
| [Historical reconciliation](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49461637902) | PASS, not new performance evidence. |
| [Native shared monitor](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49461637842/job/152259876974) | FAIL gate; strict startup probe failed before WebView observations. This is the same failure message as the previous candidate, not proof of the same root cause. No fallback counted. |

Downloaded CI ZIPs and independently matched SHA-256: [strict artifact 16844187218](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49461637849/artifacts/16844187218) `2e0e67b828aa08385b2d6536d0832639767669cdf654b8c976500b2653952f52`; [dependency artifact 16842636778](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49461637892/artifacts/16842636778) `138d9e669d21c0c4ab86823c2999a13c222ebef97772cc019f2efc5603831330`.

SQLite remediation is verified on the draft; this is not a release sign-off. Native desktop at minimum Rust 1.89 remains unverified; ordinary native CI used the pinned 1.100.1. No merge, deployment or scheduler changes.
