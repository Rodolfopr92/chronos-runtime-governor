use chronos_core::{Governor, WorkspaceLimits, WorkspaceOperation, WorkspaceRuntime};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const LIMITS: WorkspaceLimits = WorkspaceLimits {
    max_outstanding: 1,
    memory_budget_mb: 100,
};
const OP: WorkspaceOperation = WorkspaceOperation::Indexing;

#[test]
fn outside_runtime_rolls_back_grant() {
    let workspace = WorkspaceRuntime::new(Governor::default(), LIMITS).unwrap();
    assert!(workspace.submit_blocking(OP, 100, |_| Ok(())).is_err());
    let snapshot = workspace.admission_snapshot();
    assert_eq!(
        (
            snapshot.admitted,
            snapshot.registered,
            snapshot.rolled_back_before_registration,
            snapshot.pending_registration
        ),
        (1, 0, 1, 0)
    );
    assert_eq!(workspace.capacity().available_memory_mb, 100);
}

#[tokio::test]
async fn held_capacity_and_shutdown_are_not_additional_grants() {
    let governor = Governor::default();
    let workspace = WorkspaceRuntime::new(governor.clone(), LIMITS).unwrap();
    let (release, held) = tokio::sync::oneshot::channel();
    let job = workspace
        .submit(OP, 100, |_| async {
            held.await.unwrap();
            Ok(())
        })
        .unwrap();
    assert!(workspace.submit_blocking(OP, 1, |_| Ok(())).is_err());
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(workspace
        .submit_blocking_fair(OP, 1, Duration::from_millis(50), &cancelled, |_| Ok(()))
        .await
        .is_err());
    release.send(()).unwrap();
    job.wait().await.unwrap();
    assert!(governor.shutdown(Duration::from_secs(1)).await);
    assert!(workspace.submit_blocking(OP, 100, |_| Ok(())).is_err());
    let stats = workspace.admission_snapshot();
    assert_eq!(
        (
            stats.admitted,
            stats.registered,
            stats.rolled_back_before_registration,
            stats.pending_registration,
            stats.rejected
        ),
        (1, 1, 0, 0, 2)
    );
    assert_eq!(
        (
            workspace.capacity().available_slots,
            workspace.capacity().available_memory_mb
        ),
        (1, 100)
    );
}
