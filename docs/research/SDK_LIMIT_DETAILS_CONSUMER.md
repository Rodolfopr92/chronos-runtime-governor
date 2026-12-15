# SDK typed-limit consumer

The Linux SDK leaves ordinary `capabilities()`, `submit()`, and `start()` behavior intact. Use `supports_limit_details()` to check the additive v2 capability. To opt in during a background submission, call `start_with_limit_details()`. The opt-in request is never retried with a legacy operation.

The [executable example](../../crates/chronos-client/examples/limit_details.rs) polls the background job. Only `Event::Completed` means application success. `Event::Failed` carries a typed worker failure, `Event::Cancelled` is an acknowledged terminal cancellation, and a lost terminal response stays `OutcomeUnknown`. The example exits nonzero in those cases and on pre-admission rejection. Neither an accepted job nor a sent cancellation control is a terminal result.

With an already running local authority and an application authorized for CSV:

```sh
cargo run --locked -p chronos-client --example limit_details -- RUNTIME APP INPUT.csv
```

Run `cargo test --locked -p chronos-client --example limit_details` on a Linux host that permits pathname Unix sockets. It executes the consumer against a disposable private Unix-socket fixture. It checks the capability probe, exact opted-in header, typed CPU and wall failures, cancellation, terminal loss, success, and no additional submissions. This verifies SDK behavior, not kernel enforcement.
