use chrono::Utc;
use chronos_core::{
    BenchmarkResult, ChronosError, ChronosResult, Governor, GovernorConfig, GovernorSnapshot,
    HealthService, HealthSnapshot, SystemSampler, SystemSnapshot, WorkloadClass, WorkloadRequest,
};
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tauri::{Emitter, Manager, State};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    governor: Governor,
    health: HealthService,
    sampler: SystemSampler,
    health_gate: Arc<Semaphore>,
}

impl AppState {
    fn reserve_health(&self) -> Result<OwnedSemaphorePermit, String> {
        self.health_gate
            .clone()
            .try_acquire_owned()
            .map_err(|_| "storage diagnostics or maintenance already in progress".into())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BenchmarkEnvelope {
    job_id: Uuid,
    #[serde(flatten)]
    result: BenchmarkResult,
}

#[tauri::command]
async fn governor_snapshot(state: State<'_, AppState>) -> Result<GovernorSnapshot, String> {
    Ok(state.governor.snapshot().await)
}

#[tauri::command]
async fn launch_demo_workload(
    state: State<'_, AppState>,
    request: WorkloadRequest,
) -> Result<Uuid, String> {
    state
        .governor
        .try_spawn_simulated(request)
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn cancel_job(state: State<'_, AppState>, job_id: Uuid) -> Result<(), String> {
    state
        .governor
        .cancel(job_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn system_snapshot(state: State<'_, AppState>) -> Result<SystemSnapshot, String> {
    state
        .sampler
        .latest()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn health_snapshot(state: State<'_, AppState>) -> Result<HealthSnapshot, String> {
    let permit = state.reserve_health()?;
    let service = state.health.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        service.cached_snapshot(Duration::from_secs(30))
    })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn record_health_snapshot(state: State<'_, AppState>) -> Result<HealthSnapshot, String> {
    run_maintenance(&state, "Record health snapshot", |health| {
        health.record_snapshot()
    })
    .await
}

#[tauri::command]
async fn database_benchmark(
    state: State<'_, AppState>,
    iterations: Option<u32>,
) -> Result<BenchmarkEnvelope, String> {
    let iterations = iterations.unwrap_or(50).clamp(1, 2_000);
    let permit = state.reserve_health()?;
    let health = state.health.clone();
    let request = WorkloadRequest {
        label: format!("SQLite benchmark ({iterations} iterations)"),
        class: chronos_core::WorkloadClass::Heavy,
        duration_ms: 0,
        memory_hint_mb: 64,
        fail: false,
    };
    let tracked = state
        .governor
        .submit_cooperative(request, move |token| async move {
            tauri::async_runtime::spawn_blocking(move || {
                let _permit = permit;
                health.benchmark_cancelable(iterations, &token)
            })
            .await
            .map_err(|error| chronos_core::ChronosError::WorkloadFailed(error.to_string()))?
        })
        .map_err(|error| error.to_string())?
        .wait()
        .await
        .map_err(|error| error.to_string())?;
    Ok(BenchmarkEnvelope {
        job_id: tracked.job_id,
        result: tracked.output,
    })
}

// A single outstanding storage command, including any time spent in the
// governor queue. The blocking worker owns the gate even if IPC is dropped.
async fn run_maintenance<T, F>(state: &AppState, label: &str, work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(HealthService) -> ChronosResult<T> + Send + 'static,
{
    let permit = state.reserve_health()?;
    let health = state.health.clone();
    let request = WorkloadRequest::demo(label, WorkloadClass::Heavy, 0);
    let result = state
        .governor
        .submit_cooperative(request, move |token| async move {
            tauri::async_runtime::spawn_blocking(move || {
                let _permit = permit;
                if token.is_cancelled() {
                    return Err(ChronosError::Cancelled);
                }
                // SQLite maintenance is not interruptible here. A completed
                // side effect must not be reported as cancelled.
                work(health)
            })
            .await
            .map_err(|error| ChronosError::WorkloadFailed(error.to_string()))?
        })
        .map_err(|error| error.to_string())?
        .wait()
        .await
        .map_err(|error| error.to_string())?;
    Ok(result.output)
}

#[tauri::command]
async fn optimize_database(state: State<'_, AppState>) -> Result<(), String> {
    run_maintenance(&state, "Optimize database", |health| health.optimize()).await
}

#[tauri::command]
async fn checkpoint_wal(state: State<'_, AppState>) -> Result<(), String> {
    run_maintenance(&state, "Checkpoint WAL", |health| health.checkpoint_wal()).await
}

fn bridge_events(app: tauri::AppHandle, governor: Governor) {
    let mut receiver = governor.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match receiver.recv().await {
                Ok(event) => {
                    let _ = app.emit("chronos://governor-event", event);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_log::Builder::new().build())
        .setup(|app| {
            let root = app
                .path()
                .app_local_data_dir()
                .map_err(|error| error.to_string())?;
            let health = HealthService::new(root);
            health
                .initialize_demo()
                .map_err(|error| error.to_string())?;
            let governor = Governor::new(GovernorConfig::default());
            let sampler = SystemSampler::start(Duration::from_millis(750), 120);
            bridge_events(app.handle().clone(), governor.clone());
            app.manage(AppState {
                governor,
                health,
                sampler,
                health_gate: Arc::new(Semaphore::new(1)),
            });
            tracing::info!(started_at = %Utc::now(), "CHRONOS standalone showcase initialized");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            governor_snapshot,
            launch_demo_workload,
            cancel_job,
            system_snapshot,
            health_snapshot,
            record_health_snapshot,
            database_benchmark,
            optimize_database,
            checkpoint_wal,
        ])
        .run(tauri::generate_context!())
        .expect("error while running CHRONOS");
}
