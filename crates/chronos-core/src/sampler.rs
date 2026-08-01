use crate::error::{ChronosError, ChronosResult};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, System};
use tokio::sync::RwLock;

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

#[derive(Clone)]
pub struct SystemSampler {
    latest: Arc<RwLock<Option<SystemSnapshot>>>,
    history: Arc<RwLock<VecDeque<SystemSnapshot>>>,
}

impl SystemSampler {
    pub fn start(period: Duration, retained_samples: usize) -> Self {
        let sampler = Self {
            latest: Arc::new(RwLock::new(None)),
            history: Arc::new(RwLock::new(VecDeque::with_capacity(retained_samples))),
        };
        let background = sampler.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(period);
            loop {
                interval.tick().await;
                match tokio::task::spawn_blocking(sample_once).await {
                    Ok(snapshot) => {
                        *background.latest.write().await = Some(snapshot.clone());
                        let mut history = background.history.write().await;
                        history.push_back(snapshot);
                        while history.len() > retained_samples {
                            history.pop_front();
                        }
                    }
                    Err(error) => tracing::warn!(%error, "CHRONOS system sampler failed"),
                }
            }
        });
        sampler
    }

    pub async fn latest(&self) -> ChronosResult<SystemSnapshot> {
        if let Some(snapshot) = self.latest.read().await.clone() {
            return Ok(snapshot);
        }
        tokio::task::spawn_blocking(sample_once)
            .await
            .map_err(|error| ChronosError::Sampler(error.to_string()))
    }

    pub async fn history(&self) -> Vec<SystemSnapshot> {
        self.history.read().await.iter().cloned().collect()
    }
}

fn sample_once() -> SystemSnapshot {
    let mut system = System::new_with_specifics(
        RefreshKind::nothing()
            .with_memory(sysinfo::MemoryRefreshKind::everything())
            .with_cpu(sysinfo::CpuRefreshKind::everything())
            .with_processes(ProcessRefreshKind::everything()),
    );
    system.refresh_cpu_all();
    std::thread::sleep(Duration::from_millis(200));
    system.refresh_cpu_all();
    system.refresh_memory();
    let pid = Pid::from_u32(std::process::id());
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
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
    fn sample_is_plausible() {
        let sample = sample_once();
        assert!(sample.total_ram_bytes > 0);
        assert!(sample.used_ram_bytes <= sample.total_ram_bytes);
        assert!((0.0..=100.1).contains(&sample.cpu_load_pct));
    }
}
