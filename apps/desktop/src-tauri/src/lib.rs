use chrono::Utc;
use chronos_core::{
    BenchmarkResult, ChronosError, ChronosResult, Governor, GovernorConfig, GovernorSnapshot,
    HealthService, HealthSnapshot, SystemSampler, SystemSnapshot, WorkloadClass, WorkloadRequest,
};
use serde::Serialize;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    governor: Governor,
    health: HealthService,
    sampler: SystemSampler,
    health_gate: Arc<Semaphore>,
    exit_phase: Arc<AtomicU8>,
    #[cfg(target_os = "linux")]
    monitor_gate: Arc<Semaphore>,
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

// This monitor is deliberately distinct from the local demo governor.
// It reads only the fixed runtime discovery path, never a renderer-supplied
// socket, credential, or arbitrary filesystem path.
#[tauri::command]
fn shared_service_supported() -> bool {
    cfg!(target_os = "linux")
}

#[tauri::command]
async fn shared_service_snapshot(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "linux")]
    {
        let permit = state
            .monitor_gate
            .clone()
            .try_acquire_owned()
            .map_err(|_| "Shared monitor request already in flight".to_owned())?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let parent = std::env::var_os("XDG_RUNTIME_DIR")
                .map(std::path::PathBuf::from)
                .ok_or("No native runtime directory")?
                .join("chronos-craft");
            let client = chronos_client::Client::discover(&parent, "chronos-monitor")
                .map_err(|error| error.to_string())?;
            let snapshot = client.snapshot().map_err(|error| error.to_string())?;
            let admission = client.admission_metrics().ok();
            Ok(serde_json::json!({
                "generation": client.generation(),
                "receivedAt": Utc::now().to_rfc3339(),
                "admission": admission.map(|metrics| serde_json::json!({
                    "waiting": metrics.waiting,
                    "admitted": metrics.admitted,
                    "rejected": metrics.rejected,
                    "timedOut": metrics.timed_out,
                    "abandoned": metrics.abandoned,
                    "peakWaiting": metrics.peak_waiting,
                    "maxWaitUsec": metrics.max_wait_usec,
                })),
                "availableSlots": snapshot.available_slots,
                "availableMemoryMib": snapshot.available_memory_mib,
                "completed": snapshot.completed,
                "failed": snapshot.failed,
                "cancelled": snapshot.cancelled,
                "timedOut": snapshot.timed_out,
                "applications": snapshot.applications.iter().map(|app| serde_json::json!({
                    "name": app.name,
                    "availableSlots": app.available_slots,
                    "availableMemoryMib": app.available_memory_mib,
                    "sessionActive": app.session_active,
                })).collect::<Vec<_>>(),
            }))
        })
        .await
        .map_err(|_| "Shared monitor worker stopped".to_owned())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        Err("Shared service monitoring is Linux-only".into())
    }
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
    run_storage(
        &state,
        "Inspect storage health",
        WorkloadClass::Ingest,
        |health| health.cached_snapshot(Duration::from_secs(25)),
    )
    .await
}

