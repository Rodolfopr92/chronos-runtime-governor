# Regression and corrections

- Corrected verification drift in both workflows: use the exact PR head and repository toolchain, assert the version and print hashes. Hosted runner verification is not claimed until an exact-head run reports it. Existing workflow permissions remain read-only and checkouts do not persist credentials.
- Added bounded SQLite/WAL and per-process Linux limit checks with real kernel observations. The expected failure is part of the test, not a failed test or evidence of application data corruption.
- Added strict success-soak, peer worker lifecycle and actual CLI cancellation fixtures and native desktop shutdown tests. No production authority policy, scheduling state, limits, authentication, protocol version, default desktop build behavior or dependencies were changed. The pilot control is test-specific and bounded.
- Checked shell/Python and YAML syntax, the diff and all three root lockfiles. Re-run ordinary and strict suites at the exact resulting head; record run IDs and any infrastructure failure separately. No hosted result transferred from parent `550c36e`.
- Project-wide limits of this change: no novel exploit reproduction, no confirmed new native scheduler defect, no changes to upstream Craft repos, deployment or licensing.

## First hosted verification checkpoint

[Strict job 152147133264](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49428497961/job/152147133264) at `3bd4fea188cabe7872838a0176692e5411a27486` passed the strict two-client protocol test and the small-group kernel checks. The original descendant test failed because both test cases ran concurrently against one delegated parent; its expected empty-group recovery encountered the new test’s live group. The job now runs those two tests serially within the dedicated unit. No assertion or resource limit was weakened. Exact-head re-verification remains required.

[Strict job 152148090518](https://github.com/RodolfoPR92/chronos-runtime-governor/actions/runs/49428771317/job/152148090518), `24a5856`, passed both serialized cgroup tests, the existing real v1/v2 service test, and supervised authority restart. The new contention harness then sent a v1 admission-monitor request, which the service correctly rejected. The observer now explicitly uses v2 while the workload sessions still check the legacy wire behavior. No protocol acceptance or policy changed.
