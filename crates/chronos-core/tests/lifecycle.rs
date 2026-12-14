use chronos_core::{
    ChronosError, Governor, GovernorConfig, JobState, WorkloadClass, WorkloadRequest,
    WorkspaceLimits, WorkspaceOperation, WorkspaceRuntime,
};
use std::sync::mpsc;
use std::time::Duration;
use tokio::runtime::Builder;
use tokio::sync::oneshot;

#[test]
fn blocking_worker_owns_permit_after_runtime_shutdown() {
    let governor = Governor::default();
    let workspace = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default()).unwrap();
    let first = Builder::new_multi_thread().enable_all().build().unwrap();
    let (started, ready) = oneshot::channel();
    let (release, held) = mpsc::channel();
    let job = first.block_on(async {
        let job = workspace
            .submit_blocking(WorkspaceOperation::DocumentConversion, 128, move |token| {
                started.send(()).unwrap();
                held.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(token.is_cancelled());
                Err::<(), _>(ChronosError::Cancelled)
            })
            .unwrap();
        tokio::time::timeout(Duration::from_secs(2), ready)
            .await
            .unwrap()
            .unwrap();
        job
    });
    let id = job.id();
    first.shutdown_timeout(Duration::ZERO);
    drop(job);

    let second = Builder::new_current_thread().enable_all().build().unwrap();
    second.block_on(async {
        let before = governor.snapshot().await;
        assert_eq!(before.heavy.available, 0);
        assert_eq!(before.heavy.running, 1);
        assert_eq!(workspace.capacity().available_memory_mb, 384);
        assert!(!governor.shutdown(Duration::from_millis(20)).await);
        assert!(workspace
            .submit(WorkspaceOperation::FileSync, 1, |_| async { Ok(()) })
            .is_err());
        assert_eq!(workspace.capacity().available_memory_mb, 384);
        release.send(()).unwrap();
        assert!(governor.shutdown(Duration::from_secs(2)).await);
        let after = governor.snapshot().await;
        assert_eq!(after.heavy.available, 1);
        assert_eq!(after.total_cancelled, 1);
        assert!(after
            .jobs
            .iter()
            .any(|job| job.id == id && job.state == JobState::Cancelled));
        assert_eq!(workspace.capacity().available_memory_mb, 512);
    });
}

#[tokio::test]
async fn shutdown_cancels_queued_and_running_jobs_and_closes_admission() {
    let governor = Governor::default();
    let (started, ready) = oneshot::channel();
    let running = governor
        .submit_cooperative(
            WorkloadRequest::demo("running", WorkloadClass::Heavy, 0),
            |token| async move {
                started.send(()).unwrap();
                token.cancelled().await;
                Err::<(), _>(ChronosError::Cancelled)
            },
        )
        .unwrap();
    ready.await.unwrap();
    let queued = governor
        .submit_cooperative(
            WorkloadRequest::demo("queued", WorkloadClass::Heavy, 0),
            |_| async {
                panic!("queued task must not start");
                #[allow(unreachable_code)]
                Ok(())
            },
        )
        .unwrap();
    assert!(governor.shutdown(Duration::from_secs(2)).await);
    assert!(matches!(running.wait().await, Err(ChronosError::Cancelled)));
    assert!(matches!(queued.wait().await, Err(ChronosError::Cancelled)));
    assert_eq!(governor.snapshot().await.total_cancelled, 2);
    assert!(governor
        .try_spawn_simulated(WorkloadRequest::demo("late", WorkloadClass::Heavy, 1))
        .is_err());
    assert!(governor.shutdown(Duration::ZERO).await);
}

#[tokio::test]
async fn queue_deadline_includes_time_before_supervisor_is_polled() {
    let mut config = GovernorConfig::default();
    config.heavy.wait_timeout_ms = 5;
    let governor = Governor::new(config);
    let job = governor
        .submit_cooperative(
            WorkloadRequest::demo("delayed", WorkloadClass::Heavy, 0),
            |_| async { Ok(()) },
        )
        .unwrap();
    // Current-thread runtime: no supervisor poll until this thread yields.
    std::thread::sleep(Duration::from_millis(30));
    assert!(matches!(
        job.wait().await,
        Err(ChronosError::QueueTimeout { .. })
    ));
    let snapshot = governor.snapshot().await;
    assert_eq!(snapshot.total_timed_out, 1);
    assert_eq!(snapshot.heavy.available, 1);
}

#[tokio::test]
async fn blocking_panic_releases_class_and_workspace_budget() {
    let governor = Governor::default();
    let workspace = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default()).unwrap();
    let job = workspace
        .submit_blocking(WorkspaceOperation::DocumentConversion, 128, |_| {
            panic!("synthetic worker panic");
            #[allow(unreachable_code)]
            Ok(())
        })
        .unwrap();
    assert!(job.wait().await.is_err());
    assert_eq!(governor.snapshot().await.total_failed, 1);
    assert_eq!(governor.snapshot().await.heavy.available, 1);
    assert_eq!(workspace.capacity().available_memory_mb, 512);
    assert!(governor.shutdown(Duration::ZERO).await);
}
