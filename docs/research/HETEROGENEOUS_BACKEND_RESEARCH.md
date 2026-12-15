# Heterogeneous execution boundaries

**Research only.** Keep the portable contract small: authorized input, finite operation with declared estimates, admission receipt, cancellation semantics, terminal result or explicit uncertainty, cleanup expectation, and typed enforceable capabilities reported by each backend. A plan without observed backend enforcement does not become strict.

| Backend / candidate | Enforceable or measurable | Not established |
|---|---|---|
| Linux CPU workers | Group memory/task ceilings and bandwidth from [cgroup v2](https://docs.kernel.org/admin-guide/cgroup-v2.html); namespaces separately; cumulative CPU and wall thresholds are polled. | Hard aggregate CPU time cutoff or native GPU memory quota. |
| Windows | [Job Objects](https://learn.microsoft.com/windows/win32/procthread/job-objects) manage process membership/accounting; process count/memory and CPU controls depend on configured policies. | Filesystem/network isolation must be separate; child breakaway and nested jobs need direct tests. No Windows prototype. |
| macOS | Per-process platform controls can contribute bounds; sandbox and supervision are separate design tasks. | Do not claim a delegated cgroup-equivalent backend; no native experiments. |
| Browser | Worker lifecycle, bounded app/OPFS bookkeeping, browser-origin isolation and [WebGPU](https://www.w3.org/TR/webgpu/) API limits/loss are distinct. | Scheduling and storage quotas are browser-specific; persistence is not a durable daemon guarantee and CPU/VRAM allotment is not a Chronos hard guarantee. |
| GPU/local inference | Admission may estimate model/device memory and use application-owned context; record actual API device loss and driver resource counters if available. | Vulkan/CUDA/WebGPU queue and driver semantics need their own hardware tests. No GPU enforcement implementation or claim that CPU cgroups bound VRAM. |
| Offline media | Compare a CPU-only metadata/probe or thumbnail to supervised subprocess backends with process registration, fixed thread limits and immutable staged input. | No selected production dependency or trusted hardware-acceleration claim. Licensing, codecs, cancellation, output and tree cleanup must be tested with actual source before adding anything. |

The first candidate remains the bounded office package inspection in [discovery](CRAFT_WORKLOAD_DISCOVERY.md). Do not proceed to a prototype while native P0 gates remain open.
