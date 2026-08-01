use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolPolicy {
    pub capacity: usize,
    pub wait_timeout_ms: u64,
}

impl PoolPolicy {
    pub fn timeout(&self) -> Duration {
        Duration::from_millis(self.wait_timeout_ms)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GovernorConfig {
    pub heavy: PoolPolicy,
    pub ingest: PoolPolicy,
    pub retained_jobs: usize,
}

impl Default for GovernorConfig {
    fn default() -> Self {
        Self {
            heavy: PoolPolicy {
                capacity: 1,
                wait_timeout_ms: 30_000,
            },
            ingest: PoolPolicy {
                capacity: 2,
                wait_timeout_ms: 60_000,
            },
            retained_jobs: 100,
        }
    }
}
