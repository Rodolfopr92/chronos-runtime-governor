use chronos_core::{
    ChronosError, Governor, GovernorConfig, JobState, WorkspaceLimits, WorkspaceOperation,
    WorkspaceRuntime,
};
use std::sync::mpsc;
use std::time::Duration;
use tokio::sync::oneshot;

fn runtime() -> WorkspaceRuntime {
    WorkspaceRuntime::new(
        Governor::default(),
        WorkspaceLimits {
            max_outstanding: 2,
            memory_budget_mb: 100,
        },
    )
    .unwrap()
}

#[tokio::test]
async fn admission_is_shared_and_released() {
    let runtime = runtime();
    let (tx, rx) = oneshot::channel::<()>();
    let job = runtime
        .submit(WorkspaceOperation::Indexing, 70, |_| async move {
            rx.await.unwrap();
            Ok(42)
        })
        .unwrap();
    assert!(runtime
        .clone()
        .submit(WorkspaceOperation::FileSync, 40, |_| async { Ok(()) })
        .is_err());
    assert_eq!(runtime.capacity().available_memory_mb, 30);
    tx.send(()).unwrap();
    assert_eq!(job.wait().await.unwrap().output, 42);
    assert_eq!(runtime.capacity().available_memory_mb, 100);
}

#[tokio::test]
async fn slots_are_bounded_even_for_tiny_jobs() {
    let runtime = runtime();
    let (tx1, rx1) = oneshot::channel::<()>();
    let (tx2, rx2) = oneshot::channel::<()>();
    let a = runtime
        .submit(WorkspaceOperation::Indexing, 1, |_| async {
            rx1.await.unwrap();
            Ok(())
        })
        .unwrap();
    let b = runtime
        .submit(WorkspaceOperation::FileSync, 1, |_| async {
            rx2.await.unwrap();
            Ok(())
        })
        .unwrap();
    assert!(runtime
        .submit(WorkspaceOperation::FileSync, 1, |_| async { Ok(()) })
        .is_err());
    tx1.send(()).unwrap();
    tx2.send(()).unwrap();
    a.wait().await.unwrap();
    b.wait().await.unwrap();
    assert_eq!(runtime.capacity().available_slots, 2);
}

#[tokio::test]
async fn blocking_cancel_keeps_reservation_until_worker_exits() {
    let runtime = runtime();
    let (started_tx, started_rx) = oneshot::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let job = runtime
        .submit_blocking(WorkspaceOperation::DocumentConversion, 100, move |token| {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(token.is_cancelled());
            Err::<(), _>(ChronosError::Cancelled)
        })
        .unwrap();
    started_rx.await.unwrap();
    job.cancel();
    assert_eq!(runtime.capacity().available_memory_mb, 0);
    release_tx.send(()).unwrap();
    assert!(matches!(job.wait().await, Err(ChronosError::Cancelled)));
    assert_eq!(runtime.capacity().available_memory_mb, 100);
}

#[tokio::test]
async fn active_job_is_not_evicted_by_terminal_history_limit() {
    let governor = Governor::new(GovernorConfig {
        retained_jobs: 0,
        ..GovernorConfig::default()
    });
    let runtime = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default()).unwrap();
    let (started_tx, started_rx) = oneshot::channel();
    let job = runtime
        .submit(WorkspaceOperation::AiInference, 10, |token| async move {
            started_tx.send(()).unwrap();
            token.cancelled().await;
            Err::<(), _>(ChronosError::Cancelled)
        })
        .unwrap();
    started_rx.await.unwrap();
    assert!(governor
        .snapshot()
        .await
        .jobs
        .iter()
        .any(|j| j.id == job.id() && j.state == JobState::Running));
    governor.cancel(job.id()).await.unwrap();
    assert!(matches!(job.wait().await, Err(ChronosError::Cancelled)));
    assert!(governor.snapshot().await.jobs.is_empty());
}

#[tokio::test]
async fn panic_releases_budget_and_records_failure() {
    let governor = Governor::default();
    let runtime = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default()).unwrap();
    let job = runtime
        .submit(WorkspaceOperation::Indexing, 10, |_| async {
            panic!("test panic");
            #[allow(unreachable_code)]
            Ok(())
        })
        .unwrap();
    assert!(job.wait().await.is_err());
    assert_eq!(runtime.capacity().available_memory_mb, 512);
    assert_eq!(governor.snapshot().await.total_failed, 1);
}

