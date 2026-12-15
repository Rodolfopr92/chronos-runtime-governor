# Isolated admission model, audit candidate 027e25b

This supplements the candidate's tooling evaluation without changing the candidate tree. Rust 1.100.1, Loom 0.7.3, one mutex and two threads. Tested one grant, exactly one disposition, and cancellation that does not release live work. The positive test passed. Adding `if s.registered { s.active = false; }` immediately after cancellation intent made the safety assertion fail; reverting restored the pass. This deliberately small model does not execute production admission, Tokio, socket transport, or Linux resource enforcement. It is not a proof of production correctness. No tool dependencies entered Chronos.

Create a disposable Rust 2021 package with `publish = false`, pin `[dev-dependencies] loom = "=0.7.3"`, save below as `src/lib.rs`, and run `cargo test`. Regenerate a local isolated lockfile if necessary; the audit run's locked rerun also passed.

```rust
#[cfg(test)]
mod tests {
    use loom::{model, sync::{Arc, Mutex}, thread};

    // Abstract one admission and disposition, not the Tokio implementation.
    #[derive(Default)]
    struct State { grant: bool, registered: bool, rollback: bool, cancelled: bool, active: bool, terminal: bool }

    #[test]
    fn one_grant_one_disposition_and_no_early_release() {
        model(|| {
            let state = Arc::new(Mutex::new(State::default()));
            let worker = {
                let state = state.clone();
                thread::spawn(move || {
                    state.lock().unwrap().grant = true;
                    let mut s = state.lock().unwrap();
                    if s.cancelled { s.rollback = true; return }
                    s.registered = true;
                    s.active = true;
                    drop(s);
                    thread::yield_now();
                    let mut s = state.lock().unwrap();
                    assert!(s.active && !s.terminal);
                    s.terminal = true;
                    s.active = false;
                })
            };
            {
                let mut s = state.lock().unwrap();
                s.cancelled = true;
                // Cancellation records intent and does not release ownership.
                if s.registered && !s.terminal { assert!(s.active); }
            }
            worker.join().unwrap();
            let s = state.lock().unwrap();
            assert!(s.grant && (s.registered ^ s.rollback) && !s.active);
            assert_eq!(s.terminal, s.registered);
        });
    }
}
```
