//! CHRONOS core.
//!
//! A standalone extraction of the resource-governance ideas developed across
//! Golden Nest, Omphalos, and Saturno. The public crate removes product-specific
//! dependencies and exposes a small, testable runtime-control API.

pub mod config;
pub mod error;
pub mod governor;
pub mod health;
pub mod sampler;

pub use config::{GovernorConfig, PoolPolicy};
pub use error::{ChronosError, ChronosResult};
pub use governor::{
    Governor, GovernorEvent, GovernorSnapshot, JobSnapshot, JobState, PoolSnapshot, TrackedOutput,
    WorkloadClass, WorkloadRequest,
};
pub use health::{BenchmarkResult, DatabaseHealth, HealthService, HealthSnapshot, VaultHealth};
pub use sampler::{SystemSampler, SystemSnapshot};
