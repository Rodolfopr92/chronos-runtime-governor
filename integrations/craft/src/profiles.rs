//! Trusted registry for currently supported finite worker operations.
//! Same conservative policy as the verified Step 1/2 baseline. Do not apply
//! these small-parser limits to video, CAD, GPU or interactive work.
use chronos_core::policy::{BackendCapabilities, Enforcement, ExecutionDomain, ResourceProfile};

pub(crate) const STRICT_CAPABILITIES: BackendCapabilities = BackendCapabilities {
    memory: Enforcement::Kernel,
    cpu_bandwidth: Enforcement::Kernel,
    cumulative_cpu: Enforcement::Cooperative,
    task_count: Enforcement::Kernel,
    wall_time: Enforcement::Cooperative,
    input_output: Enforcement::Cooperative,
    gpu_memory: Enforcement::Unsupported,
};

pub(crate) fn profile(mode: &str) -> ResourceProfile {
    // Both currently supported operations intentionally retain the verified
    // default; distinct entries allow later measured policy differentiation.
    assert!(
        matches!(mode, "csv" | "mail" | "probe" | "ooxml"),
        "trusted operation registry"
    );
    ResourceProfile {
        domain: ExecutionDomain::Offline,
        reservation_mib: if mode == "ooxml" { 320 } else { 192 },
        memory_max_mib: 160,
        address_space_mib: 128,
        cpu_millicores: 1000,
        cpu_time_ms: 5000,
        wall_time_ms: 10000,
        max_tasks: 16,
        max_input_bytes: chronos_client::MAX_INPUT,
        max_output_bytes: 1024,
        gpu_memory_mib: 0,
    }
}
