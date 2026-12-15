use chronos_core::{ChronosError, Governor, WorkspaceLimits, WorkspaceOperation, WorkspaceRuntime};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const LIMITS: WorkspaceLimits = WorkspaceLimits {
    max_outstanding: 2,
    memory_budget_mb: 100,
};
const WAIT: Duration = Duration::from_secs(2);

async fn waiting(root: &WorkspaceRuntime, count: usize) {
    tokio::time::timeout(WAIT, async {
        while root.admission_snapshot().waiting != count {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fifo_prevents_bypass_and_reclaims_actual_worker_reservations() {
    let governor = Governor::default();
    let root = WorkspaceRuntime::new(governor.clone(), LIMITS).unwrap();
    let a = root.client("a", LIMITS).unwrap();
    let b = root.client("b", LIMITS).unwrap();
    let (release, held) = tokio::sync::oneshot::channel();
    let first = root
        .submit(WorkspaceOperation::Indexing, 100, |_| async {
            held.await.unwrap();
            Ok(())
        })
        .unwrap();
    let aa = a.clone();
    let (release_a, held_a) = std::sync::mpsc::channel();
    let queued_a = tokio::spawn(async move {
        aa.submit_blocking_fair(
            WorkspaceOperation::Indexing,
            100,
            WAIT,
            &CancellationToken::new(),
            move |_| {
                held_a.recv_timeout(WAIT).unwrap();
                Ok("a")
            },
        )
        .await
    });
    waiting(&root, 1).await;
    let queued_b = tokio::spawn(async move {
        b.submit_blocking_fair(
            WorkspaceOperation::Indexing,
            20,
            WAIT,
            &CancellationToken::new(),
            |_| Ok("b"),
        )
        .await
    });
    waiting(&root, 2).await;
    assert!(a
        .submit_blocking(WorkspaceOperation::Indexing, 1, |_| Ok(()))
        .is_err());
    assert_eq!(root.capacity().available_slots, 1);
    release.send(()).unwrap();
    first.wait().await.unwrap();
    let a = queued_a.await.unwrap().unwrap();
    waiting(&root, 1).await;
    assert!(!queued_b.is_finished());
    assert_eq!(root.capacity().available_memory_mb, 0);
    release_a.send(()).unwrap();
    assert_eq!(a.wait().await.unwrap().output, "a");
    let b = queued_b.await.unwrap().unwrap();
    assert_eq!(b.wait().await.unwrap().output, "b");
    assert_eq!(root.capacity().available_memory_mb, 100);
    assert_eq!(root.admission_snapshot().admitted, 3);
    assert_eq!(root.admission_snapshot().peak_waiting, 2);
}

#[tokio::test]
async fn abort_timeout_and_shutdown_remove_tickets() {
    let governor = Governor::default();
    let root = WorkspaceRuntime::new(governor.clone(), LIMITS).unwrap();
    let a = root.client("a", LIMITS).unwrap();
    let b = root.client("b", LIMITS).unwrap();
    let first = root
        .submit(WorkspaceOperation::Indexing, 100, |token| async move {
            token.cancelled().await;
            Err::<(), _>(ChronosError::Cancelled)
        })
        .unwrap();
    let aa = a.clone();
    let abandoned = tokio::spawn(async move {
        aa.submit_blocking_fair(
            WorkspaceOperation::Indexing,
            10,
            WAIT,
            &CancellationToken::new(),
            |_| Ok(()),
        )
        .await
    });
    waiting(&root, 1).await;
    abandoned.abort();
    let _ = abandoned.await;
    waiting(&root, 0).await;
    assert_eq!(root.admission_snapshot().abandoned, 1);
    assert!(matches!(
        a.submit_blocking_fair(
            WorkspaceOperation::Indexing,
            10,
            Duration::from_millis(10),
            &CancellationToken::new(),
            |_| Ok(())
        )
        .await,
        Err(ChronosError::QueueTimeout { .. })
    ));
    assert_eq!(root.admission_snapshot().timed_out, 1);
    let signal = CancellationToken::new();
    let cancel = signal.clone();
    let aa = a.clone();
    let cancelled = tokio::spawn(async move {
        aa.submit_blocking_fair(WorkspaceOperation::Indexing, 10, WAIT, &cancel, |_| Ok(()))
            .await
    });
    waiting(&root, 1).await;
    signal.cancel();
    assert!(matches!(
        cancelled.await.unwrap(),
        Err(ChronosError::Cancelled)
    ));
    waiting(&root, 0).await;
    assert_eq!(root.admission_snapshot().abandoned, 2);
    let pending = tokio::spawn(async move {
        b.submit_blocking_fair(
            WorkspaceOperation::Indexing,
            10,
            WAIT,
            &CancellationToken::new(),
            |_| Ok(()),
        )
        .await
    });
    waiting(&root, 1).await;
    governor.begin_shutdown();
    assert!(matches!(
        pending.await.unwrap(),
        Err(ChronosError::Cancelled)
    ));
    assert!(first.wait().await.is_err());
    assert!(governor.shutdown(WAIT).await);
    assert_eq!(root.admission_snapshot().waiting, 0);
    assert_eq!(root.capacity().available_memory_mb, 100);
}
