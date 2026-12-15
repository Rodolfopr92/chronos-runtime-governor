# Future backends: what can actually be enforced

This is research only. Chronos has not implemented or exercised any of the proposed new backends. A reservation, a driver counter and a hard bound must not share the same capability label.

| Target | Enforceable primitive to investigate | Accounting or cooperation only | Required acceptance evidence |
|---|---|---|---|
| Linux media | A delegated cgroup owns the complete worker tree; CPU bandwidth, memory and task controllers bound the group, with namespace-based file and network restrictions. Retain ownership until drained even after the encoder exits. | Codec thread switches, estimated frame budgets and reported progress are not kernel limits. Media libraries may open nested inputs or create extra threads. | Test one pinned, CPU-only probe against a private input and bounded output, then cancellation and descendant drain. Do not enable network or hardware devices as a convenience. |
| Linux GPU | Keeping device nodes unavailable prevents access through those nodes. Any shared-GPU hard limit requires a named driver/device enforcement feature (for example a hardware partition), not an assumption about cgroups. | DRM fdinfo can report engine time and memory where drivers implement it; time, bytes and shared buffers have driver-specific accounting semantics. Neither a sampler nor CPU/RAM control caps VRAM or bounds cancellation of submitted GPU work. | Document the exact GPU/driver, attribution domain, limits, reset/device-loss scope and reclamation; demonstrate competing contexts and cleanup on real hardware. Otherwise report GPU enforcement unsupported. |
| Windows | Job Objects can associate processes and apply resource policy and kill-on-last-handle close. Assign the worker before it runs, control breakaway and handle inheritance, and verify nested-job behavior on supported Windows. | Notifications and counters are observations. A job is not by itself a filesystem, network or identity sandbox. | Test descendant membership, cancellation, final active-count/handle lifecycle, slot recovery, and the separate isolation policy on Windows. |
| macOS | A supervised child, process-group signalling for cooperating descendants, supported per-process rlimits, and actual sandbox/codesigning requirements are candidates. launchd/XPC supply service lifecycle and ownership, not Linux cgroup equivalence. | Sampling task/child resource use is not a hard aggregate budget. Process groups do not prove arbitrary descendants remain attached. Availability and semantics of per-process controls need target-version checks. | Add only a narrower contract until whole-tree custody and descendant drain are established on the supported macOS release. |
| Browser WASM/WebGPU | WebAssembly memory maximum can bound that instance's linear memory, and a dedicated worker can be terminated by its owner. WebGPU validates specified device limits for API objects and operations. | Linear memory is not browser-process RSS; JS buffers, host copies and persistent storage are separate. API limits do not imply per-job GPU memory quotas, host process governance, or guaranteed GPU preemption. | Treat browser execution as a separate cooperative backend. Test explicit input/output bounds, worker cancel, dropped-context behavior and stale receipts. Report unsupported host guarantees rather than simulating them. |

For Linux supervision, a pidfd can wake the supervisor when the direct child exits. It does not prove its cgroup is empty and does not replace wall and cumulative-CPU decisions or final accounting. Treat cancellation readiness, direct child exit, group drain and terminal response as distinct events. Price any event-driven design against matched optimized builds before changing the default.

## Primary references

- [Linux cgroup v2 control and accounting](https://docs.kernel.org/admin-guide/cgroup-v2.html)
- [Linux pidfd_open documentation](https://man7.org/linux/man-pages/man2/pidfd_open.2.html)
- [Linux DRM client usage statistics](https://docs.kernel.org/gpu/drm-usage-stats.html)
- [FFmpeg protocol controls](https://www.ffmpeg.org/ffmpeg-protocols.html)
- [Microsoft Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects)
- [Microsoft basic Job Object limits](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_limit_information)
- [Apple service management](https://developer.apple.com/documentation/servicemanagement)
- [Apple archived per-process resource-limit documentation](https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/getrlimit.2.html)
- [WebAssembly core specification](https://webassembly.github.io/spec/core/)
- [WHATWG web workers](https://html.spec.whatwg.org/multipage/workers.html)
- [W3C WebGPU](https://www.w3.org/TR/webgpu/)
