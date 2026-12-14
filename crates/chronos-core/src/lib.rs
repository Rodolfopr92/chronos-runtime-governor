//! CHRONOS core.
//!
//! A standalone extraction of the resource-governance ideas developed across
//! private internal prototypes. The public crate removes product-specific
//! dependencies and exposes a small, testable runtime-control API.

pub mod config;
pub mod error;
pub mod governor;
pub mod health;
pub mod policy;
pub mod sampler;
pub mod workspace;

pub use config::{GovernorConfig, PoolPolicy};
pub use error::{ChronosError, ChronosResult};
pub use governor::{
    CooperativeJob, Governor, GovernorEvent, GovernorSnapshot, JobSnapshot, JobState, PoolSnapshot,
    TrackedOutput, WorkloadClass, WorkloadRequest,
};
pub use health::{BenchmarkResult, DatabaseHealth, HealthService, HealthSnapshot, VaultHealth};
pub use sampler::{SystemSampler, SystemSnapshot};

pub use workspace::{
    AdmissionSnapshot, WorkspaceCapacity, WorkspaceLimits, WorkspaceOperation, WorkspaceRuntime,
};
