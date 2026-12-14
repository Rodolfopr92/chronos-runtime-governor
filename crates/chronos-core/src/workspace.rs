//! Bounded admission for workspace workloads. No editor or transport dependency.
use crate::governor::CooperativeJob;
use crate::{ChronosError, ChronosResult, Governor, TrackedOutput, WorkloadClass, WorkloadRequest};
use std::collections::HashMap;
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

const MAX_CLIENTS: usize = 64;

struct ClientBudget {
    limits: WorkspaceLimits,
    available: WorkspaceCapacity,
}

struct AdmissionState {
    available: WorkspaceCapacity,
    clients: HashMap<String, ClientBudget>,
}

pub(crate) struct Admission {
    pub(crate) limits: WorkspaceLimits,
    state: Mutex<AdmissionState>,
}

impl WorkspaceCapacity {
    fn from_limits(limits: WorkspaceLimits) -> Self {
        Self {
            available_slots: limits.max_outstanding,
            available_memory_mb: limits.memory_budget_mb as usize,
        }
    }

    fn check(&self, memory: usize) -> ChronosResult<()> {
        if self.available_slots == 0 {
            return Err(ChronosError::WorkloadFailed(
                "workspace outstanding job limit reached".into(),
            ));
        }
        if self.available_memory_mb < memory {
            return Err(ChronosError::WorkloadFailed(
                "workspace memory budget exhausted".into(),
            ));
        }
        Ok(())
    }

    fn reserve(&mut self, memory: usize) {
        self.available_slots -= 1;
        self.available_memory_mb -= memory;
    }

    fn release(&mut self, memory: usize) {
        self.available_slots += 1;
        self.available_memory_mb += memory;
    }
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
            state: Mutex::new(AdmissionState {
                available: WorkspaceCapacity::from_limits(limits),
                clients: HashMap::new(),
            }),
        })
    }

    fn register_client(&self, name: &str, limits: WorkspaceLimits) -> ChronosResult<()> {
        if name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || limits.max_outstanding == 0
            || limits.memory_budget_mb == 0
            || limits.max_outstanding > self.limits.max_outstanding
            || limits.memory_budget_mb > self.limits.memory_budget_mb
        {
            return Err(ChronosError::WorkloadFailed(
                "invalid workspace client policy".into(),
            ));
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(client) = state.clients.get(name) {
            if client.limits == limits {
                return Ok(());
            }
            return Err(ChronosError::WorkloadFailed(
                "workspace client already has different limits".into(),
            ));
        }
        if state.clients.len() >= MAX_CLIENTS {
            return Err(ChronosError::WorkloadFailed(
                "workspace client registry full".into(),
            ));
        }
        state.clients.insert(
            name.to_owned(),
            ClientBudget {
                limits,
                available: WorkspaceCapacity::from_limits(limits),
            },
        );
        Ok(())
    }

    fn reserve(
        self: &Arc<Self>,
        client: Option<&str>,
        memory_mb: u32,
    ) -> ChronosResult<Reservation> {
        if memory_mb == 0 || memory_mb > self.limits.memory_budget_mb {
            return Err(ChronosError::WorkloadFailed(
                "workspace memory estimate exceeds policy".into(),
            ));
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let memory = memory_mb as usize;
        state.available.check(memory)?;
        if let Some(name) = client {
            let budget = state
                .clients
                .get_mut(name)
                .ok_or_else(|| ChronosError::WorkloadFailed("unknown workspace client".into()))?;
            budget.available.check(memory)?;
            budget.available.reserve(memory);
        }
        state.available.reserve(memory);
        Ok(Reservation {
            admission: self.clone(),
            client: client.map(str::to_owned),
            memory,
        })
    }

    fn capacity(&self, client: Option<&str>) -> WorkspaceCapacity {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(budget) = client.and_then(|name| state.clients.get(name)) {
            WorkspaceCapacity {
                available_slots: state
                    .available
                    .available_slots
                    .min(budget.available.available_slots),
                available_memory_mb: state
                    .available
                    .available_memory_mb
                    .min(budget.available.available_memory_mb),
            }
        } else {
            state.available
        }
    }
}

struct Reservation {
    admission: Arc<Admission>,
    client: Option<String>,
    memory: usize,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut state = self
            .admission
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.available.release(self.memory);
        if let Some(budget) = self
            .client
            .as_ref()
            .and_then(|name| state.clients.get_mut(name))
        {
            budget.available.release(self.memory);
        }
    }
}

/// All runtimes for one Governor share one admission authority.
/// Different Governors or processes remain independent.
#[derive(Clone)]
pub struct WorkspaceRuntime {
    governor: Governor,
    admission: Arc<Admission>,
    client: Option<String>,
}

impl WorkspaceRuntime {
    pub fn new(governor: Governor, limits: WorkspaceLimits) -> ChronosResult<Self> {
        let admission = governor.workspace_admission(limits)?;
        Ok(Self {
            governor,
            admission,
            client: None,
        })
    }

    /// A trusted host registers stable application IDs, not remote user input.
    /// Reopening the same ID shares its quota. Limits remain fixed for the
    /// lifetime of the shared admission authority. A scoped view cannot mint
    /// other clients. These are quotas, not an authentication boundary.
    pub fn client(&self, name: &str, limits: WorkspaceLimits) -> ChronosResult<Self> {
        if self.client.is_some() {
            return Err(ChronosError::WorkloadFailed(
                "scoped workspace cannot register clients".into(),
            ));
        }
        self.admission.register_client(name, limits)?;
        Ok(Self {
            governor: self.governor.clone(),
            admission: self.admission.clone(),
            client: Some(name.to_owned()),
        })
    }

    /// Effective available capacity: the smaller of global and client budgets.
    /// Unscoped hosts see the global budget.
    pub fn capacity(&self) -> WorkspaceCapacity {
        self.admission.capacity(self.client.as_deref())
    }

    fn prepare(
        &self,
        operation: WorkspaceOperation,
        memory_mb: u32,
    ) -> ChronosResult<(WorkloadRequest, Reservation)> {
        let reservation = self.admission.reserve(self.client.as_deref(), memory_mb)?;
        let request = WorkloadRequest {
            label: match &self.client {
                Some(name) => format!("{}:{}", operation.label(), name),
                None => operation.label().into(),
            },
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
        self.governor.submit_blocking(request, move |token| {
            let _reservation = reservation;
            task(token)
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
