# Shared Craft authority and Linux process-tree enforcement

2026-12-14. Scope: the two critical gaps in CRAFT_ECOSYSTEM_INTEGRATION.md. Prior complete baseline 092c4d30 [run 49404014677](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49404014677), all four jobs passed. No upstream app changed, no merge, no deployment, no license change. Preserve all historical reports.

## Current architecture

- chronos-core::Governor remains application-neutral; new CooperativeJob::cancellation_token clones a cancellation-only capability, not execution ownership.
- integrations/craft/src/service.rs owns one Governor, one WorkspaceRuntime and named CraftHost clients. Foreground chronos-craft-service executable serves separate application processes through a Unix-domain socket. chronos-craft-client is a minimal synchronous CLI example; never run its blocking wait on an editor frame.
- Host registers at most 32 named apps, fixed 1 outstanding / 200 MiB estimate per app, global default 8 slots / 512 MiB. Strict worker reserves 192 MiB, hence at most two strict admissions under default global budget. Quotas are not guaranteed headroom or fairness. No arbitrary client-provided resource estimates.
- Random 32-byte secrets read from /dev/urandom, private session directory 0700, socket and credentials 0600, bounded credential comparison. **Trusted same-OS-user boundary only.** Any same-UID program able to read the directory can obtain all credentials. These tokens scope application accounting, not isolation between hostile same-user processes. No TCP listener or remote access.
- Max 8 concurrent connection threads, 256-byte header, 8 MiB regular staged input per connection (anonymous temp file; up to 64 MiB staged across eight sessions before admission), 10-second overall header/upload deadline, 90-second post-admission session deadline, short read/write timeouts. Deadline is checked across reads, not reset per byte. Untrusted body never supplies a host filesystem path or executable. OS disk blocking can still exceed user-space deadline. Backlog/host resource limits remain distinct. No data logging or durable results.
- Session owns one job. Disconnect, malformed control, timeout or shutdown requests cancellation; actual permit release follows worker/group drain. Result delivery can race cancellation; already completed work remains successful. No persistent reconnect/status history or global cancel-by-UUID API. Job IDs are not authentication credentials.
- Foreground launcher keeps stdin open; EOF or one byte closes admission, cancels sessions and requests drain. The service is not yet an installed system daemon. Run within an external supervisor's dedicated cgroup for parent-death and emergency cleanup; no forced-success timeout. On pathological uninterruptible work or kernel cleanup failure, runtime shutdown may remain blocked. Socket directory cleaned on normal Drop; hard kill may leave it behind.

## Protocol v1

Client connects to service.sock in the printed READY directory. Read application.token as exactly 64 hex characters. Send ASCII header plus exactly size bytes:

    CHRONOS/1 gridcraft TOKEN csv SIZE\n
    [SIZE bytes]

Operations csv and mail only. Server sends JOB uuid or ERR reason; then OK uuid csv bytes records max_fields delimiter_codepoint / OK uuid mail input_bytes leaf_parts decoded_bytes attachment_candidates attachment_bytes, CANCELLED uuid, FAILED uuid, or session ERR. During an accepted job send single byte S for PENDING uuid (not precise queued/running state), C for cancellation request. Keep socket open; no half-close as completion signal. Errors are intentionally sanitized. CLI takes directory, app ID, operation, and already authorized local file; it reads credential from file, not argv. It verifies returned job identity and bounds response lines. It is an example client, not a finished editor adapter.

## Strict worker lifecycle

Source: isolated.rs, cgroup.rs, bin/chronos-craft-worker.rs. Existing IsolatedCraft::new remains trusted single-process prlimit path (144 MiB estimate); strict IsolatedCraft::sandboxed requires bwrap and explicit delegated cgroup parent, no fallback. CraftHost::sandboxed and local service require strict mode.

1. Host supplies trusted absolute executable and preconfigured dedicated cgroup v2 parent beneath /sys/fs/cgroup (not root), with cpu/memory/pids enabled. Chronos does not enable controllers or request elevated privileges in deployment.
2. Create unpredictable per-job cgroup, configure memory.max=167772160, memory.swap.max=0, memory.oom.group=1, pids.max=16, cpu.max="100000 100000"; require writable cgroup.kill. Policy failure rejects launch.
3. Trusted worker launcher enters cgroup.procs before executing bwrap. Input is reopened read-only; no parser runs before membership and sandbox exec. No unsafe Rust or arbitrary client-selected executable/args.
4. bwrap requires user, pid, network, ipc, uts and cgroup namespaces, disables nested user namespaces, drops caps, clears environment, die-with-parent, new session, minimal read-only system library mounts, private proc/dev, read-only worker/prlimit bind and root remount read-only. No home, host network or host cgroup filesystem mounted. prlimit inside sandbox applies AS 128 MiB, CPU 5s, output file 1KiB, core 0, nofile 32. Worker returns bounded typed numeric profile only.
5. Parent owns direct Child guard and Group guard. Kill/wait direct child first on unwind/cancel/timeout. Group guard checks cgroup.events; if populated, cgroup.kill and poll until empty. On normal success drain group before output validation. No reservation release while a still-populated group is observed. A stuck task can delay indefinitely; errors logged, no false release. Group removal failure after empty is logged. External trusted supervisor must not move workers out of group or delete/mutate delegation. This is per-job cgroup enforcement, not a single measured whole-desktop physical cap.