#[tokio::test]
async fn returned_job_id_can_be_cancelled_immediately() {
    let governor = Governor::default();
    let runtime = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default()).unwrap();
    let job = runtime
        .submit(WorkspaceOperation::Indexing, 10, |token| async move {
            token.cancelled().await;
            Err::<(), _>(ChronosError::Cancelled)
        })
        .unwrap();
    governor.cancel(job.id()).await.unwrap();
    assert!(matches!(job.wait().await, Err(ChronosError::Cancelled)));
    assert_eq!(governor.snapshot().await.total_cancelled, 1);
}

#[tokio::test]
async fn aborted_legacy_observer_does_not_strand_job() {
    let governor = Governor::default();
    let worker = governor.clone();
    let (started, ready) = oneshot::channel();
    let observer = tokio::spawn(async move {
        worker
            .run_guarded(
                chronos_core::WorkloadRequest::demo(
                    "legacy",
                    chronos_core::WorkloadClass::Heavy,
                    0,
                ),
                async {
                    started.send(()).unwrap();
                    std::future::pending::<Result<(), ChronosError>>().await
                },
            )
            .await
    });
    ready.await.unwrap();
    observer.abort();
    assert!(observer.await.unwrap_err().is_cancelled());
    let snapshot = governor.snapshot().await;
    assert_eq!(snapshot.heavy.available, 1);
    assert_eq!(snapshot.heavy.running, 0);
    assert_eq!(snapshot.total_cancelled, 1);
    assert_eq!(snapshot.jobs[0].state, JobState::Cancelled);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_events_are_monotonic_and_terminal_once() {
    let governor = Governor::default();
    let mut events = governor.subscribe();
    let mut submissions = Vec::new();
    for _ in 0..32 {
        let governor = governor.clone();
        submissions.push(tokio::spawn(async move {
            governor
                .submit_cooperative(
                    chronos_core::WorkloadRequest::demo(
                        "event-test",
                        chronos_core::WorkloadClass::Ingest,
                        0,
                    ),
                    |_| async { Ok(()) },
                )
                .unwrap()
                .wait()
                .await
                .unwrap();
        }));
    }
    for submission in submissions {
        submission.await.unwrap();
    }
    let mut per_job = std::collections::HashMap::new();
    let mut running = 0;
    for sequence in 1..=96 {
        let event = events.try_recv().unwrap();
        assert_eq!(event.sequence, sequence);
        match event.job.state {
            JobState::Running => running += 1,
            JobState::Completed => running -= 1,
            _ => {}
        }
        assert!((0..=2).contains(&running), "ledger exceeded pool capacity");
        let states = per_job.entry(event.job.id).or_insert_with(Vec::new);
        states.push(event.job.state);
    }
    assert_eq!(per_job.len(), 32);
    for states in per_job.values() {
        assert_eq!(
            states,
            &[JobState::Queued, JobState::Running, JobState::Completed]
        );
    }
    assert_eq!(governor.snapshot().await.total_completed, 32);
}

#[tokio::test]
async fn independent_handles_cannot_multiply_a_governors_budget() {
    let governor = Governor::default();
    let limits = WorkspaceLimits {
        max_outstanding: 2,
        memory_budget_mb: 100,
    };
    let a = WorkspaceRuntime::new(governor.clone(), limits).unwrap();
    let b = WorkspaceRuntime::new(governor.clone(), limits).unwrap();
    let (release, held) = oneshot::channel::<()>();
    let job = a
        .submit(WorkspaceOperation::Indexing, 80, |_| async move {
            held.await.unwrap();
            Ok(())
        })
        .unwrap();
    drop(a);
    assert_eq!(b.capacity().available_memory_mb, 20);
    assert!(b
        .submit(WorkspaceOperation::FileSync, 30, |_| async { Ok(()) })
        .is_err());
    assert!(WorkspaceRuntime::new(governor, WorkspaceLimits::default()).is_err());
    release.send(()).unwrap();
    job.wait().await.unwrap();
    assert_eq!(b.capacity().available_memory_mb, 100);
}

#[tokio::test]
async fn queued_cancel_releases_reservation_without_invoking_task() {
    let governor = Governor::default();
    let runtime = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default()).unwrap();
    let (started, ready) = oneshot::channel();
    let (release, held) = oneshot::channel();
    let first = runtime
        .submit(
            WorkspaceOperation::DocumentConversion,
            100,
            |_| async move {
                started.send(()).unwrap();
                held.await.unwrap();
                Ok(())
            },
        )
        .unwrap();
    ready.await.unwrap();
    let queued = runtime
        .submit(WorkspaceOperation::AiInference, 200, |_| async {
            panic!("cancelled queued job executed");
            #[allow(unreachable_code)]
            Ok(())
        })
        .unwrap();
    assert_eq!(runtime.capacity().available_memory_mb, 212);
    queued.cancel();
    assert!(matches!(queued.wait().await, Err(ChronosError::Cancelled)));
    assert_eq!(runtime.capacity().available_memory_mb, 412);
    release.send(()).unwrap();
    first.wait().await.unwrap();
    assert_eq!(runtime.capacity().available_memory_mb, 512);
}

