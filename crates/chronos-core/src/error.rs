use thiserror::Error;

pub type ChronosResult<T> = Result<T, ChronosError>;

#[derive(Debug, Error, Clone)]
pub enum ChronosError {
    #[error("workload queue timed out for {class}: waited {timeout_ms} ms")]
    QueueTimeout { class: String, timeout_ms: u64 },

    #[error("workload was cancelled")]
    Cancelled,

    #[error("workload failed: {0}")]
    WorkloadFailed(String),

    #[error("worker group CPU budget exceeded")]
    WorkerCpuBudgetExceeded,

    #[error("worker wall deadline exceeded")]
    WorkerWallDeadlineExceeded,

    #[error("unknown job: {0}")]
    UnknownJob(String),

    #[error("governor semaphore closed unexpectedly: {0}")]
    SemaphoreClosed(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("system sampler error: {0}")]
    Sampler(String),
}
