use crate::config::{GovernorConfig, PoolPolicy};
use crate::error::{ChronosError, ChronosResult};
use crate::workspace::{Admission, WorkspaceLimits};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, watch, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadClass {
    Heavy,
    Ingest,
}

impl WorkloadClass {
    fn label(self) -> &'static str {
        match self {
            Self::Heavy => "heavy",
            Self::Ingest => "ingest",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkloadRequest {
    pub label: String,
    pub class: WorkloadClass,
    pub duration_ms: u64,
    pub memory_hint_mb: u32,
    pub fail: bool,
}

impl WorkloadRequest {
    pub fn demo(label: impl Into<String>, class: WorkloadClass, duration_ms: u64) -> Self {
        Self {
            label: label.into(),
            class,
            duration_ms,
            memory_hint_mb: 0,
            fail: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
    TimedOut,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSnapshot {
    pub id: Uuid,
    pub label: String,
    pub class: WorkloadClass,
    pub state: JobState,
    pub memory_hint_mb: u32,
    pub queued_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub wait_ms: Option<u64>,
    pub run_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolSnapshot {
    pub class: WorkloadClass,
    pub capacity: usize,
    pub available: usize,
    pub running: usize,
    pub queued: usize,
    pub wait_timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GovernorSnapshot {
    pub captured_at: DateTime<Utc>,
    pub heavy: PoolSnapshot,
    pub ingest: PoolSnapshot,
    pub jobs: Vec<JobSnapshot>,
    pub total_completed: u64,
    pub total_failed: u64,
    pub total_cancelled: u64,
    pub total_timed_out: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GovernorEvent {
    pub sequence: u64,
    pub emitted_at: DateTime<Utc>,
    pub job: JobSnapshot,
}

#[derive(Debug)]
pub struct TrackedOutput<T> {
    pub job_id: Uuid,
    pub output: T,
}

/// An owned job. Dropping this handle detaches the observer, not the work.
/// Cancellation is cooperative: the task must stop and return Cancelled.
/// Use Governor::submit_blocking for blocking work; do not detach child work.
pub struct CooperativeJob<T> {
    id: Uuid,
    token: CancellationToken,
    join: JoinHandle<ChronosResult<T>>,
}

impl<T> CooperativeJob<T> {
    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn cancel(&self) {
        self.token.cancel();
    }

    /// A cancellation-only handle; it does not own the execution or its permit.
    pub fn cancellation_token(&self) -> CancellationToken {
        self.token.clone()
    }

    pub async fn wait(self) -> ChronosResult<TrackedOutput<T>> {
        let output = self.join.await.map_err(|_| {
            ChronosError::WorkloadFailed("job execution panicked or stopped".into())
        })??;
        Ok(TrackedOutput {
            job_id: self.id,
            output,
        })
    }
}

#[derive(Debug, Default)]
struct Counters {
    sequence: u64,
    completed: u64,
    failed: u64,
    cancelled: u64,
    timed_out: u64,
}

#[derive(Default)]
struct Ledger {
    jobs: HashMap<Uuid, JobSnapshot>,
    order: VecDeque<Uuid>,
    cancellations: HashMap<Uuid, CancellationToken>,
    counters: Counters,
    closing: bool,
    outstanding: usize,
}

/// Ensures a dropped observer future or unwinding task cannot strand an active job.
/// Normal completion is idempotent: finish ignores already-terminal jobs.
struct JobGuard {
    governor: Governor,
    id: Uuid,
    queued: Instant,
}

impl JobGuard {
    fn finish_dropped(&self) {
        let (state, message) = if std::thread::panicking() {
            (JobState::Failed, "job unwound")
        } else {
            (JobState::Cancelled, "job execution dropped")
        };
        self.governor
            .finish(self.id, state, None, Some(message.into()), None);
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        self.finish_dropped();
        let mut ledger = self.governor.ledger();
        ledger.outstanding -= 1;
        self.governor.outstanding.send_replace(ledger.outstanding);
    }
}

// Drop first finalizes ledger, then releases the class permit, then the guard
// decrements the drain count. The actual blocking worker owns this value.
struct RunningPermit {
    _permit: OwnedSemaphorePermit,
    guard: JobGuard,
    wait_ms: u64,
    started: Instant,
}

impl Drop for RunningPermit {
    fn drop(&mut self) {
        self.guard.finish_dropped();
    }
}

#[derive(Clone)]
pub struct Governor {
    config: Arc<GovernorConfig>,
    heavy: Arc<Semaphore>,
    ingest: Arc<Semaphore>,
    ledger: Arc<Mutex<Ledger>>,
    workspace: Arc<Mutex<Weak<Admission>>>,
    events: broadcast::Sender<GovernorEvent>,
    outstanding: Arc<watch::Sender<usize>>,
}

impl Governor {
    pub fn new(config: GovernorConfig) -> Self {
        Self::try_new(config).expect("valid governor configuration")
    }

    /// Use this constructor for externally supplied configuration.
    pub fn try_new(config: GovernorConfig) -> ChronosResult<Self> {
        if [config.heavy.capacity, config.ingest.capacity]
            .iter()
            .any(|&capacity| capacity == 0 || capacity > Semaphore::MAX_PERMITS)
        {
            return Err(ChronosError::WorkloadFailed(
                "invalid governor pool capacity".into(),
            ));
        }
        // Bound configurable retained metadata as well as live execution.
        if config.retained_jobs > 10_000 {
            return Err(ChronosError::WorkloadFailed(
                "governor history limit exceeds 10000".into(),
            ));
        }
        let (events, _) = broadcast::channel(256);
        let (outstanding, _) = watch::channel(0);
        Ok(Self {
            heavy: Arc::new(Semaphore::new(config.heavy.capacity)),
            ingest: Arc::new(Semaphore::new(config.ingest.capacity)),
            config: Arc::new(config),
            ledger: Arc::new(Mutex::new(Ledger::default())),
            workspace: Arc::new(Mutex::new(Weak::new())),
            events,
            outstanding: Arc::new(outstanding),
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<GovernorEvent> {
        self.events.subscribe()
    }

    /// Compatibility entry point: a rejected request gets a terminal failed
    /// ledger entry rather than a running task. New callers should use the
    /// fallible variant to receive admission errors directly.
    pub async fn spawn_simulated(&self, request: WorkloadRequest) -> Uuid {
        let class = request.class;
        let memory_hint_mb = request.memory_hint_mb;
        match self.try_spawn_simulated(request) {
            Ok(id) => id,
            Err(error) => {
                let id = Uuid::new_v4();
                let now = Utc::now();
                let job = JobSnapshot {
                    id,
                    label: "rejected demo workload".into(),
                    class,
                    state: JobState::Failed,
                    memory_hint_mb,
                    queued_at: now,
                    started_at: None,
                    finished_at: Some(now),
                    wait_ms: Some(0),
                    run_ms: None,
                    error: Some(error.to_string()),
                };
                let mut ledger = self.ledger();
                ledger.jobs.insert(id, job.clone());
                ledger.order.push_back(id);
                ledger.counters.failed += 1;
                self.emit(&mut ledger, job);
                self.prune_history(&mut ledger);
                id
            }
        }
    }

    pub fn try_spawn_simulated(&self, request: WorkloadRequest) -> ChronosResult<Uuid> {
        if request.label.len() > 256 || request.duration_ms > 60_000 {
            return Err(ChronosError::WorkloadFailed(
                "demo request exceeds label or duration limit".into(),
            ));
        }
        tokio::runtime::Handle::try_current()
            .map_err(|_| ChronosError::WorkloadFailed("Tokio runtime required".into()))?;
        let guard = self.try_register_with(Uuid::new_v4(), &request, CancellationToken::new())?;
        Ok(self.start_simulated(request, guard))
    }

    fn start_simulated(&self, request: WorkloadRequest, guard: JobGuard) -> Uuid {
        let job_id = guard.id;
        let governor = self.clone();
        tokio::spawn(async move {
            let duration = Duration::from_millis(request.duration_ms);
            let should_fail = request.fail;
            let task = async move {
                tokio::time::sleep(duration).await;
                if should_fail {
                    Err(ChronosError::WorkloadFailed(
                        "synthetic failure requested".into(),
                    ))
                } else {
                    Ok(())
                }
            };
            let _ = governor.run_registered(guard, request, task).await;
        });
        job_id
    }

    pub async fn run_guarded<T, F>(
        &self,
        request: WorkloadRequest,
        task: F,
    ) -> ChronosResult<TrackedOutput<T>>
    where
        T: Send,
        F: Future<Output = ChronosResult<T>> + Send,
    {
        let guard = self.try_register_with(Uuid::new_v4(), &request, CancellationToken::new())?;
        let job_id = guard.id;
        let output = self.run_registered(guard, request, task).await?;
        Ok(TrackedOutput { job_id, output })
    }

    /// Submit an owned, cancellation-aware job from a Tokio runtime.
    /// The task receives a token and must return only after all its work has stopped.
    /// Unlike run_guarded, cancelling does not drop the task's future or release
    /// its permit early. Use submit_blocking for blocking operations; this API
    /// cannot supervise detached child tasks. A successful return remains
    /// success even if cancellation was requested concurrently with completion.
    pub fn submit_cooperative<T, F, Fut>(
        &self,
        request: WorkloadRequest,
        task: F,
    ) -> ChronosResult<CooperativeJob<T>>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken) -> Fut + Send + 'static,
        Fut: Future<Output = ChronosResult<T>> + Send + 'static,
    {
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| ChronosError::WorkloadFailed("Tokio runtime required".into()))?;
        let id = Uuid::new_v4();
        let token = CancellationToken::new();
        let guard = self.try_register_with(id, &request, token.clone())?;
        let governor = self.clone();
        let join = runtime.spawn(async move {
            let (running, token) = governor.acquire(guard, &request).await?;
            let result = if token.is_cancelled() {
                Err(ChronosError::Cancelled)
            } else {
                task(token).await
            };
            governor.complete(&running, &result);
            drop(running);
            result
        });
        Ok(CooperativeJob { id, token, join })
    }

    /// Own both the ledger lifetime and the class permit inside the actual
    /// blocking closure. Dropping its async join observer cannot release them.
    pub fn submit_blocking<T, F>(
        &self,
        request: WorkloadRequest,
        task: F,
    ) -> ChronosResult<CooperativeJob<T>>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken) -> ChronosResult<T> + Send + 'static,
    {
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| ChronosError::WorkloadFailed("Tokio runtime required".into()))?;
        let id = Uuid::new_v4();
        let token = CancellationToken::new();
        let guard = self.try_register_with(id, &request, token.clone())?;
        let governor = self.clone();
        let join = runtime.spawn(async move {
            let (running, token) = governor.acquire(guard, &request).await?;
            tokio::task::spawn_blocking(move || {
                let result = if token.is_cancelled() {
                    Err(ChronosError::Cancelled)
                } else {
                    task(token)
                };
                governor.complete(&running, &result);
                drop(running);
                result
            })
            .await
            .map_err(|_| {
                ChronosError::WorkloadFailed("blocking worker panicked or stopped".into())
            })?
        });
        Ok(CooperativeJob { id, token, join })
    }

    /// Permanently close this Governor to new work and request cancellation
    /// of all registered jobs. Running blocking work must exit cooperatively.
    pub fn begin_shutdown(&self) {
        let tokens = {
            let mut ledger = self.ledger();
            ledger.closing = true;
            ledger.cancellations.values().cloned().collect::<Vec<_>>()
        };
        if let Some(admission) = self
            .workspace
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upgrade()
        {
            admission.close();
        }
        for token in tokens {
            token.cancel();
        }
    }

    /// Wait for actual execution owners and class permits to be released.
    /// False means the deadline elapsed; admission remains closed.
    pub async fn shutdown(&self, timeout: Duration) -> bool {
        self.begin_shutdown();
        let mut outstanding = self.outstanding.subscribe();
        tokio::time::timeout(timeout, async {
            loop {
                if *outstanding.borrow_and_update() == 0 {
                    break;
                }
                if outstanding.changed().await.is_err() {
                    break;
                }
            }
        })
        .await
        .is_ok()
    }

    pub(crate) fn workspace_admission(
        &self,
        limits: WorkspaceLimits,
    ) -> ChronosResult<Arc<Admission>> {
        let mut current = self.workspace.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(admission) = current.upgrade() {
            if admission.limits != limits {
                return Err(ChronosError::WorkloadFailed(
                    "workspace already has different admission limits".into(),
                ));
            }
            return Ok(admission);
        }
        let admission = Arc::new(Admission::new(limits)?);
        if self.ledger().closing {
            admission.close();
        }
        *current = Arc::downgrade(&admission);
        Ok(admission)
    }

    fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub async fn cancel(&self, job_id: Uuid) -> ChronosResult<()> {
        let token = self
            .ledger()
            .cancellations
            .get(&job_id)
            .cloned()
            .ok_or_else(|| ChronosError::UnknownJob(job_id.to_string()))?;
        token.cancel();
        Ok(())
    }

    pub async fn snapshot(&self) -> GovernorSnapshot {
        let ledger = self.ledger();
        let jobs: Vec<JobSnapshot> = ledger
            .order
            .iter()
            .filter_map(|id| ledger.jobs.get(id).cloned())
            .rev()
            .collect();
        let counters = &ledger.counters;
        GovernorSnapshot {
            captured_at: Utc::now(),
            heavy: self.pool_snapshot(WorkloadClass::Heavy, &jobs),
            ingest: self.pool_snapshot(WorkloadClass::Ingest, &jobs),
            jobs,
            total_completed: counters.completed,
            total_failed: counters.failed,
            total_cancelled: counters.cancelled,
            total_timed_out: counters.timed_out,
        }
    }

    fn try_register_with(
        &self,
        job_id: Uuid,
        request: &WorkloadRequest,
        token: CancellationToken,
    ) -> ChronosResult<JobGuard> {
        if request.label.len() > 256 {
            return Err(ChronosError::WorkloadFailed(
                "workload label exceeds 256 bytes".into(),
            ));
        }
        let mut ledger = self.ledger();
        if ledger.closing {
            return Err(ChronosError::WorkloadFailed(
                "governor is shutting down".into(),
            ));
        }
        // Bound actual execution owners, not just visible ledger records.
        if ledger.outstanding >= 256 {
            return Err(ChronosError::WorkloadFailed(
                "governor active job limit reached".into(),
            ));
        }
        Ok(self.insert_job(&mut ledger, job_id, request, token))
    }

    fn insert_job(
        &self,
        ledger: &mut Ledger,
        job_id: Uuid,
        request: &WorkloadRequest,
        token: CancellationToken,
    ) -> JobGuard {
        let job = JobSnapshot {
            id: job_id,
            label: request.label.clone(),
            class: request.class,
            state: JobState::Queued,
            memory_hint_mb: request.memory_hint_mb,
            queued_at: Utc::now(),
            started_at: None,
            finished_at: None,
            wait_ms: None,
            run_ms: None,
            error: None,
        };
        ledger.jobs.insert(job_id, job.clone());
        ledger.cancellations.insert(job_id, token);
        ledger.outstanding += 1;
        self.outstanding.send_replace(ledger.outstanding);
        ledger.order.push_back(job_id);
        self.emit(ledger, job);
        JobGuard {
            governor: self.clone(),
            id: job_id,
            queued: Instant::now(),
        }
    }

    fn prune_history(&self, ledger: &mut Ledger) {
        let terminal =
            |job: &JobSnapshot| !matches!(job.state, JobState::Queued | JobState::Running);
        let mut excess = ledger
            .jobs
            .values()
            .filter(|job| terminal(job))
            .count()
            .saturating_sub(self.config.retained_jobs);
        let Ledger { jobs, order, .. } = ledger;
        order.retain(|id| {
            if excess > 0 && jobs.get(id).is_some_and(terminal) {
                jobs.remove(id);
                excess -= 1;
                false
            } else {
                true
            }
        });
    }

    async fn run_registered<T, F>(
        &self,
        guard: JobGuard,
        request: WorkloadRequest,
        task: F,
    ) -> ChronosResult<T>
    where
        T: Send,
        F: Future<Output = ChronosResult<T>> + Send,
    {
        let (running, token) = self.acquire(guard, &request).await?;
        let result = tokio::select! {
            biased;
            _ = token.cancelled() => Err(ChronosError::Cancelled),
            output = task => output,
        };
        self.complete(&running, &result);
        drop(running);
        result
    }

    async fn acquire(
        &self,
        guard: JobGuard,
        request: &WorkloadRequest,
    ) -> ChronosResult<(RunningPermit, CancellationToken)> {
        let job_id = guard.id;
        let queued = guard.queued;
        let token = self
            .ledger()
            .cancellations
            .get(&job_id)
            .cloned()
            .ok_or_else(|| ChronosError::UnknownJob(job_id.to_string()))?;
        let (semaphore, policy) = self.pool(request.class);
        let acquire = semaphore.acquire_owned();
        let remaining = policy.timeout().saturating_sub(queued.elapsed());

        let permit: OwnedSemaphorePermit = tokio::select! {
            biased;
            _ = token.cancelled() => {
                self.finish(job_id, JobState::Cancelled, None, Some("cancelled while queued".into()), Some(queued.elapsed().as_millis() as u64));
                return Err(ChronosError::Cancelled);
            }
            result = tokio::time::timeout(remaining, acquire) => {
                match result {
                    Ok(Ok(permit)) => permit,
                    Ok(Err(_)) => {
                        let error = ChronosError::SemaphoreClosed(request.class.label().into());
                        self.finish(job_id, JobState::Failed, None, Some(error.to_string()), Some(queued.elapsed().as_millis() as u64));
                        return Err(error);
                    }
                    Err(_) => {
                        let error = ChronosError::QueueTimeout {
                            class: request.class.label().into(),
                            timeout_ms: policy.wait_timeout_ms,
                        };
                        self.finish(job_id, JobState::TimedOut, None, Some(error.to_string()), Some(queued.elapsed().as_millis() as u64));
                        return Err(error);
                    }
                }
            }
        };
        // A timeout can poll an immediately-ready semaphore first, even after
        // its deadline. Enforce a nonzero policy from actual registration.
        if policy.wait_timeout_ms != 0 && queued.elapsed() >= policy.timeout() {
            let error = ChronosError::QueueTimeout {
                class: request.class.label().into(),
                timeout_ms: policy.wait_timeout_ms,
            };
            self.finish(
                job_id,
                JobState::TimedOut,
                None,
                Some(error.to_string()),
                Some(queued.elapsed().as_millis() as u64),
            );
            drop(permit);
            return Err(error);
        }
        let wait_ms = queued.elapsed().as_millis() as u64;
        if !self.mark_running(job_id, wait_ms, &token) {
            self.finish(
                job_id,
                JobState::Cancelled,
                None,
                Some("cancelled before execution".into()),
                Some(wait_ms),
            );
            drop(permit);
            return Err(ChronosError::Cancelled);
        }
        Ok((
            RunningPermit {
                _permit: permit,
                guard,
                wait_ms,
                started: Instant::now(),
            },
            token,
        ))
    }

    fn complete<T>(&self, running: &RunningPermit, result: &ChronosResult<T>) {
        let (state, error) = match result {
            Ok(_) => (JobState::Completed, None),
            Err(ChronosError::Cancelled) => {
                (JobState::Cancelled, Some("cancelled by observer".into()))
            }
            Err(error) => (JobState::Failed, Some(error.to_string())),
        };
        self.finish(
            running.guard.id,
            state,
            Some(running.started.elapsed().as_millis() as u64),
            error,
            Some(running.wait_ms),
        );
    }

    fn pool(&self, class: WorkloadClass) -> (Arc<Semaphore>, PoolPolicy) {
        match class {
            WorkloadClass::Heavy => (self.heavy.clone(), self.config.heavy.clone()),
            WorkloadClass::Ingest => (self.ingest.clone(), self.config.ingest.clone()),
        }
    }

    fn pool_snapshot(&self, class: WorkloadClass, jobs: &[JobSnapshot]) -> PoolSnapshot {
        let (capacity, available, timeout) = match class {
            WorkloadClass::Heavy => (
                self.config.heavy.capacity,
                self.heavy.available_permits(),
                self.config.heavy.wait_timeout_ms,
            ),
            WorkloadClass::Ingest => (
                self.config.ingest.capacity,
                self.ingest.available_permits(),
                self.config.ingest.wait_timeout_ms,
            ),
        };
        PoolSnapshot {
            class,
            capacity,
            available,
            running: jobs
                .iter()
                .filter(|job| job.class == class && job.state == JobState::Running)
                .count(),
            queued: jobs
                .iter()
                .filter(|job| job.class == class && job.state == JobState::Queued)
                .count(),
            wait_timeout_ms: timeout,
        }
    }

    fn mark_running(&self, job_id: Uuid, wait_ms: u64, token: &CancellationToken) -> bool {
        let mut ledger = self.ledger();
        // Admission closure and promotion share the same lock. A queued job
        // cannot promote after shutdown starts, even before its token is signalled.
        if ledger.closing || token.is_cancelled() {
            return false;
        }
        let Some(job) = ledger.jobs.get_mut(&job_id) else {
            return false;
        };
        job.state = JobState::Running;
        job.started_at = Some(Utc::now());
        job.wait_ms = Some(wait_ms);
        let event = job.clone();
        self.emit(&mut ledger, event);
        true
    }

    fn finish(
        &self,
        job_id: Uuid,
        state: JobState,
        run_ms: Option<u64>,
        error: Option<String>,
        wait_ms: Option<u64>,
    ) {
        let mut ledger = self.ledger();
        let Some(job) = ledger.jobs.get_mut(&job_id) else {
            return;
        };
        if !matches!(job.state, JobState::Queued | JobState::Running) {
            return;
        }
        job.state = state;
        job.finished_at = Some(Utc::now());
        if run_ms.is_some() {
            job.run_ms = run_ms;
        }
        if wait_ms.is_some() {
            job.wait_ms = wait_ms;
        }
        job.error = error.map(|message| {
            // Copy only the bounded prefix: String::truncate alone retains
            // the original allocation, defeating a retained-memory bound.
            let mut end = message.len().min(4096);
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            message[..end].to_owned()
        });
        let event = job.clone();
        let token = ledger.cancellations.remove(&job_id);
        match state {
            JobState::Completed => ledger.counters.completed += 1,
            JobState::Failed => ledger.counters.failed += 1,
            JobState::Cancelled => ledger.counters.cancelled += 1,
            JobState::TimedOut => ledger.counters.timed_out += 1,
            _ => {}
        }
        self.emit(&mut ledger, event);
        self.prune_history(&mut ledger);
        drop(ledger);
        if let Some(token) = token.filter(|_| state != JobState::Completed) {
            token.cancel();
        }
    }

    // Serialize sequence allocation and publication with the state transition.
    // No await or user code is executed while the ledger mutex is held.
    fn emit(&self, ledger: &mut Ledger, job: JobSnapshot) {
        ledger.counters.sequence += 1;
        let _ = self.events.send(GovernorEvent {
            sequence: ledger.counters.sequence,
            emitted_at: Utc::now(),
            job,
        });
    }
}

impl Default for Governor {
    fn default() -> Self {
        Self::new(GovernorConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallible_configuration_rejects_invalid_capacity() {
        let mut config = GovernorConfig::default();
        config.heavy.capacity = 0;
        assert!(Governor::try_new(config).is_err());
    }

    #[tokio::test]
    async fn metadata_bounds_apply_to_real_jobs() {
        let governor = Governor::default();
        assert!(governor
            .submit_cooperative(
                WorkloadRequest::demo("x".repeat(257), WorkloadClass::Heavy, 0),
                |_| async { Ok(()) },
            )
            .is_err());
        let job = governor
            .submit_cooperative(
                WorkloadRequest::demo("error", WorkloadClass::Heavy, 0),
                |_| async { Err::<(), _>(ChronosError::WorkloadFailed("é".repeat(3000))) },
            )
            .unwrap();
        assert!(job.wait().await.is_err());
        let snapshot = governor.snapshot().await;
        let error = snapshot.jobs[0].error.as_ref().unwrap();
        assert!(error.len() <= 4096);
        assert!(error.ends_with('é'));
        assert_eq!(snapshot.total_failed, 1);
        assert!(Governor::try_new(GovernorConfig {
            retained_jobs: 10_001,
            ..GovernorConfig::default()
        })
        .is_err());
    }

    #[tokio::test]
    async fn bounded_submissions_reject_overload_and_recover() {
        let governor = Governor::default();
        let mut ids = Vec::new();
        for _ in 0..256 {
            ids.push(
                governor
                    .try_spawn_simulated(WorkloadRequest::demo(
                        "bounded",
                        WorkloadClass::Heavy,
                        60_000,
                    ))
                    .unwrap(),
            );
        }
        assert!(governor
            .try_spawn_simulated(WorkloadRequest::demo("extra", WorkloadClass::Heavy, 1))
            .is_err());
        let rejected = governor
            .spawn_simulated(WorkloadRequest::demo("legacy", WorkloadClass::Heavy, 1))
            .await;
        let snapshot = governor.snapshot().await;
        assert_eq!(snapshot.total_failed, 1);
        assert!(snapshot
            .jobs
            .iter()
            .any(|job| job.id == rejected && job.state == JobState::Failed));
        for id in ids {
            governor.cancel(id).await.unwrap();
        }
        tokio::time::timeout(Duration::from_secs(5), async {
            while governor.snapshot().await.total_cancelled != 256 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(governor
            .try_spawn_simulated(WorkloadRequest::demo("recovered", WorkloadClass::Heavy, 1))
            .is_ok());
    }

    fn short_config() -> GovernorConfig {
        GovernorConfig {
            heavy: PoolPolicy {
                capacity: 1,
                wait_timeout_ms: 80,
            },
            ingest: PoolPolicy {
                capacity: 2,
                wait_timeout_ms: 80,
            },
            retained_jobs: 50,
        }
    }

    #[tokio::test]
    async fn heavy_pool_serializes_work() {
        let governor = Governor::new(short_config());
        governor
            .spawn_simulated(WorkloadRequest::demo("heavy-a", WorkloadClass::Heavy, 120))
            .await;
        governor
            .spawn_simulated(WorkloadRequest::demo("heavy-b", WorkloadClass::Heavy, 120))
            .await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        let snapshot = governor.snapshot().await;
        assert_eq!(snapshot.heavy.running, 1);
        assert_eq!(snapshot.heavy.queued, 1);
    }

    #[tokio::test]
    async fn ingest_pool_allows_two_concurrent_jobs() {
        let governor = Governor::new(short_config());
        for label in ["ingest-a", "ingest-b", "ingest-c"] {
            governor
                .spawn_simulated(WorkloadRequest::demo(label, WorkloadClass::Ingest, 120))
                .await;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        let snapshot = governor.snapshot().await;
        assert_eq!(snapshot.ingest.running, 2);
        assert_eq!(snapshot.ingest.queued, 1);
    }

    #[tokio::test]
    async fn queued_workload_times_out() {
        let governor = Governor::new(short_config());
        governor
            .spawn_simulated(WorkloadRequest::demo("holder", WorkloadClass::Heavy, 250))
            .await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        governor
            .spawn_simulated(WorkloadRequest::demo("timeout", WorkloadClass::Heavy, 10))
            .await;
        tokio::time::sleep(Duration::from_millis(120)).await;
        let snapshot = governor.snapshot().await;
        assert!(snapshot
            .jobs
            .iter()
            .any(|job| job.label == "timeout" && job.state == JobState::TimedOut));
    }

    #[tokio::test]
    async fn cancellation_releases_permit() {
        let governor = Governor::new(short_config());
        let id = governor
            .spawn_simulated(WorkloadRequest::demo(
                "cancel-me",
                WorkloadClass::Heavy,
                500,
            ))
            .await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        governor.cancel(id).await.expect("cancel");
        tokio::time::sleep(Duration::from_millis(30)).await;
        let snapshot = governor.snapshot().await;
        assert_eq!(snapshot.heavy.available, 1);
        assert!(snapshot
            .jobs
            .iter()
            .any(|job| job.id == id && job.state == JobState::Cancelled));
    }

    #[tokio::test]
    async fn failed_workload_releases_permit() {
        let governor = Governor::new(short_config());
        let mut request = WorkloadRequest::demo("fail-me", WorkloadClass::Heavy, 10);
        request.fail = true;
        governor.spawn_simulated(request).await;
        tokio::time::sleep(Duration::from_millis(40)).await;
        let snapshot = governor.snapshot().await;
        assert_eq!(snapshot.heavy.available, 1);
        assert_eq!(snapshot.total_failed, 1);
    }
}
