# CHRONOS threat model

Source baseline: 2582be9. Local Linux authority for cooperating clients; not a remote endpoint, multi-tenant isolation boundary or security certification. Uploaded documents are data, not trusted programs. Trusted principals: service launcher, kernel, installer and executable, supervised delegated subtree, owned runtime ancestors, and the shared OS account. Same-UID programs are not isolated from each other.

| Asset | Current control | Residual |
|---|---|---|
| Discovery, tokens, scoped monitor | Private owned directory, lock, bounded discovery, scoped token and peer UID in service.rs / SDK linux.rs | Same-UID and directory ancestor custody are assumptions; rotation does not make one hostile same-UID app a separate principal. |
| Original files, worker identity | Trusted installed worker, bounded anonymous staging; strict startup probe and actual Bubblewrap | Human review of FD inheritance, installed executable and privileged supervisor is still required. |
| Availability and cleanup | Bounded sessions, FIFO admission, delegated cgroups, group drain before normal capacity recovery | Cumulative CPU/wall deadlines are polled; pressure counters alone do not establish cause. |
| Outcome integrity | Distinct acknowledgement and outcome; missing terminal is unknown, never replayed | No durable, cross-generation exactly-once policy. |
| Supply chain | Locks, pinned pilot SHAs, active compiler assertion, non-persistent checkout credentials | Runner/toolchain components, crate advisories and provenance require continued triage. |

Compare separate service/client OS identities and host-controlled capability distribution before any wider deployment. OS identity segregation changes socket placement, permissions and UX; it is not a transparent token fix. Run this design only inside the established cooperating local-user boundary pending a human review.
