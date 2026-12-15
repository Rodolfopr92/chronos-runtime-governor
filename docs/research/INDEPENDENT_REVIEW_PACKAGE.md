# Independent human review package

Start with [threat model](THREAT_MODEL.md), exact draft PR head and cumulative diff from 2582be9. Freeze workflow IDs, tool versions, lock checksums, runner/kernel, pinned upstream refs and reproducible test commands. Earlier green runs cannot certify a later source revision.

1. Review service.rs and client linux.rs: runtime ancestry, discovery, token scope and rotation, peer/server identity, framing bounds and slow client behavior.
2. Review deploy/launch-supervised.sh, systemd unit, isolated.rs and cgroup.rs: executable custody, namespace and FD set, delegated ownership, kill and drain order, cleanup before resource release.
3. Review protocol cutpoints and raw resource evidence. Require no replay on ambiguity and no overclaim from SIGKILL or pressure counters.
4. Review CI permissions, build inputs, dependencies, lock deltas and Linux/macOS/Windows scope. Confirm diagnostics avoid credentials and data.
5. Check ordinary and strict exact-head evidence, assign an owner to each residual risk, and record mitigations or explicit risk acceptance.

AI-assisted source review, not human sign-off or offensive validation. Independent human review remains blocked on reviewer assignment and is required before expanding the trust boundary.
