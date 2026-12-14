# Astra workspace runtime foundation

Chronos owns native workload admission, not editor state, document authorization, or browser GPU scheduling. Create one WorkspaceRuntime per native service and share clones among trusted adapters. No ArtCraft dependency or external process launcher is introduced.

## API
- WorkspaceRuntime::new(governor, limits): validates outstanding-job and estimated-memory limits.
- submit(operation, memory_mb, task): reserves both budgets before accepting an owned cooperative job.
- submit_blocking: executes a blocking closure, waits for it to exit, and holds its reservation during execution.
- CooperativeJob::id/cancel/wait: explicit lifecycle; dropping the observer detaches rather than aborts.
- capacity(): advisory reservation counters, not RSS measurements.
- Governor::snapshot/subscribe: existing job telemetry.

Conversion and inference use Heavy; attachment processing, indexing and synchronization use Ingest. Memory is a caller-supplied estimate, not a hard OS memory cap. Admission fails fast; no unbounded workspace queue. Queued jobs reserve memory conservatively. Cancellation is cooperative, not an OS kill; adapters must not detach child tasks or processes. An operation that has already committed should return success, even if cancellation raced completion.

## Smoke test
```sh
cargo run -p chronos-core --example workspace
cargo test -p chronos-core
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

## Integration contract
A trusted native adapter resolves the caller's authorization and input size before submitting. It derives memory estimates from measured parser workloads, passes cancellation through safe checkpoints, bounds output size and awaits all child work. The next milestone is a concrete file-format adapter using pinned permissively licensed Craft libraries, followed by service transport and browser-side policy. Do not expose arbitrary code execution to remote callers. Browser WASM/WebGPU memory needs a separate host governor. Existing run_guarded callers retain their previous cancellation behavior and must not use detached blocking tasks.

## Verification boundary
This branch was authored via the GitHub connector without a local Rust compiler. The Rust test suite and formatting must be verified in CI before merging. No upstream editor, network service or OS-level resource enforcement is included.