#[tauri::command]
async fn record_health_snapshot(state: State<'_, AppState>) -> Result<HealthSnapshot, String> {
    run_storage(
        &state,
        "Record health snapshot",
        WorkloadClass::Heavy,
        |health| health.record_snapshot(),
    )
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
        .submit_blocking(request, move |token| {
            let _permit = permit;
            health.benchmark_cancelable(iterations, &token)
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
async fn run_storage<T, F>(
    state: &AppState,
    label: &str,
    class: WorkloadClass,
    work: F,
) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(HealthService) -> ChronosResult<T> + Send + 'static,
{
    let permit = state.reserve_health()?;
    let health = state.health.clone();
    let request = WorkloadRequest::demo(label, class, 0);
    let result = state
        .governor
        .submit_blocking(request, move |token| {
            let _permit = permit;
            if token.is_cancelled() {
                return Err(ChronosError::Cancelled);
            }
            // SQLite maintenance is not interruptible here. A completed
            // side effect must not be reported as cancelled.
            work(health)
        })
        .map_err(|error| error.to_string())?
        .wait()
        .await
        .map_err(|error| error.to_string())?;
    Ok(result.output)
}

#[tauri::command]
async fn optimize_database(state: State<'_, AppState>) -> Result<(), String> {
    run_storage(
        &state,
        "Optimize database",
        WorkloadClass::Heavy,
        |health| health.optimize(),
    )
    .await
}

#[tauri::command]
async fn checkpoint_wal(state: State<'_, AppState>) -> Result<(), String> {
    run_storage(&state, "Checkpoint WAL", WorkloadClass::Heavy, |health| {
        health.checkpoint_wal()
    })
    .await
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

// Opt-in diagnostics: monotonic timings and fixed phase names only.
fn lifecycle_trace(phase: &'static str) {
    static CLOCK: OnceLock<Option<Instant>> = OnceLock::new();
    if let Some(start) = CLOCK.get_or_init(|| {
        (std::env::var_os("CHRONOS_NATIVE_TRACE").as_deref() == Some(std::ffi::OsStr::new("1")))
            .then(Instant::now)
    }) {
        eprintln!(
            "CHRONOS_NATIVE_TRACE elapsed_us={} phase={phase}",
            start.elapsed().as_micros()
        );
    }
}

// 0 = retryable, 1 = draining, 2 = approved to exit. Never block the UI
// event loop waiting for a blocking worker. A timeout keeps admission closed.
fn request_shutdown(app: &tauri::AppHandle, state: &AppState, code: i32) {
    if state
        .exit_phase
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        lifecycle_trace("shutdown_already_requested");
        return;
    }
    lifecycle_trace("governor_admission_closing");
    state.governor.begin_shutdown();
    state.sampler.stop();
    lifecycle_trace("sampler_stop_requested");
    let state = state.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        lifecycle_trace("governor_drain_started");
        if state.governor.shutdown(Duration::from_secs(5)).await {
            lifecycle_trace("governor_drain_complete");
            state.exit_phase.store(2, Ordering::Release);
            eprintln!("CHRONOS shutdown drained");
            lifecycle_trace("app_exit_called");
            app.exit(code);
        } else {
            lifecycle_trace("governor_drain_incomplete");
            state.exit_phase.store(0, Ordering::Release);
            eprintln!("CHRONOS shutdown incomplete; retry close after work stops");
            let _ = app.emit("chronos://shutdown-incomplete", ());
        }
    });
}

// Build-only verification fixture. Not compiled into ordinary desktop builds
// and not exposed through IPC. The real window and governor shutdown path
// still run unmodified.
#[cfg(all(target_os = "linux", feature = "native-verification"))]
fn start_native_verification(governor: Governor) {
    let delay = match std::env::var("CHRONOS_VERIFY_DESKTOP").as_deref() {
        Ok("active") => Duration::from_millis(700),
        Ok("deadline") => Duration::from_secs(7),
        _ => return,
    };
    tauri::async_runtime::spawn(async move {
        let (started, running) = tokio::sync::oneshot::channel();
        let Ok(active) = governor.submit_blocking(
            WorkloadRequest::demo("native verification active", WorkloadClass::Heavy, 0),
            move |token| -> ChronosResult<()> {
                let _ = started.send(());
                let until = std::time::Instant::now() + Duration::from_secs(35);
                while !token.is_cancelled() && std::time::Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(10));
                }
                if !token.is_cancelled() {
                    return Err(ChronosError::WorkloadFailed("verification watchdog".into()));
                }
                std::thread::sleep(delay);
                eprintln!("CHRONOS_QA_WORKER_RETURNED");
                Err(ChronosError::Cancelled)
            },
        ) else {
            return;
        };
        if !matches!(
            tokio::time::timeout(Duration::from_secs(5), running).await,
            Ok(Ok(()))
        ) {
            return;
        }
        let Ok(queued) = governor.submit_blocking(
            WorkloadRequest::demo("native verification queued", WorkloadClass::Heavy, 0),
            |_| {
                eprintln!("CHRONOS_QA_QUEUED_EXECUTED");
                Ok(())
            },
        ) else {
            return;
        };
        let snapshot = governor.snapshot().await;
        if snapshot.heavy.running == 1 && snapshot.heavy.queued == 1 {
            eprintln!("CHRONOS_QA_ACTIVE_AND_QUEUED");
        }
        let _ = tokio::join!(active.wait(), queued.wait());
    });
}