#[tokio::test]
async fn named_clients_share_global_budget_without_multiplying_client_quota() {
    let host = WorkspaceRuntime::new(
        Governor::default(),
        WorkspaceLimits {
            max_outstanding: 4,
            memory_budget_mb: 200,
        },
    )
    .unwrap();
    let quota = WorkspaceLimits {
        max_outstanding: 2,
        memory_budget_mb: 120,
    };
    let word = host.client("wordcraft", quota).unwrap();
    let same = host.client("wordcraft", quota).unwrap();
    let mail = host.client("mailcraft", quota).unwrap();
    let (release, held) = oneshot::channel::<()>();
    let job = word
        .submit(WorkspaceOperation::Indexing, 100, |_| async move {
            held.await.unwrap();
            Ok(())
        })
        .unwrap();
    assert_eq!(same.capacity().available_memory_mb, 20);
    assert!(same
        .submit(WorkspaceOperation::Indexing, 21, |_| async { Ok(()) })
        .is_err());
    assert_eq!(host.capacity().available_memory_mb, 100);
    let (release_mail, held_mail) = oneshot::channel::<()>();
    let mail_job = mail
        .submit(
            WorkspaceOperation::AttachmentProcessing,
            80,
            |_| async move {
                held_mail.await.unwrap();
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(host.capacity().available_memory_mb, 20);
    assert!(mail
        .submit(WorkspaceOperation::Indexing, 21, |_| async { Ok(()) })
        .is_err());
    release.send(()).unwrap();
    release_mail.send(()).unwrap();
    job.wait().await.unwrap();
    mail_job.wait().await.unwrap();
    assert_eq!(host.capacity().available_memory_mb, 200);
    assert_eq!(same.capacity().available_memory_mb, 120);
}

#[tokio::test]
async fn scoped_client_cannot_register_another_or_change_existing_policy() {
    let host = WorkspaceRuntime::new(Governor::default(), WorkspaceLimits::default()).unwrap();
    let quota = WorkspaceLimits {
        max_outstanding: 1,
        memory_budget_mb: 200,
    };
    let client = host.client("gridcraft", quota).unwrap();
    assert!(client.client("other", quota).is_err());
    assert!(host
        .client("gridcraft", WorkspaceLimits::default())
        .is_err());
    assert!(host.client("bad/id", quota).is_err());
    let (release, held) = oneshot::channel::<()>();
    let job = client
        .submit(WorkspaceOperation::Indexing, 1, |_| async move {
            held.await.unwrap();
            Ok(())
        })
        .unwrap();
    assert!(host
        .client("gridcraft", quota)
        .unwrap()
        .submit(WorkspaceOperation::Indexing, 1, |_| async { Ok(()) })
        .is_err());
    release.send(()).unwrap();
    job.wait().await.unwrap();
    assert_eq!(client.capacity().available_slots, 1);
}

#[test]
fn application_registry_is_bounded() {
    let host = WorkspaceRuntime::new(Governor::default(), WorkspaceLimits::default()).unwrap();
    for id in 0..64 {
        host.client(&format!("app-{id}"), WorkspaceLimits::default())
            .unwrap();
    }
    assert!(host.client("overflow", WorkspaceLimits::default()).is_err());
    assert!(host.client("app-0", WorkspaceLimits::default()).is_ok());
}
