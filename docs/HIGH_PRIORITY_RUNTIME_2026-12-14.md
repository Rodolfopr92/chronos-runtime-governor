# High-priority runtime stabilization: native exit and limited workers

2026-12-14. Incoming code 569e30b; earlier full green baseline 9de9672 (run 57). This work extends PR #1 without merging, deploying or changing the license. Preserve DOUBLE_REVIEW_2026-12-14.md and prior maps as historical evidence.

## Native exit

- apps/desktop/src-tauri/src/lib.rs: use Builder::build and App::run callback. Intercept WindowEvent::CloseRequested and RunEvent::ExitRequested, prevent premature exit, and close Governor admission plus stop sampler. Use a three-phase atomic gate (retryable/draining/approved) to avoid duplicate drain tasks. Drain asynchronously for five seconds. On success approve exit and call AppHandle::exit; on timeout retain closed admission, signal incomplete shutdown, reset gate for retry. App.tsx listens for the incomplete event and shows the retry notice.
- Shutdown does not kill arbitrary Rust threads, interrupt SQLite mid-query or promise the last OS sampling query already exited. A timed-out drain remains closed. A process forcibly killed externally bypasses this policy. Multiple windows currently share one application exit policy. Restart-specific behavior and platform-native close semantics are not independently verified.
- scripts/smoke_native_linux.py launches actual embedded Tauri frontend in a temporary XDG profile using Xvfb, Openbox and xdotool. Searches visible app-owned window, sends WM close (Alt+F4), requires zero exit and drain marker. CI builds frontend assets and desktop with tauri/custom-protocol. This tests native window creation/close, not actual renderer content, IPC correctness, or close while an uncooperative worker is running. No Windows/macOS claim. Existing cross-runtime lifecycle tests cover core blocking-owner retention. Smoke execution status must be checked in latest CI.

## Linux isolated Craft processing

Paths: integrations/craft/src/isolated.rs, src/bin/chronos-craft-worker.rs, tests/isolated.rs. Extracted synchronous profile_csv/profile_mail from existing adapters; retained old public APIs for trusted in-process callers. New explicit IsolatedCraft takes a host-trusted absolute worker executable path (canonicalized); no user-supplied executable/args API. Use this path for resource-limited parsing. Non-Linux does not silently fall back. tempfile was already in isolated Cargo.lock; moved from dev to regular dependency, no new package version selected.

```text
authorized regular File -> WorkspaceRuntime (144 MiB estimated admission)
  -> Governor::submit_blocking (INGEST permit + actual lifecycle ownership)
    -> open same Linux /proc/self/fd entry read-only
    -> /usr/bin/prlimit (fixed path, cleared environment, cwd /)
      -> chronos-craft-worker csv|mail
        -> pinned Craft parser, max input 8 MiB, bounded records/parts
        -> tiny textual numeric summary, anonymous output file
    -> parent polls child, cancels/deadline kills + waits
    -> validates successful status and bounded typed response
    -> releases reservation and class permit after worker exit
```

| Policy | Value | Meaning |
| --- | --- | --- |
| RLIMIT_AS soft and hard | 128 MiB | Per-process virtual address space, not RSS or cgroup memory |
| RLIMIT_CPU soft and hard | 5 CPU seconds | CPU time, not utilization share or wall time |
| Parent wall deadline | 10 seconds | Polling deadline after spawn, followed by kill/wait; uninterruptible kernel I/O can delay reaping |
| RLIMIT_FSIZE | 1024 bytes | Limits regular output file growth; not pipe length or total disk usage |
| RLIMIT_CORE | 0 | Disable core dumps |
| RLIMIT_NOFILE | 32 | New descriptor allocation limit, not a guarantee inherited descriptors are closed |
| Workspace reservation | 144 MiB | Conservative estimate for worker and supervisor; not global physical enforcement |

Local command check of prlimit showed soft/hard AS 134217728 bytes and CPU 5 seconds. No local cargo/rustfmt installed. CI must compile actual worker and run tests. Existing in-process examples/benchmarks remain intentionally comparable to prior measurements; they do not exercise new limits. New isolated integration test launches actual built binary for CSV and MIME. Added unit tests for wall deadline, cancellation, oversized output, and child-observed kernel limit settings. Tests use trusted system utilities, not user-controlled commands.

## Important security boundaries

**Resource isolation is not security sandboxing.** This trusted worker has no intentional child process or networking API but runs with the user's OS privileges. An exploited parser could access other files, network or spawn descendants; RLIMIT_AS and CPU are per-process rather than process-tree limits. Parent directly kills/reaps only the one trusted child, not arbitrary descendants. No seccomp, namespaces, cgroup v2, Landlock or Windows Job Object implementation. A malicious/replaced worker executable is outside the trust boundary. Install worker in host-controlled, non-writable-by-untrusted-users directory; canonicalization alone does not pin inode identity. Input file may be concurrently modified by another writer; read cap still enforced. File descriptor reopening on Linux requires procfs and appropriate permissions. The child inherits no intended secrets via environment, but no inherited descriptor audit or sandbox certification is claimed.

Do not expose these adapters as remote untrusted document processing until privilege isolation, process-tree control, authorized input staging, and adversarial testing exist. No hard CPU/RAM caps applied to the main native GUI or arbitrary in-process tasks. No automatic OS resource enforcement for existing in-process APIs.

## Reproduction and review

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked --manifest-path integrations/craft/Cargo.toml
cargo build --locked --manifest-path integrations/craft/Cargo.toml --bin chronos-craft-worker
npm ci
npm run build
cargo build --locked -p chronos-desktop --features tauri/custom-protocol
xvfb-run -a python3 scripts/smoke_native_linux.py
```

Linux requirements: util-linux prlimit, procfs, Xvfb, xauth, Openbox, xdotool and Tauri WebKit prerequisites. Exact APIs checked against Tauri RunEvent docs and Linux prlimit(1)/getrlimit(2). Review code commits b9312f9/a2594cd parser extraction, 3dfc170 isolated supervisor, 958dcc4 real worker test, 04e2df0 exit hooks, 5ee98f0 CI, be78edb read-only fd + limit and cancellation tests, ad8c5fe UI notice. Intermediate run 70 failed fmt; runner exact diffs applied in 79ef0eb/3d68b89/bc151d1/8a44c07/d2953aa. Do not label those failed steps as compiled. Latest code CI status recorded separately.

Remaining highest priorities: hardened process-tree sandboxing/cgroup authority and OS-specific enforcement, sustained adversarial workloads, real GUI tests for busy close/retry and Windows/macOS, independent review. No additional Craft formats or Mailflare work in this round.
