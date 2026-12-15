//! Bounded admission for workspace workloads. No editor or transport dependency.
use crate::governor::CooperativeJob;
use crate::{ChronosError, ChronosResult, Governor, TrackedOutput, WorkloadClass, WorkloadRequest};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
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
const MAX_WAITERS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmissionSnapshot {
    pub waiting: usize,
    pub peak_waiting: usize,
    pub max_wait_usec: u64,
    /// Workspace reservations granted, whether or not registration succeeded.
    pub admitted: u64,
    pub registered: u64,
    pub rolled_back_before_registration: u64,
    pub pending_registration: usize,
    pub rejected: u64,
    pub timed_out: u64,
    pub abandoned: u64,
}

struct Waiter {
    id: u64,
    client: Option<String>,
}

struct ClientBudget {
    limits: WorkspaceLimits,
    available: WorkspaceCapacity,
}

struct AdmissionState {
    available: WorkspaceCapacity,
    clients: HashMap<String, ClientBudget>,
    queue: VecDeque<Waiter>,
    next_id: u64,
    closing: bool,
    stats: AdmissionSnapshot,
}

pub(crate) struct Admission {
    pub(crate) limits: WorkspaceLimits,
    state: Mutex<AdmissionState>,
    changed: watch::Sender<u64>,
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
                queue: VecDeque::new(),
                next_id: 0,
                closing: false,
                stats: AdmissionSnapshot {
                    waiting: 0,
                    peak_waiting: 0,
                    max_wait_usec: 0,
                    admitted: 0,
                    registered: 0,
                    rolled_back_before_registration: 0,
                    pending_registration: 0,
                    rejected: 0,
                    timed_out: 0,
                    abandoned: 0,
                },
            }),
            changed: watch::channel(0).0,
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
        if state.closing {
            return Err(ChronosError::Cancelled);
        }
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

    fn notify(&self) {
        self.changed
            .send_modify(|revision| *revision = revision.wrapping_add(1));
    }

    pub(crate) fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.closing = true;
        self.notify();
    }

    fn validate_estimate(
        &self,
        state: &AdmissionState,
        client: Option<&str>,
        memory: u32,
    ) -> ChronosResult<()> {
        if state.closing {
            return Err(ChronosError::Cancelled);
        }
        let ceiling = match client {
            Some(name) => {
                state
                    .clients
                    .get(name)
                    .ok_or_else(|| ChronosError::WorkloadFailed("unknown workspace client".into()))?
                    .limits
                    .memory_budget_mb
            }
            None => self.limits.memory_budget_mb,
        };
        if memory == 0 || memory > ceiling {
            return Err(ChronosError::WorkloadFailed(
                "workspace memory estimate exceeds policy".into(),
            ));
        }
        Ok(())
    }

    fn take_locked(
        self: &Arc<Self>,
        state: &mut AdmissionState,
        client: Option<&str>,
        memory: usize,
    ) -> ChronosResult<Reservation> {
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
        state.stats.admitted = state.stats.admitted.saturating_add(1);
        state.stats.pending_registration += 1;
        Ok(Reservation {
            admission: self.clone(),
            client: client.map(str::to_owned),
            memory,
            registration: Some(Registration {
                admission: self.clone(),
                registered: false,
            }),
        })
    }

    fn reserve(
        self: &Arc<Self>,
        client: Option<&str>,
        memory_mb: u32,
    ) -> ChronosResult<Reservation> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let result = self
            .validate_estimate(&state, client, memory_mb)
            .and_then(|()| {
                if !state.queue.is_empty() {
                    return Err(ChronosError::WorkloadFailed(
                        "fair workspace queue has precedence".into(),
                    ));
                }
                self.take_locked(&mut state, client, memory_mb as usize)
            });
        if result.is_err() {
            state.stats.rejected = state.stats.rejected.saturating_add(1);
        }
        result
    }

    /// Strict FIFO by admission arrival. At most one queued request per
    /// client (including the unscoped host); no bypass by fail-fast callers.
    /// No class permit or memory is held while waiting.
    async fn reserve_fair(
        self: &Arc<Self>,
        client: Option<&str>,
        memory: u32,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> ChronosResult<Reservation> {
        let mut changed = self.changed.subscribe();
        let queued_at = tokio::time::Instant::now();
        let deadline = queued_at + timeout;
        let id = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(error) = self.validate_estimate(&state, client, memory) {
                state.stats.rejected = state.stats.rejected.saturating_add(1);
                return Err(error);
            }
            if cancel.is_cancelled() {
                return Err(ChronosError::Cancelled);
            }
            if state.queue.is_empty() {
                if let Ok(reservation) = self.take_locked(&mut state, client, memory as usize) {
                    return Ok(reservation);
                }
            }
            if state.queue.len() >= MAX_WAITERS
                || state.queue.iter().any(|w| w.client.as_deref() == client)
            {
                state.stats.rejected = state.stats.rejected.saturating_add(1);
                return Err(ChronosError::WorkloadFailed(
                    "workspace fair queue full or client already waiting".into(),
                ));
            }
            let id = state.next_id;
            state.next_id = state.next_id.wrapping_add(1);
            state.queue.push_back(Waiter {
                id,
                client: client.map(str::to_owned),
            });
            state.stats.peak_waiting = state.stats.peak_waiting.max(state.queue.len());
            id
        };
        let mut waiter = Waiting {
            admission: self.clone(),
            id,
            armed: true,
            timed_out: false,
        };
        loop {
            {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if state.closing || cancel.is_cancelled() {
                    return Err(ChronosError::Cancelled);
                }
                if tokio::time::Instant::now() >= deadline {
                    waiter.timed_out = true;
                    return Err(ChronosError::QueueTimeout {
                        class: "workspace-admission".into(),
                        timeout_ms: timeout.as_millis() as u64,
                    });
                }
                if state.queue.front().is_some_and(|w| w.id == id) {
                    if let Ok(reservation) = self.take_locked(&mut state, client, memory as usize) {
                        state.queue.pop_front();
                        let waited =
                            queued_at.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
                        state.stats.max_wait_usec = state.stats.max_wait_usec.max(waited);
                        waiter.armed = false;
                        self.notify();
                        return Ok(reservation);
                    }
                }
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(ChronosError::Cancelled),
                _ = tokio::time::sleep_until(deadline) => {
                    waiter.timed_out = true;
                    return Err(ChronosError::QueueTimeout { class: "workspace-admission".into(), timeout_ms: timeout.as_millis() as u64 });
                }
                _ = changed.changed() => {}
            }
        }
    }

    fn snapshot(&self) -> AdmissionSnapshot {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        AdmissionSnapshot {
            waiting: state.queue.len(),
            ..state.stats
        }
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

struct Waiting {
    admission: Arc<Admission>,
    id: u64,
    armed: bool,
    timed_out: bool,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut state = self
            .admission
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.queue.retain(|w| w.id != self.id);
        if self.timed_out {
            state.stats.timed_out = state.stats.timed_out.saturating_add(1);
        } else {
            state.stats.abandoned = state.stats.abandoned.saturating_add(1);
        }
        self.admission.notify();
    }
}

