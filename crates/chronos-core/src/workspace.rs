//! Bounded admission for workspace workloads. No editor or transport dependency.
use crate::governor::CooperativeJob;
use crate::{ChronosError, ChronosResult, Governor, TrackedOutput, WorkloadClass, WorkloadRequest};
use std::future::Future;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceOperation {
    DocumentConversion,
    AttachmentProcessing,
    Indexing,
    AiInference,
    FileSync,
}

impl WorkspaceOperation {
    fn class(self) -> WorkloadClass {
        match self {
            Self::DocumentConversion | Self::AiInference => WorkloadClass::Heavy,
            Self::AttachmentProcessing | Self::Indexing | Self::FileSync => WorkloadClass::Ingest,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::DocumentConversion => "workspace:convert",
            Self::AttachmentProcessing => "workspace:attachment",
            Self::Indexing => "workspace:index",
            Self::AiInference => "workspace:inference",
            Self::FileSync => "workspace:sync",
        }
    }
}

/// Budgets are admission estimates, not measured RSS or operating-system limits.
#[derive(Debug, Clone, Copy)]
pub struct WorkspaceLimits {
    pub max_outstanding: usize,
    pub memory_budget_mb: u32,
}

impl Default for WorkspaceLimits {
    fn default() -> Self {
        Self {
            max_outstanding: 8,
            memory_budget_mb: 512,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceCapacity {
    pub available_slots: usize,
    pub available_memory_mb: usize,
}

/// Clone this shared authority instead of creating one per application.
#[derive(Clone)]
pub struct WorkspaceRuntime {
    governor: Governor,
    slots: Arc<Semaphore>,
    memory: Arc<Semaphore>,
    limits: WorkspaceLimits,
}

impl WorkspaceRuntime {
    pub fn new(governor: Governor, limits: WorkspaceLimits) -> ChronosResult<Self> {
        if limits.max_outstanding == 0
            || limits.max_outstanding > Semaphore::MAX_PERMITS
            || limits.memory_budget_mb == 0
            || limits.memory_budget_mb as usize > Semaphore::MAX_PERMITS
        {
            return Err(ChronosError::WorkloadFailed(
                "invalid workspace limits".into(),
            ));
        }
        Ok(Self {
            governor,
            slots: Arc::new(Semaphore::new(limits.max_outstanding)),
            memory: Arc::new(Semaphore::new(limits.memory_budget_mb as usize)),
            limits,
        })
    }

    pub fn capacity(&self) -> WorkspaceCapacity {
        WorkspaceCapacity {
            available_slots: self.slots.available_permits(),
            available_memory_mb: self.memory.available_permits(),
        }
    }

    /// Fail fast rather than growing an unbounded queue. Reservations include
    /// queued jobs and are held by the supervised future, not by its caller.
    pub fn submit<T, F, Fut>(
        &self,
        operation: WorkspaceOperation,
        memory_mb: u32,
        task: F,
    ) -> ChronosResult<CooperativeJob<T>>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken) -> Fut + Send + 'static,
        Fut: Future<Output = ChronosResult<T>> + Send + 'static,
    {
        if memory_mb == 0 || memory_mb > self.limits.memory_budget_mb {
            return Err(ChronosError::WorkloadFailed(
                "workspace memory estimate exceeds policy".into(),
            ));
        }
        let slot = self.slots.clone().try_acquire_owned().map_err(|_| {
            ChronosError::WorkloadFailed("workspace outstanding job limit reached".into())
        })?;
        let memory = self
            .memory
            .clone()
            .try_acquire_many_owned(memory_mb)
            .map_err(|_| {
                ChronosError::WorkloadFailed("workspace memory budget exhausted".into())
            })?;
        let request = WorkloadRequest {
            label: operation.label().into(),
            class: operation.class(),
            duration_ms: 0,
            memory_hint_mb: memory_mb,
            fail: false,
        };
        self.governor
            .submit_cooperative(request, move |token| async move {
                let (_slot, _memory) = (slot, memory);
                task(token).await
            })
    }

    /// Blocking workers must check the token at safe checkpoints. Never detach
    /// an inner blocking task: its join is awaited even after cancellation.
    pub fn submit_blocking<T, F>(
        &self,
        operation: WorkspaceOperation,
        memory_mb: u32,
        task: F,
    ) -> ChronosResult<CooperativeJob<T>>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken) -> ChronosResult<T> + Send + 'static,
    {
        self.submit(operation, memory_mb, move |token| async move {
            tokio::task::spawn_blocking(move || task(token))
                .await
                .map_err(|_| {
                    ChronosError::WorkloadFailed("blocking workspace task stopped".into())
                })?
        })
    }

    pub async fn run<T, F, Fut>(
        &self,
        operation: WorkspaceOperation,
        memory_mb: u32,
        task: F,
    ) -> ChronosResult<TrackedOutput<T>>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken) -> Fut + Send + 'static,
        Fut: Future<Output = ChronosResult<T>> + Send + 'static,
    {
        self.submit(operation, memory_mb, task)?.wait().await
    }
}
