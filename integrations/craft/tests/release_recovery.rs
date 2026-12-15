#![cfg(target_os = "linux")]

use chronos_core::{ChronosError, Governor, JobState, WorkspaceLimits, WorkspaceRuntime};
use chronos_craft::isolated::IsolatedCraft;
use std::fs::{self, File};
use std::io::{Seek, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const WAIT: Duration = Duration::from_secs(4);
const LIMITS: WorkspaceLimits = WorkspaceLimits {
    max_outstanding: 1,
    memory_budget_mb: 144,
};

fn fixture(bytes: &[u8]) -> File {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    file.rewind().unwrap();
    file
}

async fn wait_for(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(WAIT, async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("fixture deadline");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trusted_worker_crash_unblocks_the_other_application() {
    let dir = tempfile::tempdir().unwrap();
    let worker = dir.path().join("worker");
    let ready = dir.path().join("started");
    let fail = dir.path().join("fail-now");
    // The generated fixture only signals itself and only after the test has
    // observed real child startup and queued the other application.
    fs::write(
        &worker,
        format!(
            "#!/bin/sh\n: > {:?}\nwhile [ ! -f {:?} ]; do /usr/bin/sleep 0.01; done\nkill -KILL \"$$\"\n",
            ready, fail
        ),
    )
    .unwrap();
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    let trusted_fixture = IsolatedCraft::new(&worker).unwrap();
    let real_worker =
        IsolatedCraft::new(Path::new(env!("CARGO_BIN_EXE_chronos-craft-worker"))).unwrap();
    let governor = Governor::default();
    let mut events = governor.subscribe();
    let workspace = WorkspaceRuntime::new(governor.clone(), LIMITS).unwrap();
    let grid = workspace.client("gridcraft", LIMITS).unwrap();
    let mail = workspace.client("mailcraft", LIMITS).unwrap();

    let interrupted = trusted_fixture.csv(&grid, fixture(b"a,b\n1,2\n")).unwrap();
    let id = interrupted.id();
    wait_for(|| ready.exists()).await;
    let pending = tokio::spawn(async move {
        real_worker
            .mail_fair(
                &mail,
                fixture(b"Content-Type: text/plain\r\n\r\nhello"),
                WAIT,
                &CancellationToken::new(),
            )
            .await
            .unwrap()
            .wait()
            .await
            .unwrap()
    });
    wait_for(|| workspace.admission_snapshot().waiting == 1).await;
    assert_eq!(workspace.capacity().available_memory_mb, 0);
    assert_eq!(workspace.capacity().available_slots, 0);
    fs::write(fail, b"").unwrap();
    assert!(matches!(
        tokio::time::timeout(WAIT, interrupted.wait()).await.unwrap(),
        Err(ChronosError::WorkloadFailed(message)) if message == "limited worker failed"
    ));
    let mail = tokio::time::timeout(WAIT, pending).await.unwrap().unwrap();
    assert_eq!(mail.output.leaf_parts, 1);
    assert_eq!(workspace.capacity().available_memory_mb, 144);
    assert_eq!(workspace.capacity().available_slots, 1);
    assert_eq!(workspace.admission_snapshot().waiting, 0);
    assert_eq!(governor.snapshot().await.total_failed, 1);
    let mut finals = Vec::new();
    while let Ok(event) = events.try_recv() {
        if event.job.id == id
            && matches!(
                event.job.state,
                JobState::Failed | JobState::Completed | JobState::Cancelled | JobState::TimedOut
            )
        {
            finals.push(event.job.state);
        }
    }
    assert_eq!(finals, [JobState::Failed]);
}

#[tokio::test]
async fn invalid_csv_does_not_poison_a_following_large_csv_and_mime() {
    let authority = WorkspaceRuntime::new(Governor::default(), LIMITS).unwrap();
    let worker = IsolatedCraft::new(Path::new(env!("CARGO_BIN_EXE_chronos-craft-worker"))).unwrap();
    assert!(
        worker
            .csv(&authority, fixture(b"a,b\n\xff,2\n"))
            .unwrap()
            .wait()
            .await
            .is_err()
    );
    assert_eq!(authority.capacity().available_slots, 1);

    let csv = "alpha,beta,gamma\n".repeat(30_000);
    let result = worker
        .csv(&authority, fixture(csv.as_bytes()))
        .unwrap()
        .wait()
        .await
        .unwrap()
        .output;
    assert_eq!(result.records, 30_000);
    assert_eq!(result.max_fields, 3);
    let message = include_bytes!("../fixtures/sample.eml");
    let result = worker
        .mail(&authority, fixture(message))
        .unwrap()
        .wait()
        .await
        .unwrap()
        .output;
    assert_eq!(result.leaf_parts, 2);
    assert_eq!(result.attachment_candidates, 1);
    assert_eq!(result.attachment_bytes, 8);
    assert_eq!(authority.capacity().available_memory_mb, 144);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in trusted-worker process soak; approximately 30 seconds"]
async fn mixed_worker_process_burst_soak() {
    let governor = Governor::default();
    let workspace = WorkspaceRuntime::new(governor.clone(), LIMITS).unwrap();
    let grid = workspace.client("gridcraft", LIMITS).unwrap();
    let mail = workspace.client("mailcraft", LIMITS).unwrap();
    let worker = IsolatedCraft::new(Path::new(env!("CARGO_BIN_EXE_chronos-craft-worker"))).unwrap();
    let csv = "alpha,beta,gamma\n".repeat(3_001);
    let token = CancellationToken::new();
    let mut csv_wait = Vec::new();
    let mut mail_wait = Vec::new();
    let barrier = tokio::sync::Barrier::new(2);
    let grid_run = async {
        for _ in 0..3 {
            barrier.wait().await;
            let stop = std::time::Instant::now() + Duration::from_secs(9);
            while std::time::Instant::now() < stop {
                let started = std::time::Instant::now();
                let job = worker
                    .csv_fair(&grid, fixture(csv.as_bytes()), WAIT, &token)
                    .await
                    .unwrap();
                csv_wait.push(started.elapsed().as_micros());
                assert_eq!(job.wait().await.unwrap().output.records, 3_001);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    let mail_run = async {
        for _ in 0..3 {
            barrier.wait().await;
            let stop = std::time::Instant::now() + Duration::from_secs(9);
            while std::time::Instant::now() < stop {
                let started = std::time::Instant::now();
                let job = worker
                    .mail_fair(
                        &mail,
                        fixture(include_bytes!("../fixtures/sample.eml")),
                        WAIT,
                        &token,
                    )
                    .await
                    .unwrap();
                mail_wait.push(started.elapsed().as_micros());
                assert_eq!(job.wait().await.unwrap().output.attachment_bytes, 8);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(45), async {
        tokio::join!(grid_run, mail_run);
    })
    .await
    .unwrap();
    assert_eq!(workspace.admission_snapshot().waiting, 0);
    assert_eq!(workspace.admission_snapshot().timed_out, 0);
    assert_eq!(workspace.capacity().available_slots, 1);
    assert_eq!(workspace.capacity().available_memory_mb, 144);
    assert_eq!(
        governor.snapshot().await.total_completed as usize,
        csv_wait.len() + mail_wait.len()
    );
    for (app, mut waits) in [("gridcraft", csv_wait), ("mailcraft", mail_wait)] {
        waits.sort_unstable();
        println!(
            "{app}: {} jobs; p95 submission/admission latency {} µs",
            waits.len(),
            waits[(waits.len() * 95).div_ceil(100) - 1]
        );
    }
}
