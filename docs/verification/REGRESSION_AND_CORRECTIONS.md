# Regression and corrections

- Corrected verification drift in both workflows: use the exact PR head and repository toolchain, assert the version and print hashes. Hosted runner verification is not claimed until an exact-head run reports it. Existing workflow permissions remain read-only and checkouts do not persist credentials.
- Added bounded SQLite/WAL and per-process Linux limit checks with real kernel observations. The expected failure is part of the test, not a failed test or evidence of application data corruption.
- Added strict success-soak, peer worker lifecycle and actual CLI cancellation fixtures and native desktop shutdown tests. No production authority policy, scheduling state, limits, authentication, protocol version, default desktop build behavior or dependencies were changed. The pilot control is test-specific and bounded.
- Checked shell/Python and YAML syntax, the diff and all three root lockfiles. Re-run ordinary and strict suites at the exact resulting head; record run IDs and any infrastructure failure separately. No hosted result transferred from parent `550c36e`.
- Project-wide limits of this change: no novel exploit reproduction, no confirmed new native scheduler defect, no changes to upstream Craft repos, deployment or licensing.
