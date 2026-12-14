//! Portable resource contracts; capability claims must come from the backend.
//! No device discovery, GPU execution, or operating-system enforcement here.
use crate::{ChronosError, ChronosResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionDomain {
    Offline,
    InteractiveLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enforcement {
    Unsupported,
    Cooperative,
    Kernel,
}

/// Backend capabilities, not target-OS detection. A Linux host must verify
/// delegation before advertising Kernel. GPU reservation is not VRAM enforcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendCapabilities {
    pub memory: Enforcement,
    pub cpu_bandwidth: Enforcement,
    pub cumulative_cpu: Enforcement,
    pub task_count: Enforcement,
    pub wall_time: Enforcement,
    pub input_output: Enforcement,
    pub gpu_memory: Enforcement,
}

impl BackendCapabilities {
    pub const UNAVAILABLE: Self = Self {
        memory: Enforcement::Unsupported,
        cpu_bandwidth: Enforcement::Unsupported,
        cumulative_cpu: Enforcement::Unsupported,
        task_count: Enforcement::Unsupported,
        wall_time: Enforcement::Unsupported,
        input_output: Enforcement::Unsupported,
        gpu_memory: Enforcement::Unsupported,
    };
}

/// Host-owned finite-operation policy. MiB is binary; CPU bandwidth is
/// millicores, cumulative CPU is milliseconds, not elapsed wall time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceProfile {
    pub domain: ExecutionDomain,
    pub reservation_mib: u32,
    pub memory_max_mib: u32,
    pub address_space_mib: u32,
    pub cpu_millicores: u32,
    pub cpu_time_ms: u64,
    pub wall_time_ms: u64,
    pub max_tasks: u32,
    pub max_input_bytes: u64,
    pub max_output_bytes: u64,
    pub gpu_memory_mib: u32,
}

impl ResourceProfile {
    pub fn validate(&self) -> ChronosResult<()> {
        if self.domain != ExecutionDomain::Offline
            || self.reservation_mib < self.memory_max_mib
            || self.memory_max_mib == 0
            || self.address_space_mib == 0
            || self.cpu_millicores == 0
            || self.cpu_millicores > 64_000
            || self.cpu_time_ms == 0
            || self.cpu_time_ms > 19_200_000
            || self.wall_time_ms == 0
            || self.wall_time_ms > 300_000
            || self.max_tasks == 0
            || self.max_tasks > 1024
            || self.max_input_bytes == 0
            || self.max_output_bytes == 0
            || self.max_output_bytes == u64::MAX
        {
            return Err(ChronosError::WorkloadFailed(
                "invalid offline resource profile".into(),
            ));
        }
        Ok(())
    }

    /// Fail closed on unsupported requested resources. Cumulative CPU and wall
    /// limits may be cooperative supervisor deadlines; never label them kernel.
    pub fn require(&self, caps: BackendCapabilities) -> ChronosResult<()> {
        self.validate()?;
        if caps.memory != Enforcement::Kernel
            || caps.cpu_bandwidth != Enforcement::Kernel
            || caps.task_count != Enforcement::Kernel
            || caps.cumulative_cpu == Enforcement::Unsupported
            || caps.wall_time == Enforcement::Unsupported
            || caps.input_output == Enforcement::Unsupported
            || (self.gpu_memory_mib != 0 && caps.gpu_memory != Enforcement::Kernel)
        {
            return Err(ChronosError::WorkloadFailed(
                "required resource enforcement unavailable".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResourceObservation {
    pub cpu_usec: u64,
    pub memory_peak_bytes: Option<u64>,
    pub io_read_bytes: Option<u64>,
    pub io_write_bytes: Option<u64>,
    pub oom_kills: Option<u64>,
    pub cpu_throttled_usec: Option<u64>,
    pub cpu_pressure_some_usec: Option<u64>,
    pub memory_pressure_some_usec: Option<u64>,
    pub wall_usec: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_gpu_and_interactive_fail_closed() {
        let mut profile = ResourceProfile {
            domain: ExecutionDomain::Offline,
            reservation_mib: 192,
            memory_max_mib: 160,
            address_space_mib: 128,
            cpu_millicores: 1000,
            cpu_time_ms: 5000,
            wall_time_ms: 10000,
            max_tasks: 16,
            max_input_bytes: 8 * 1024 * 1024,
            max_output_bytes: 1024,
            gpu_memory_mib: 0,
        };
        let caps = BackendCapabilities {
            memory: Enforcement::Kernel,
            cpu_bandwidth: Enforcement::Kernel,
            cumulative_cpu: Enforcement::Cooperative,
            task_count: Enforcement::Kernel,
            wall_time: Enforcement::Cooperative,
            input_output: Enforcement::Cooperative,
            gpu_memory: Enforcement::Unsupported,
        };
        assert!(profile.require(caps).is_ok());
        assert!(profile.require(BackendCapabilities::UNAVAILABLE).is_err());
        profile.gpu_memory_mib = 1;
        assert!(profile.require(caps).is_err());
        profile.gpu_memory_mib = 0;
        profile.domain = ExecutionDomain::InteractiveLocal;
        assert!(profile.require(caps).is_err());
    }
}
