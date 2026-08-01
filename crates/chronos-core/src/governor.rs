use crate::config::{GovernorConfig, PoolPolicy};
use crate::error::{ChronosError, ChronosResult};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, OwnedSemaphorePermit, RwLock, Semaphore};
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

#[derive(Debug, Default)]
struct Counters {
    sequence: u64,
    completed: u64,
    failed: u64,
    cancelled: u64,
    timed_out: u64,
}

#[derive(Clone)]
pub struct Governor {
    config: Arc<GovernorConfig>,
    heavy: Arc<Semaphore>,
    ingest: Arc<Semaphore>,
    jobs: Arc<RwLock<HashMap<Uuid, JobSnapshot>>>,
    order: Arc<RwLock<VecDeque<Uuid>>>,
    cancellations: Arc<RwLock<HashMap<Uuid, CancellationToken>>>,
    counters: Arc<RwLock<Counters>>,
    events: broadcast::Sender<GovernorEvent>,
}

impl Governor {
    pub fn new(config: GovernorConfig) -> Self {
        assert!(config.heavy.capacity > 0, "heavy capacity must be positive");
        assert!(
            config.ingest.capacity > 0,
            "ingest capacity must be positive"
        );
        let (events, _) = broadcast::channel(256);
        Self {
            heavy: Arc::new(Semaphore::new(config.heavy.capacity)),
            ingest: Arc::new(Semaphore::new(config.ingest.capacity)),
            config: Arc::new(config),
            jobs: Arc::new(RwLock::new(HashMap::new())),
            order: Arc::new(RwLock::new(VecDeque::new())),
            cancellations: Arc::new(RwLock::new(HashMap::new())),
            counters: Arc::new(RwLock::new(Counters::default())),
            events,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<GovernorEvent> {
        self.events.subscribe()
    }

    pub async fn spawn_simulated(&self, request: WorkloadRequest) -> Uuid {
        let job_id = self.register(&request).await;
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
            let _ = governor.run_registered(job_id, request, task).await;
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
        let job_id = self.register(&request).await;
        let output = self.run_registered(job_id, request, task).await?;
        Ok(TrackedOutput { job_id, output })
    }

    pub async fn cancel(&self, job_id: Uuid) -> ChronosResult<()> {
        let token = self
            .cancellations
            .read()
            .await
            .get(&job_id)
            .cloned()
            .ok_or_else(|| ChronosError::UnknownJob(job_id.to_string()))?;
        token.cancel();
        Ok(())
    }

    pub async fn snapshot(&self) -> GovernorSnapshot {
        let order = self.order.read().await;
        let jobs_map = self.jobs.read().await;
        let jobs: Vec<JobSnapshot> = order
            .iter()
            .filter_map(|id| jobs_map.get(id).cloned())
            .rev()
            .collect();
        drop(jobs_map);
        drop(order);

        let counters = self.counters.read().await;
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

    async fn register(&self, request: &WorkloadRequest) -> Uuid {
        let job_id = Uuid::new_v4();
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
        self.jobs.write().await.insert(job_id, job.clone());
        self.cancellations
            .write()
            .await
            .insert(job_id, CancellationToken::new());
        let expired = {
            let mut order = self.order.write().await;
            order.push_back(job_id);
            let mut expired = Vec::new();
            while order.len() > self.config.retained_jobs {
                if let Some(oldest) = order.pop_front() {
                    expired.push(oldest);
                }
            }
            expired
        };
        if !expired.is_empty() {
            let mut jobs = self.jobs.write().await;
            let mut cancellations = self.cancellations.write().await;
            for oldest in expired {
                jobs.remove(&oldest);
                cancellations.remove(&oldest);
            }
        }
        self.emit(job).await;
        job_id
    }

    async fn run_registered<T, F>(
        &self,
        job_id: Uuid,
        request: WorkloadRequest,
        task: F,
    ) -> ChronosResult<T>
    where
        T: Send,
        F: Future<Output = ChronosResult<T>> + Send,
    {
        let token = self
            .cancellations
            .read()
            .await
            .get(&job_id)
            .cloned()
            .ok_or_else(|| ChronosError::UnknownJob(job_id.to_string()))?;
        let queued = Instant::now();
        let (semaphore, policy) = self.pool(request.class);
        let acquire = semaphore.acquire_owned();

        let permit: OwnedSemaphorePermit = tokio::select! {
            _ = token.cancelled() => {
                self.finish(job_id, JobState::Cancelled, None, Some("cancelled while queued".into()), Some(queued.elapsed().as_millis() as u64)).await;
                self.cancellations.write().await.remove(&job_id);
                return Err(ChronosError::Cancelled);
            }
            result = tokio::time::timeout(policy.timeout(), acquire) => {
                match result {
                    Ok(Ok(permit)) => permit,
                    Ok(Err(_)) => {
                        let error = ChronosError::SemaphoreClosed(request.class.label().into());
                        self.finish(job_id, JobState::Failed, None, Some(error.to_string()), Some(queued.elapsed().as_millis() as u64)).await;
                        self.cancellations.write().await.remove(&job_id);
                        return Err(error);
                    }
                    Err(_) => {
                        let error = ChronosError::QueueTimeout {
                            class: request.class.label().into(),
                            timeout_ms: policy.wait_timeout_ms,
                        };
                        self.finish(job_id, JobState::TimedOut, None, Some(error.to_string()), Some(queued.elapsed().as_millis() as u64)).await;
                        self.cancellations.write().await.remove(&job_id);
                        return Err(error);
                    }
                }
            }
        };

        let wait_ms = queued.elapsed().as_millis() as u64;
        self.mark_running(job_id, wait_ms).await;
        let running = Instant::now();

        let result = tokio::select! {
            _ = token.cancelled() => Err(ChronosError::Cancelled),
            output = task => output,
        };

        drop(permit);
        let run_ms = running.elapsed().as_millis() as u64;
        match &result {
            Ok(_) => {
                self.finish(
                    job_id,
                    JobState::Completed,
                    Some(run_ms),
                    None,
                    Some(wait_ms),
                )
                .await
            }
            Err(ChronosError::Cancelled) => {
                self.finish(
                    job_id,
                    JobState::Cancelled,
                    Some(run_ms),
                    Some("cancelled by observer".into()),
                    Some(wait_ms),
                )
                .await
            }
            Err(error) => {
                self.finish(
                    job_id,
                    JobState::Failed,
                    Some(run_ms),
                    Some(error.to_string()),
                    Some(wait_ms),
                )
                .await
            }
        }
        self.cancellations.write().await.remove(&job_id);
        result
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

    async fn mark_running(&self, job_id: Uuid, wait_ms: u64) {
        let job = {
            let mut jobs = self.jobs.write().await;
            let job = jobs.get_mut(&job_id).expect("registered job");
            job.state = JobState::Running;
            job.started_at = Some(Utc::now());
            job.wait_ms = Some(wait_ms);
            job.clone()
        };
        self.emit(job).await;
    }

    async fn finish(
        &self,
        job_id: Uuid,
        state: JobState,
        run_ms: Option<u64>,
        error: Option<String>,
        wait_ms: Option<u64>,
    ) {
        let job = {
            let mut jobs = self.jobs.write().await;
            let Some(job) = jobs.get_mut(&job_id) else {
                return;
            };
            job.state = state;
            job.finished_at = Some(Utc::now());
            if run_ms.is_some() {
                job.run_ms = run_ms;
            }
            if wait_ms.is_some() {
                job.wait_ms = wait_ms;
            }
            job.error = error;
            job.clone()
        };
        {
            let mut counters = self.counters.write().await;
            match state {
                JobState::Completed => counters.completed += 1,
                JobState::Failed => counters.failed += 1,
                JobState::Cancelled => counters.cancelled += 1,
                JobState::TimedOut => counters.timed_out += 1,
                _ => {}
            }
        }
        self.emit(job).await;
    }

    async fn emit(&self, job: JobSnapshot) {
        let sequence = {
            let mut counters = self.counters.write().await;
            counters.sequence += 1;
            counters.sequence
        };
        let _ = self.events.send(GovernorEvent {
            sequence,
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
