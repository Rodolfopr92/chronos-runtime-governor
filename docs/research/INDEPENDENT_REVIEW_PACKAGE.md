# Independent human review package

Start with [threat model](THREAT_MODEL.md), exact draft PR head and cumulative diff from 2582be9. Freeze workflow IDs, tool versions, lock checksums, runner/kernel, pinned upstream refs and reproducible test commands. Earlier green runs cannot certify a later source revision.

1. Review service.rs and client linux.rs: runtime ancestry, discovery, token scope and rotation, peer/server identity, framing bounds and slow client behavior.
2. Review deploy/launch-supervised.sh, systemd unit, isolated.rs and cgroup.rs: executable custody, namespace and FD set, delegated ownership, kill and drain order, cleanup before resource release.
3. Review protocol cutpoints and raw resource evidence. Require no replay on ambiguity and no overclaim from SIGKILL or pressure counters.
4. Review CI permissions, build inputs, dependencies, lock deltas and Linux/macOS/Windows scope. Confirm diagnostics avoid credentials and data.
5. Check ordinary and strict exact-head evidence, assign an owner to each residual risk, and record mitigations or explicit risk acceptance.

AI-assisted source review, not human sign-off or offensive validation. Independent human review remains blocked on reviewer assignment and is required before expanding the trust boundary.

## Focused correction review additions

Read the [candidate handoff](../verification/FOCUSED_CORRECTIONS.md) alongside the exact branch-head Actions results. Review newly opt-in limit classifications and the pre-admission V2 storage rejection without treating a lost response as definitive. Independently examine completion/cancellation ordering, process-group drain, continued reservation custody, and archived legacy behavior. The monitor runner/package correction must demonstrate live behavior without weakening isolation. The earlier SQLite host evidence is retained as baseline-only.

Audit independence is still outstanding. Do not interpret these additions or a clean vulnerability scan as a hostile same-UID boundary, multi-user deployment approval, or third-party audit.
