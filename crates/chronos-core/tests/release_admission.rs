use chronos_core::{ChronosError, Governor, WorkspaceLimits, WorkspaceOperation, WorkspaceRuntime};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const DEADLINE: Duration = Duration::from_secs(2);
const LIMITS: WorkspaceLimits = WorkspaceLimits {
    max_outstanding: 1,
    memory_budget_mb: 100,
};

async fn waiting(root: &WorkspaceRuntime, count: usize) {
    tokio::time::timeout(DEADLINE, async {
        while root.admission_snapshot().waiting != count {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("waiter count");
}

#[tokio::test]
async fn queue_and_memory_boundaries_recover() {
    let root = WorkspaceRuntime::new(Governor::default(), LIMITS).unwrap();
    assert!(root
        .submit(WorkspaceOperation::Indexing, 101, |_| async { Ok(()) })
        .is_err());
    let (release, held) = tokio::sync::oneshot::channel();
    let holder = root
        .submit(WorkspaceOperation::Indexing, 100, |_| async {
            held.await.unwrap();
            Ok(())
        })
        .unwrap();
    assert_eq!(root.capacity().available_memory_mb, 0);
    assert_eq!(root.capacity().available_slots, 0);
    let mut queued = Vec::new();
    for number in 0..32 {
        let client = root.client(&format!("test-{number}"), LIMITS).unwrap();
        queued.push(tokio::spawn(async move {
            let job = client
                .submit_blocking_fair(
                    WorkspaceOperation::Indexing,
                    1,
                    DEADLINE,
                    &CancellationToken::new(),
                    |_| Ok(()),
                )
                .await?;
            job.wait().await
        }));
        waiting(&root, number + 1).await;
    }
    let overflow = root.client("extra", LIMITS).unwrap();
    assert!(matches!(
        overflow
            .submit_blocking_fair(
                WorkspaceOperation::Indexing,
                1,
                DEADLINE,
                &CancellationToken::new(),
                |_| Ok(()),
            )
            .await,
        Err(ChronosError::WorkloadFailed(message)) if message.contains("queue full")
    ));
    release.send(()).unwrap();
    holder.wait().await.unwrap();
    for job in queued {
        job.await.unwrap().unwrap();
    }
    assert_eq!(root.admission_snapshot().waiting, 0);
    assert_eq!(root.capacity().available_memory_mb, 100);
    assert_eq!(root.capacity().available_slots, 1);
}

async fn small_admission_ms(client: &WorkspaceRuntime, operation: WorkspaceOperation) -> u128 {
    let begun = Instant::now();
    let job = client
        .submit_blocking_fair(operation, 10, DEADLINE, &CancellationToken::new(), |_| {
            Ok(())
        })
        .await
        .unwrap();
    let elapsed = begun.elapsed().as_millis();
    job.wait().await.unwrap();
    elapsed
}

fn p95(mut values: Vec<u128>) -> u128 {
    values.sort_unstable();
    values[(values.len() * 95).div_ceil(100) - 1]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_craft_client_cannot_bypass_the_other_in_fifo() {
    let limits = WorkspaceLimits {
        max_outstanding: 2,
        memory_budget_mb: 100,
    };
    let root = WorkspaceRuntime::new(Governor::default(), limits).unwrap();
    for (busy, busy_op, small, small_op) in [
        (
            "gridcraft",
            WorkspaceOperation::Indexing,
            "mailcraft",
            WorkspaceOperation::AttachmentProcessing,
        ),
        (
            "mailcraft",
            WorkspaceOperation::AttachmentProcessing,
            "gridcraft",
            WorkspaceOperation::Indexing,
        ),
    ] {
        let busy_client = root.client(busy, limits).unwrap();
        let small_client = root.client(small, limits).unwrap();
        let mut idle = Vec::new();
        let mut loaded = Vec::new();
        for _ in 0..24 {
            idle.push(small_admission_ms(&small_client, small_op).await);
        }
        for _ in 0..24 {
            let (release, held) = tokio::sync::oneshot::channel();
            let in_flight = busy_client
                .submit(busy_op, 95, |_| async {
                    held.await.unwrap();
                    Ok(())
                })
                .unwrap();
            let small_client = small_client.clone();
            let upcoming =
                tokio::spawn(async move { small_admission_ms(&small_client, small_op).await });
            waiting(&root, 1).await;
            // A busy caller cannot immediately take capacity ahead of a queued peer.
            assert_eq!(root.capacity().available_memory_mb, 5);
            assert_eq!(root.capacity().available_slots, 1);
            assert!(matches!(
                busy_client.submit_blocking(busy_op, 1, |_| Ok(())),
                Err(ChronosError::WorkloadFailed(message)) if message.contains("queue has precedence")
            ));
            tokio::time::sleep(Duration::from_millis(12)).await;
            release.send(()).unwrap();
            in_flight.wait().await.unwrap();
            loaded.push(upcoming.await.unwrap());
        }
        let idle = p95(idle);
        let loaded = p95(loaded);
        println!("{small} admission p95: {idle} ms idle / {loaded} ms under {busy} pressure; 0/24 timeouts");
    }
    assert_eq!(root.admission_snapshot().waiting, 0);
    assert_eq!(root.capacity().available_slots, 2);
    assert_eq!(root.capacity().available_memory_mb, 100);
}
