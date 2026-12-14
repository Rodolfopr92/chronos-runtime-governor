use crate::error::{ChronosError, ChronosResult};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::{watch, RwLock};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSnapshot {
    pub sampled_at: DateTime<Utc>,
    pub total_ram_bytes: u64,
    pub used_ram_bytes: u64,
    pub process_ram_bytes: u64,
    pub cpu_load_pct: f32,
    pub process_cpu_pct: f32,
}

struct SamplerLifetime(CancellationToken);

impl Drop for SamplerLifetime {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[derive(Clone)]
pub struct SystemSampler {
    lifetime: Arc<SamplerLifetime>,
    latest: watch::Receiver<Option<SystemSnapshot>>,
    history: Arc<RwLock<VecDeque<SystemSnapshot>>>,
}

impl SystemSampler {
    pub fn start(period: Duration, retained_samples: usize) -> Self {
        Self::start_on(&tokio::runtime::Handle::current(), period, retained_samples)
    }

    /// Start from a synchronous host setup hook using its existing runtime.
    pub fn start_on(
        runtime: &tokio::runtime::Handle,
        period: Duration,
        retained_samples: usize,
    ) -> Self {
        let period = period.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let retained_samples = retained_samples.min(10_000);
        let token = CancellationToken::new();
        let (sender, latest) = watch::channel(None);
        let history = Arc::new(RwLock::new(VecDeque::new()));
        let worker_history = history.clone();
        let stop = token.clone();
        runtime.spawn(async move {
            // Reuse CPU and process delta history instead of rescanning the host.
            let mut system = System::new();
            let pid = Pid::from_u32(std::process::id());
            let mut initialized = false;
            loop {
                if stop.is_cancelled() {
                    break;
                }
                let sampled = tokio::task::spawn_blocking(move || {
                    if !initialized {
                        refresh(&mut system, pid);
                        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
                    }
                    refresh(&mut system, pid);
                    let snapshot = snapshot_of(&system, pid);
                    (system, snapshot)
                })
                .await;
                match sampled {
                    Ok((next, snapshot)) => {
                        system = next;
                        initialized = true;
                        if stop.is_cancelled() {
                            break;
                        }
                        {
                            let mut history = worker_history.write().await;
                            if retained_samples > 0 {
                                history.push_back(snapshot.clone());
                                while history.len() > retained_samples {
                                    history.pop_front();
                                }
                            }
                        }
                        if sender.send(Some(snapshot)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "CHRONOS system sampler failed");
                        break;
                    }
                }
                // A slow sample cannot trigger a burst of catch-up scans.
                tokio::select! {
                    _ = stop.cancelled() => break,
                    _ = tokio::time::sleep(period) => {}
                }
            }
        });
        Self {
            lifetime: Arc::new(SamplerLifetime(token)),
            latest,
            history,
        }
    }

    /// Stop future refreshes; an in-flight OS query is allowed to finish.
    pub fn stop(&self) {
        self.lifetime.0.cancel();
    }

    pub async fn latest(&self) -> ChronosResult<SystemSnapshot> {
        let mut receiver = self.latest.clone();
        loop {
            // An explicitly stopped sampler may expose its last observation.
            // Unexpected worker loss must not masquerade as healthy telemetry.
            if !self.lifetime.0.is_cancelled() && receiver.has_changed().is_err() {
                return Err(ChronosError::Sampler(
                    "sampler worker stopped unexpectedly".into(),
                ));
            }
            if let Some(snapshot) = receiver.borrow_and_update().clone() {
                return Ok(snapshot);
            }
            tokio::select! {
                _ = self.lifetime.0.cancelled() => {
                    return Err(ChronosError::Sampler("sampler stopped before first sample".into()));
                }
                result = receiver.changed() => {
                    result.map_err(|_| ChronosError::Sampler("sampler stopped".into()))?;
                }
            }
        }
    }

    pub async fn history(&self) -> Vec<SystemSnapshot> {
        self.history.read().await.iter().cloned().collect()
    }
}

fn refresh(system: &mut System, pid: Pid) {
    system.refresh_cpu_usage();
    system.refresh_memory();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_cpu().with_memory(),
    );
}

fn snapshot_of(system: &System, pid: Pid) -> SystemSnapshot {
    let (process_ram_bytes, process_cpu_pct) = system
        .process(pid)
        .map(|process| (process.memory(), process.cpu_usage()))
        .unwrap_or((0, 0.0));
    SystemSnapshot {
        sampled_at: Utc::now(),
        total_ram_bytes: system.total_memory(),
        used_ram_bytes: system.used_memory(),
        process_ram_bytes,
        cpu_load_pct: system.global_cpu_usage(),
        process_cpu_pct,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_runtime_supports_synchronous_host_setup() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let sampler = SystemSampler::start_on(runtime.handle(), Duration::from_secs(60), 1);
        let sample = runtime.block_on(sampler.latest()).unwrap();
        assert!(sample.total_ram_bytes > 0);
        sampler.stop();
    }

    #[tokio::test]
    async fn sample_is_plausible_and_initial_reads_share_it() {
        let sampler = SystemSampler::start(Duration::from_secs(60), 2);
        let (a, b) = tokio::join!(sampler.latest(), sampler.latest());
        let sample = a.unwrap();
        assert_eq!(sample.sampled_at, b.unwrap().sampled_at);
        assert!(sample.total_ram_bytes > 0);
        assert!(sample.used_ram_bytes <= sample.total_ram_bytes);
        assert!((0.0..=100.1).contains(&sample.cpu_load_pct));
        assert_eq!(sampler.history().await.len(), 1);
        sampler.stop();
    }

    #[tokio::test]
    async fn last_owner_stops_background_sampler() {
        let sampler = SystemSampler::start(Duration::from_secs(60), 0);
        let token = sampler.lifetime.0.clone();
        let clone = sampler.clone();
        drop(sampler);
        assert!(!token.is_cancelled());
        drop(clone);
        assert!(token.is_cancelled());
    }

    #[tokio::test]
    async fn unexpected_worker_loss_is_not_reported_as_live_telemetry() {
        let snapshot = SystemSnapshot {
            sampled_at: Utc::now(),
            total_ram_bytes: 100,
            used_ram_bytes: 50,
            process_ram_bytes: 10,
            cpu_load_pct: 20.0,
            process_cpu_pct: 5.0,
        };
        let (sender, latest) = watch::channel(Some(snapshot.clone()));
        let sampler = SystemSampler {
            lifetime: Arc::new(SamplerLifetime(CancellationToken::new())),
            latest,
            history: Arc::new(RwLock::new(VecDeque::new())),
        };
        assert_eq!(
            sampler.latest().await.unwrap().sampled_at,
            snapshot.sampled_at
        );
        drop(sender);
        assert!(sampler.latest().await.is_err());
        sampler.stop();
        assert_eq!(
            sampler.latest().await.unwrap().sampled_at,
            snapshot.sampled_at
        );
    }

    #[tokio::test]
    async fn stop_before_first_sample_unblocks_readers() {
        let sampler = SystemSampler::start(Duration::ZERO, 0);
        sampler.stop();
        assert!(sampler.latest().await.is_err());
    }
}
