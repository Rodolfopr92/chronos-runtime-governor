# Astra workspace runtime foundation

Chronos owns native workload admission, not editor state, document authorization, or browser GPU scheduling. The same Governor now shares one live admission authority across WorkspaceRuntime handles; different live limits are rejected. Separate Governor instances and processes remain independent. No ArtCraft dependency enters the core.

## API
- WorkspaceRuntime::new(governor, limits): validates and shares outstanding-job and estimated-memory limits.
- submit(operation, memory_mb, task): reserves both budgets before accepting an owned cooperative job.
- submit_blocking: executes a blocking closure, waits for it to exit, and holds its reservation during execution.
- CooperativeJob::id/cancel/wait: explicit lifecycle; dropping the observer detaches rather than aborts.
- capacity(): advisory reservation counters, not RSS measurements.
- Governor::snapshot/subscribe: existing job telemetry.

Conversion and inference use Heavy; attachment processing, indexing and synchronization use Ingest. Memory is a caller-supplied estimate, not a hard OS memory cap. Admission fails fast; no unbounded workspace queue. Queued jobs reserve memory conservatively. Cancellation is cooperative, not an OS kill; adapters must not detach child tasks or processes. An operation that has already committed should return success, even if cancellation raced completion.

## Smoke test
```sh
cargo run -p chronos-core --example workspace
cargo test --locked -p chronos-core
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

## Integration contract
A trusted native adapter resolves the caller's authorization and input size before submitting. It derives memory estimates from measured parser workloads, passes cancellation through safe checkpoints, bounds output size and awaits all child work. CSV and MIME format adapters live in the isolated integrations/craft workspace. Next: calibrated resource measurements, isolation, service transport and browser-side policy. Do not expose arbitrary code execution to remote callers. Browser WASM/WebGPU memory needs a separate host governor. Existing run_guarded callers retain their previous cancellation behavior and must not use detached blocking tasks.

## Verification boundary
This branch was authored via the GitHub connector without a local Rust compiler. Full baseline and intermediate core/Craft builds have passed GitHub Actions; see WORKSPACE_REVIEW.md for exact revisions. The latest changes require their own CI. No upstream editor, network service or OS-level resource enforcement is included.