struct Registration {
    admission: Arc<Admission>,
    registered: bool,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut state = self
            .admission
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.stats.pending_registration -= 1;
        let counter = if self.registered {
            &mut state.stats.registered
        } else {
            &mut state.stats.rolled_back_before_registration
        };
        *counter = counter.saturating_add(1);
    }
}

struct Reservation {
    admission: Arc<Admission>,
    client: Option<String>,
    memory: usize,
    registration: Option<Registration>,
}

impl Reservation {
    fn register<T>(mut self, submit: impl FnOnce(Self) -> ChronosResult<T>) -> ChronosResult<T> {
        let mut registration = self.registration.take().expect("unclassified grant");
        let result = submit(self);
        registration.registered = result.is_ok();
        result
    }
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
        self.admission.notify();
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

    pub fn admission_snapshot(&self) -> AdmissionSnapshot {
        self.admission.snapshot()
    }

    fn prepare(
        &self,
        operation: WorkspaceOperation,
        memory_mb: u32,
    ) -> ChronosResult<(WorkloadRequest, Reservation)> {
        let reservation = self.admission.reserve(self.client.as_deref(), memory_mb)?;
        Ok((self.request(operation, memory_mb), reservation))
    }

    fn request(&self, operation: WorkspaceOperation, memory_mb: u32) -> WorkloadRequest {
        WorkloadRequest {
            label: match &self.client {
                Some(name) => format!("{}:{}", operation.label(), name),
                None => operation.label().into(),
            },
            class: operation.class(),
            duration_ms: 0,
            memory_hint_mb: memory_mb,
            fail: false,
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
        let (request, reservation) = self.prepare(operation, memory_mb)?;
        reservation.register(|reservation| {
            self.governor
                .submit_cooperative(request, move |token| async move {
                    let _reservation = reservation;
                    task(token).await
                })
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
        reservation.register(|reservation| {
            self.governor.submit_blocking(request, move |token| {
                let _reservation = reservation;
                task(token)
            })
        })
    }

    /// Wait for FIFO admission, then submit to the existing class governor.
    /// The caller owns the pending future; dropping it removes its ticket.
    pub async fn submit_blocking_fair<T, F>(
        &self,
        operation: WorkspaceOperation,
        memory_mb: u32,
        timeout: Duration,
        cancel: &CancellationToken,
        task: F,
    ) -> ChronosResult<CooperativeJob<T>>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken) -> ChronosResult<T> + Send + 'static,
    {
        if timeout > Duration::from_secs(30) {
            return Err(ChronosError::WorkloadFailed(
                "workspace admission timeout exceeds policy".into(),
            ));
        }
        let reservation = self
            .admission
            .reserve_fair(self.client.as_deref(), memory_mb, timeout, cancel)
            .await?;
        if cancel.is_cancelled() {
            return Err(ChronosError::Cancelled);
        }
        reservation.register(|reservation| {
            self.governor
                .submit_blocking(self.request(operation, memory_mb), move |token| {
                    let _reservation = reservation;
                    task(token)
                })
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

#[cfg(test)]
mod registration_tests {
    use super::*;

    #[tokio::test]
    async fn cancellation_after_grant_but_before_registration_rolls_back() {
        let runtime =
            WorkspaceRuntime::new(Governor::default(), WorkspaceLimits::default()).unwrap();
        let cancel = CancellationToken::new();
        let grant = runtime
            .admission
            .reserve_fair(None, 1, Duration::from_secs(1), &cancel)
            .await
            .unwrap();
        assert_eq!(runtime.admission_snapshot().pending_registration, 1);
        cancel.cancel();
        assert!(cancel.is_cancelled());
        drop(grant); // The same Drop as the post-grant cancellation branch.
        let snapshot = runtime.admission_snapshot();
        assert_eq!(
            (
                snapshot.admitted,
                snapshot.registered,
                snapshot.rolled_back_before_registration,
                snapshot.pending_registration
            ),
            (1, 0, 1, 0)
        );
        assert_eq!(
            runtime.capacity(),
            WorkspaceCapacity::from_limits(WorkspaceLimits::default())
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn governor_registration_rejection_does_not_leak_workspace_capacity() {
        let governor = Governor::default();
        let runtime = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default()).unwrap();
        let (release, held) = watch::channel(false);
        let blockers: Vec<_> = (0..256)
            .map(|_| {
                let mut held = held.clone();
                governor
                    .submit_cooperative(
                        runtime.request(WorkspaceOperation::Indexing, 1),
                        |_| async move {
                            let _ = held.wait_for(|release| *release).await;
                            Ok(())
                        },
                    )
                    .unwrap()
            })
            .collect();
        assert!(
            matches!(runtime.submit_blocking(WorkspaceOperation::Indexing, 1, |_| Ok(())),
            Err(ChronosError::WorkloadFailed(message)) if message.contains("governor active job limit"))
        );
        release.send_replace(true);
        tokio::time::timeout(Duration::from_secs(6), async {
            for job in blockers {
                let _ = job.wait().await;
            }
        })
        .await
        .unwrap();
        let snapshot = runtime.admission_snapshot();
        assert_eq!(
            (
                snapshot.admitted,
                snapshot.registered,
                snapshot.rolled_back_before_registration,
                snapshot.pending_registration
            ),
            (1, 0, 1, 0)
        );
        assert_eq!(
            runtime.capacity(),
            WorkspaceCapacity::from_limits(WorkspaceLimits::default())
        );
    }
}
