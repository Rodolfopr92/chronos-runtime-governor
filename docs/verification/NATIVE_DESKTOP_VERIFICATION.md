# Native desktop verification

**IMPLEMENTED, NOT EXECUTED on this revision.** Linux GTK 3 and WebKitGTK 4.1 development metadata and Xvfb were not available in the Dot VM. The frontend build and browser tests passed, but do not establish native behavior.

The native CI job retains the existing normal-build X11 smoke. It then builds the explicit `native-verification` feature (not present in ordinary builds) and uses `scripts/smoke_native_workloads.py` to close a real window. Test-only native governor jobs establish one running blocking owner and one queued job before sending close events. A controlled worker delay exercises the five-second shutdown deadline, verifies the app remains alive, and retries close only after the worker returns. The same temporary profile is opened again to check restart after timeout and exit. The workload is a controlled lifecycle fixture, not a measured CPU workload. It does not modify production IPC or release behavior.

The live shared-authority monitor UI, credential rotation, stale indicators, disappearance/restart, read-only authorization through that UI, and whether monitor close leaves the separately supervised authority intact are still unverified end-to-end. SDK and browser tests are not substitutes.