pub fn run() {
    lifecycle_trace("desktop_run_entered");
    tauri::Builder::default()
        .on_page_load(|_, payload| match payload.event() {
            tauri::webview::PageLoadEvent::Started => lifecycle_trace("webview_load_started"),
            tauri::webview::PageLoadEvent::Finished => lifecycle_trace("webview_load_finished"),
        })
        .plugin(tauri_plugin_log::Builder::new().build())
        .setup(|app| {
            lifecycle_trace("setup_entered");
            let root = app
                .path()
                .app_local_data_dir()
                .map_err(|error| error.to_string())?;
            let health = HealthService::new(root);
            health
                .initialize_demo()
                .map_err(|error| error.to_string())?;
            lifecycle_trace("storage_initialized");
            let governor = Governor::new(GovernorConfig::default());
            let runtime = tauri::async_runtime::handle();
            let sampler = SystemSampler::start_on(runtime.inner(), Duration::from_millis(750), 120);
            bridge_events(app.handle().clone(), governor.clone());
            #[cfg(all(target_os = "linux", feature = "native-verification"))]
            start_native_verification(governor.clone());
            app.manage(AppState {
                governor,
                health,
                sampler,
                health_gate: Arc::new(Semaphore::new(1)),
                exit_phase: Arc::new(AtomicU8::new(0)),
                #[cfg(target_os = "linux")]
                monitor_gate: Arc::new(Semaphore::new(1)),
            });
            lifecycle_trace("setup_completed");
            tracing::info!(started_at = %Utc::now(), "CHRONOS standalone showcase initialized");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            governor_snapshot,
            shared_service_supported,
            shared_service_snapshot,
            launch_demo_workload,
            cancel_job,
            system_snapshot,
            health_snapshot,
            record_health_snapshot,
            database_benchmark,
            optimize_database,
            checkpoint_wal,
        ])
        .build(tauri::generate_context!())
        .expect("error while building CHRONOS")
        .run(|app, event| {
            match &event {
                tauri::RunEvent::Ready => lifecycle_trace("event_loop_ready"),
                tauri::RunEvent::Exit => lifecycle_trace("event_loop_exit"),
                tauri::RunEvent::WindowEvent {
                    event: tauri::WindowEvent::CloseRequested { .. },
                    ..
                } => lifecycle_trace("window_close_delivered"),
                tauri::RunEvent::ExitRequested { .. } => lifecycle_trace("exit_request_delivered"),
                _ => {}
            }
            let Some(state) = app.try_state::<AppState>() else {
                return;
            };
            if state.exit_phase.load(Ordering::Acquire) == 2 {
                return;
            }
            match event {
                tauri::RunEvent::WindowEvent {
                    event: tauri::WindowEvent::CloseRequested { api, .. },
                    ..
                } => {
                    api.prevent_close();
                    request_shutdown(app, &state, 0);
                }
                tauri::RunEvent::ExitRequested { api, code, .. } => {
                    api.prevent_exit();
                    request_shutdown(app, &state, code.unwrap_or(0));
                }
                _ => {}
            }
        });
    lifecycle_trace("desktop_run_returned");
}