Cgroup memory.max is aggregate charged memory (not simply summed RSS), CPU quota is bandwidth not elapsed wall time, pids counts tasks including threads. AS/CPU rlimits remain per-process. Whole tree CPU-time budget is not yet implemented. The launcher is trusted until namespace setup; install in host-controlled directory. Bubblewrap and kernel security properties depend on deployment. No security certification, seccomp policy audit, multi-UID auth, network-facing endpoint, or hostile-input exposure. System-library bind set is Linux-distribution-specific. Sandbox absence/failure never triggers unsandboxed parsing.

References: https://kernel.org/doc/html/v6.1/admin-guide/cgroup-v2.html ; https://manpages.debian.org/bookworm/bubblewrap/bwrap.1.en.html .

## CI and independent review

- [run 49406113012 sandbox job](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49406113012/job/152068637095), exact code c69e1b9: actual delegated systemd unit, separate daemon process, two named socket clients, wrong credential/unknown operation/oversize rejection, real sandboxed CSV and MIME, normal service drain and group removal. Test passed (1/1, 0.17s). Core-fast and frontend passed. Ordinary Craft job on that revision failed fmt, not compile; runner diffs corrected in 75cc860/efe07a4/8074a77/00629e1.
- Added CLI binary 8846ebc, actual independently launched CLI clients test 8a589a8, dedicated kernel policy and descendant-drain test df31776, workflow extension 5823164. These later changes require their own CI. Dedicated sandbox job builds test executables and runs under ephemeral systemd service with Delegate=yes, User=runner, KillMode=control-group. scripts/test_craft_sandbox.sh refuses non-test cgroup; moves test supervisor into leaf then enables required controllers only on delegated test root. No modification of host namespace security settings. Test failure is failure, not skip in dedicated CI job.
- Normal cargo test ignores only tests requiring actual delegation/bwrap; dedicated CI explicitly executes them. No local Cargo/bwrap available in authoring container. Do not infer passing full head from earlier sandbox job.

Commands:
    cargo fmt --all --check
    cargo test --locked --workspace
    cargo fmt --manifest-path integrations/craft/Cargo.toml --all --check
    cargo clippy --locked --manifest-path integrations/craft/Cargo.toml --all-targets -- -D warnings
    cargo test --locked --manifest-path integrations/craft/Cargo.toml
    cargo build --locked --manifest-path integrations/craft/Cargo.toml --bins

Review next: verify actual latest CI, test malicious/malformed request framing and cancellation/disconnect under contention, compare kernel counters with observed workload, challenge namespaces with read/write/network and descendant probes, test external supervisor failure, ensure no credentials/body logged, inspect group cleanup after killed launcher, measure startup and throughput. Add real upstream Craft integration only after this foundation and owner licensing decision. Browser/Cloudflare/Windows/macOS need distinct backends. Do not route interactive frames or realtime audio through this service.

Current high-priority follow-ups: configurable per-operation policies, fair multi-app scheduling, service discovery/installer, persistent status/typed client library, robust peer authorization beyond trusted same UID, OS-specific sandbox audit, live actual Craft application integration and GPU/media/browser runtime design.

## Verification update

[Run 49406545239, sandbox job](https://github.com/Rodolfopr92/chronos-runtime-governor/actions/runs/49406545239/job/152070126617), exact code 8a589a8: both required delegated-systemd tests passed. Separate daemon and independent CLI processes, authentication/operation/size rejection, sandboxed CSV and MIME, normal drain and removal passed (0.27s). Real cgroup kernel policy readback and two-process descendant drain passed (0.06s). These are integration test durations, not service throughput benchmarks. Core-fast and frontend passed. Ordinary Craft job stopped at rustfmt (one layout difference in memory.swap.max assertion); corrected in ccad587. No full latest-head green claim until subsequent CI completes.
