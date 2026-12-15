use chronos_core::{Governor, WorkspaceLimits, WorkspaceOperation, WorkspaceRuntime};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const LIMITS: WorkspaceLimits = WorkspaceLimits {
    max_outstanding: 3,
    memory_budget_mb: 100,
};
const OP: WorkspaceOperation = WorkspaceOperation::Indexing;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixed_seed_admission_model_matches_actual_workspace() {
    for seed in [1u64, 0x4348_524f, 0x5eed_0123] {
        let root = WorkspaceRuntime::new(Governor::default(), LIMITS).unwrap();
        let mut state = seed;
        let mut grants = 0u64;
        let mut rejections = 0u64;
        for _ in 0..32 {
            let mut held = Vec::new();
            let mut mem = 0;
            for _ in 0..10 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let amount = 1 + (state % 110) as u32;
                if state & 7 == 7 {
                    let cancel = CancellationToken::new();
                    cancel.cancel();
                    let result = root
                        .submit_blocking_fair(OP, 1, Duration::from_secs(1), &cancel, |_| Ok(()))
                        .await;
                    assert!(result.is_err());
                } else {
                    let (release, wait) = tokio::sync::oneshot::channel();
                    let may_admit = held.len() < LIMITS.max_outstanding
                        && mem + amount <= LIMITS.memory_budget_mb;
                    let result = root.submit(OP, amount, |_| async {
                        wait.await.expect("test owns release");
                        Ok(())
                    });
                    assert_eq!(
                        result.is_ok(),
                        may_admit,
                        "seed={seed:#x}, mem={mem}, amount={amount}"
                    );
                    if let Ok(job) = result {
                        mem += amount;
                        grants += 1;
                        held.push((job, release));
                    } else {
                        rejections += 1;
                    }
                }
                let cap = root.capacity();
                assert_eq!(cap.available_slots, LIMITS.max_outstanding - held.len());
                assert_eq!(
                    cap.available_memory_mb,
                    (LIMITS.memory_budget_mb - mem) as usize
                );
                let counters = root.admission_snapshot();
                assert_eq!(
                    (
                        counters.admitted,
                        counters.registered,
                        counters.rejected,
                        counters.pending_registration,
                        counters.rolled_back_before_registration
                    ),
                    (grants, grants, rejections, 0, 0)
                );
            }
            tokio::time::timeout(Duration::from_secs(3), async {
                let jobs: Vec<_> = held
                    .into_iter()
                    .map(|(job, release)| {
                        release.send(()).expect("job still alive");
                        job
                    })
                    .collect();
                for job in jobs {
                    job.wait().await.unwrap();
                }
            })
            .await
            .unwrap();
            assert_eq!(root.capacity().available_slots, LIMITS.max_outstanding);
            assert_eq!(
                root.capacity().available_memory_mb,
                LIMITS.memory_budget_mb as usize
            );
        }
    }
}
