# Stronger verification and quality gates

[Workflow dependency and tool matrix](../research/WORKFLOW_INPUT_COVERAGE.md) covers the ten workflows plus proptest, Loom, cargo-fuzz and cargo-mutants with compatibility and footprint tradeoffs. Cloc, Clippy, Rustfmt, ShellCheck, actionlint, Python syntax, Ruff 0.15.12 (`check --select F scripts`, passed) and TypeScript checking were exercised. The checkout still has no new test framework dependency. Tempfile was already locked; its existing dev edge moved to ordinary core for atomic writes and adds one existing-package edge to the independent Craft lockfile.

| Requested tool / technique | Execution and adoption decision |
|---|---|
| proptest | Not installed. Seeded bounded scheduler trace runs in the existing Node test runner; add shrinking only when the input vocabulary merits it. Do not import it into the Rust 1.80 SDK by default. |
| Loom | Not run. Real synchronized Tokio run/drain regressions are present; no separate model mapping established yet. State transition model requires its own evidence and maintenance. |
| cargo-fuzz | Not run; no nightly/libFuzzer toolchain in pinned release environment. Start with a bounded test-only parser corpus on a separate runner once ownership, budget and crash triage are defined. No exploit development or security boundary bypass testing. |
| cargo-mutants | Not installed; manually executed two narrow behavioral mutations, not a broad mutation campaign. Avoid multiplying expensive native runs. |
| cargo-llvm-cov | No coverage percentage claimed unless the matching instrumentation/LLVM exporter is executed. Coverage is a gap-finding tool, not proof. |
| Miri | Not run; separate nightly Miri component required. Consider pure admission counters/types once a curated test subset is established; it cannot verify delegated kernel behavior. |
| Dependency/license | Lockfile diff and targeted primary-source tooling/license review; dedicated exact PR inventory performs the normal security scan. Successful scanner execution is not advisory-free status. |

Fast checks: format, compiler, Clippy, targeted ordinary suites, JS/TypeScript build, shell and Python checks, exact deadline tests. PR checks: changed-path-triggered real platform/CLI/Office verification, native GUI, dependency and compatibility gates. Deep checks: bounded parser corpus, concurrency model, bounded mutation of ownership/deadline transitions, real fault injection, adversarial design review and contention. Run on specific risk or approval for greater cost; never substitute deep or model claims for actual kernel results.

Baseline artifact costs measured using GitHub uploaded ZIP bytes: strict pilots 172,299; ABBA 42,145; phase tracing 38,264; dependencies 8,307; FIFO 4,491; historical reconstruction 1,618; Office 928. Run logs put Office at about 2 minutes, FIFO at about 14 minutes, and strict pilots over 20 minutes on that baseline, with only the latter executing its full extended soak suite. Compare both test duration and runner setup; artifact size is not a cost proxy by itself.
