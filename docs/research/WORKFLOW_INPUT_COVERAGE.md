# CH-006: workflow input coverage

Audited revision `9fb8b7ba9a7209df98fa2dccaeb3f3fc75d1f056`. The finding is stale verification coverage, not a runtime failure. PR filters must include every **mutable checkout input** used by the workflow. Leave external pinned source, immutable baseline revisions and fixed artifact IDs to workflow changes. Keep docs-only edits from triggering expensive special jobs.

| Workflow | Mutable inputs and transitive evidence |
|---|---|
| `ci.yml` | Unfiltered PR; ordinary Rust/desktop/Node, native GUI and sandbox jobs, JS/demo, benchmarks, storage and crash tests, and repository/script checks. No filter change. |
| `craft-pilots.yml` | SDK/core, root manifests/lock, compiler pin, Craft and newly linked Office package, overlays and pilot lock checker, delegated sandbox script, actual CLI lifecycle, crash/recovery, profile limits, staging ENOSPC and strict soak scripts. Worker recovery also supplies helpers imported by several runners. |
| `dependency-evidence.yml` | All three Rust lockfiles and manifests (root and member), npm root/desktop manifests and lock, verified toolchain declaration/helper. Manifests can alter source/resolution validity without lock edits; filter now notices them. |
| `matched-latency.yml` | Mutable candidate Rust SDK/core/Craft/Office and root manifest/lock, toolchain helper and pin, upstream overlay/lock checker, delegated wrapper, candidate soak harness copied to both sides, and A-B-B-A driver. Historical baseline and upstream repo revisions are immutable pins in the workflow. |
| `native-shared-monitor.yml` | Desktop full subtree, root JS manifest and lock, Rust SDK/core/Craft/Office and root manifest/lock, pin/helper, monitor runner and diagnostics, sandbox wrapper, FIFO overlay generator and worker recovery helpers imported directly/indirectly. |
| `rust-compatibility.yml` | Root Cargo configuration, member manifests/source/locks, desktop native subtree, compiler environment. Explicit compiler versions are in the workflow; rust-toolchain change also triggers compatibility evidence rather than silently skipping. |
| `strict-admission.yml` | Root Cargo configuration, all Cargo lockfiles, SDK/core, Craft/Office, fixed FIFO script + worker recovery helper, sandbox and compiler helper/pin. |
| `strict-authority-latency.yml` | Candidate Rust SDK/core/Craft/Office, root lock/manifest, toolchain verification helper/pin, upstream overlay and lock checker, delegated wrapper and soak runner, not just service.rs. |
| `strict-office.yml` | SDK/core/Craft/Office, root manifest/lock and pinned compiler/helper, OOXML contention driver, sandbox and worker-recovery/soak telemetry imports. |
| `verify-baseline-evidence.yml` | Reconciliation script and workflow. It reads fixed historical artifact 16833862422, not candidate Rust or JS; no filter change. |

Manual dispatch and exact-head checkout rules are unchanged. Filters do not guarantee dispatch if GitHub cannot present a filter input in a truncated changed-file list; the ordinary unfiltered PR gate is still the broad safety net. Inspect exact SHA and job presence, not merely a green check summary. See [GitHub trigger/path filter semantics](https://docs.github.com/en/actions/writing-workflows/workflow-syntax-for-github-actions#git-diff-comparisons).

## Optional engineering tools

Registry snapshot: proptest 1.12.0 declares Rust 1.88; Loom 0.7.3 declares 1.73; cargo-fuzz 0.13.2 has no declared registry MSRV but its target workflow requires nightly; cargo-mutants 27.1.0 declares 1.88. These are tool or manifest minima, not a locked transitive-closure build or benchmark. Keep Rust 1.100.1 pinned for the ordinary release gates. No tools or production dependencies were installed into Chronos.

| Tool | Fit and footprint | Proposed action |
|---|---|---|
| [proptest](https://github.com/proptest-rs/proptest) | Test-only crate and lock edges; its generator/shrinker helps check invariants over scheduler admissions, cancellation traces and typed frame handling. Default dependency features can be narrowed only after inspecting required APIs. As a dev dependency it could affect older locked-toolchain tests, especially SDK 1.80. | Prefer seeded standard-library/oracle tests first; if insufficient, trial in an independent test-only workspace or scope to a 1.95 component. Preserve failing seeds, no runtime link. |
| [Loom](https://github.com/tokio-rs/loom) | Test-only scheduler plus alternate concurrency primitives; explores bounded modeled interleavings, not real cgroup/process behavior. State-space cost grows quickly; the model can omit relevant behavior. | Prototype one small lease/terminal model; do not swap the production runtime or infer proof of Tokio/systemd behavior. |
| [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) | Separate libFuzzer workflow targets with nightly and sanitizer instrumentation on supported runners; time, platform and toolchain costs exceed ordinary unit tests. No production dependency needed if harness lives outside production workspaces. | Defer adoption; consider isolated bounded benign parser-invariant fuzzing only under an explicit defensive scope, without vulnerability reproduction or exploit development. Keep nightly off the release workflow. |
| [cargo-mutants](https://mutants.rs/) | External Cargo tool; repeatedly tests code mutations, potentially expensive. No manifest changes required merely to invoke it. Scores are not proof of correctness, and equivalent mutants may remain. | Trial a small deterministic SDK/queue module, not the native integration suite. Record mutants tested, surviving, timed out, and wall time before considering scheduled use. |

Prefer adding targeted deterministic tests for findings first. Revisit a new test dependency only when its reduction in blind spots outweighs compatibility, CI time and supply-chain cost.
