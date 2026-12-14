//! Bounded admission for workspace workloads. No editor or transport dependency.
use crate::governor::CooperativeJob;
use crate::{ChronosError, ChronosResult, Governor, TrackedOutput, WorkloadClass, WorkloadRequest};
use std::future::Future;
use std::sync::{Arc, Mutex};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

pub(crate) struct Admission {
    pub(crate) limits: WorkspaceLimits,
    capacity: Mutex<WorkspaceCapacity>,
}

impl Admission {
    pub(crate) fn new(limits: WorkspaceLimits) -> ChronosResult<Self> {
        if limits.max_outstanding == 0 || limits.memory_budget_mb == 0 {
            return Err(ChronosError::WorkloadFailed(
                "invalid workspace limits".into(),
            ));
        }
        Ok(Self {
            limits,
            capacity: Mutex::new(WorkspaceCapacity {
                available_slots: limits.max_outstanding,
                available_memory_mb: limits.memory_budget_mb as usize,
            }),
        })
    }

    fn reserve(self: &Arc<Self>, memory_mb: u32) -> ChronosResult<Reservation> {
        if memory_mb == 0 || memory_mb > self.limits.memory_budget_mb {
            return Err(ChronosError::WorkloadFailed(
                "workspace memory estimate exceeds policy".into(),
            ));
        }
        let mut capacity = self.capacity.lock().unwrap_or_else(|e| e.into_inner());
        let memory = memory_mb as usize;
        if capacity.available_slots == 0 {
            return Err(ChronosError::WorkloadFailed(
                "workspace outstanding job limit reached".into(),
            ));
        }
        if capacity.available_memory_mb < memory {
            return Err(ChronosError::WorkloadFailed(
                "workspace memory budget exhausted".into(),
            ));
        }
        capacity.available_slots -= 1;
        capacity.available_memory_mb -= memory;
        Ok(Reservation {
            admission: self.clone(),
            memory,
        })
    }

    fn capacity(&self) -> WorkspaceCapacity {
        *self.capacity.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct Reservation {
    admission: Arc<Admission>,
    memory: usize,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut capacity = self
            .admission
            .capacity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        capacity.available_slots += 1;
        capacity.available_memory_mb += self.memory;
    }
}

/// All runtimes for one Governor share one admission authority.
/// Different Governors or processes remain independent.
#[derive(Clone)]
pub struct WorkspaceRuntime {
    governor: Governor,
    admission: Arc<Admission>,
}

impl WorkspaceRuntime {
    pub fn new(governor: Governor, limits: WorkspaceLimits) -> ChronosResult<Self> {
        let admission = governor.workspace_admission(limits)?;
        Ok(Self {
            governor,
            admission,
        })
    }

    pub fn capacity(&self) -> WorkspaceCapacity {
        self.admission.capacity()
    }

    fn prepare(
        &self,
        operation: WorkspaceOperation,
        memory_mb: u32,
    ) -> ChronosResult<(WorkloadRequest, Reservation)> {
        let reservation = self.admission.reserve(memory_mb)?;
        let request = WorkloadRequest {
            label: operation.label().into(),
            class: operation.class(),
            duration_ms: 0,
            memory_hint_mb: memory_mb,
            fail: false,
        };
        Ok((request, reservation))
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
        let (request, reservation) = self.prepare(operation, memory_mb)?;
        self.governor
            .submit_cooperative(request, move |token| async move {
                let _reservation = reservation;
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
        let (request, reservation) = self.prepare(operation, memory_mb)?;
        self.governor
            .submit_cooperative(request, move |token| async move {
                // The blocking closure owns the reservation even if the outer
                // runtime shuts down before the worker exits.
                tokio::task::spawn_blocking(move || {
                    let _reservation = reservation;
                    task(token)
                })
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
