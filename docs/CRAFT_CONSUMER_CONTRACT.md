# Consuming the Chronos native authority

Chronos governs bounded local computation. A Rust consumer links only `chronos-client`, not Chronos core, parser crates, Tauri, or the authority executable. The application owns its input, user identity and output. The host provisions a distinct trusted application scope; do not self-assign scopes or reuse monitor credentials for submissions.

## Linux setup and compatibility

The host installs the authority and trusted worker, provisions a private runtime directory and starts the authority under systemd with delegated cgroup v2 and Bubblewrap. The launcher configures authorized application names and CSV/MIME scopes; monitoring uses a separate read-only scope. The service checks strict worker readiness before publishing discovery. Missing strict prerequisites are a deployment error, never permission to fall back. Application tokens scope requests among cooperating local applications; they do not isolate hostile processes under the same OS UID.

The current SDK discovers the authority and reads the configured token via `Client::discover(parent, app_name)`. Treat the service generation as ephemeral. On restart, rediscover explicitly before submitting new work. Do not reuse stale tokens, or replay accepted or possibly accepted work. Query `Client::capabilities()` for operation availability; production currently exposes bounded CSV and MIME profiling, not a general arbitrary command runner.

## Submitting and observing

```rust
use chronos_client::{Client, Event, Operation};
use std::{fs::File, path::Path};

fn profile(parent: &Path, input: File) -> Result<(), chronos_client::Error> {
    let client = Client::discover(parent, "example-profile")?;
    let mut job = client.submit_with_limit_details(Operation::Csv, input)?;
    loop {
        match job.next_event()? {
            Event::Completed(_, result) => {
                println!("{result:?}");
                return Ok(());
            }
            Event::Cancelled(_) | Event::Failed(_, _) => return Ok(()),
            _ => continue,
        }
    }
}
```

The example stops on any terminal event; a real consumer records failure or cancellation as such. Expose the submission and terminal result separately. A successful cancellation *send* is not acknowledgement. A job can complete successfully during a cancellation race. An unknown result after loss or restart must stay unknown; automatic replay is forbidden. A definitive pre-admission rejection is not an executed job. `Rejected(StorageFull)` is definitive only if the response was actually received. The SDK offers a background helper for legacy-compatible UI submission; native synchronous calls should not block a UI thread.

## Failure details and compatibility

Plain V1 and V2 requests retain existing wire behavior. `submit_with_limit_details` explicitly uses the V2 extension; unsupported servers reject before upload, with no automatic fallback. It can report observed supervisor CPU-budget and wall-deadline decisions, not speculative terminal causes inferred from a signal or cgroup counter. Existing cancellation, admission, policy and infrastructure semantics remain distinct where the protocol can establish them. Kernel observations are separate; OOM/task-count causal classification is not guaranteed. Publish progress and resource health as observations, not security assertions. Choose the plain `submit` API if compatibility with an authority without the extension is required.
