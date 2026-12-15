#![cfg(target_os = "linux")]
use chronos_core::{Governor, WorkspaceLimits, WorkspaceRuntime};
use chronos_craft::host::{CraftHost, Operation, Profile};
use std::fs::File;
use std::io::{Seek, Write};
use std::path::Path;

fn file(bytes: &[u8]) -> File {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    file.rewind().unwrap();
    file
}

#[test]
fn independent_native_clients_use_one_runtime_without_ambient_tokio() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let authority = WorkspaceRuntime::new(Governor::default(), WorkspaceLimits::default()).unwrap();
    let quota = WorkspaceLimits {
        max_outstanding: 1,
        memory_budget_mb: 200,
    };
    let worker = Path::new(env!("CARGO_BIN_EXE_chronos-craft-worker"));
    let grid = CraftHost::new(
        runtime.handle().clone(),
        &authority,
        "gridcraft",
        quota,
        worker,
    )
    .unwrap();
    let same = grid.clone();
    let mail = CraftHost::new(
        runtime.handle().clone(),
        &authority,
        "mailcraft",
        quota,
        worker,
    )
    .unwrap();
    assert!(tokio::runtime::Handle::try_current().is_err());
    assert_eq!(
        grid.operations(),
        &[Operation::ProfileCsv, Operation::ProfileMail]
    );
    let csv = grid
        .submit(Operation::ProfileCsv, file(b"a,b\n1,2\n"))
        .unwrap();
    let csv_id = csv.id();
    assert!(same.submit(Operation::ProfileCsv, file(b"a,b")).is_err());
    let eml = mail
        .submit(
            Operation::ProfileMail,
            file(b"Content-Type: text/plain\r\n\r\nhello"),
        )
        .unwrap();
    let eml_id = eml.id();
    assert_ne!(csv_id, eml_id);
    assert_eq!(authority.capacity().available_memory_mb, 224);
    runtime.block_on(async {
        let (csv, eml) = tokio::join!(csv.wait(), eml.wait());
        let csv = csv.unwrap();
        let eml = eml.unwrap();
        assert_eq!(csv.job_id, csv_id);
        assert_eq!(eml.job_id, eml_id);
        assert!(matches!(csv.profile, Profile::Csv(p) if p.records == 2));
        assert!(matches!(eml.profile, Profile::Mail(p) if p.leaf_parts == 1));
    });
    assert_eq!(authority.capacity().available_memory_mb, 512);
    assert_eq!(grid.capacity().available_slots, 1);
}

#[test]
fn rejected_or_cancelled_host_submission_releases_quota() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let governor = Governor::default();
    let authority = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default()).unwrap();
    let host = CraftHost::new(
        runtime.handle().clone(),
        &authority,
        "wordcraft",
        WorkspaceLimits {
            max_outstanding: 1,
            memory_budget_mb: 200,
        },
        Path::new(env!("CARGO_BIN_EXE_chronos-craft-worker")),
    )
    .unwrap();
    let job = host.submit(Operation::ProfileCsv, file(b"a,b")).unwrap();
    job.cancel();
    assert!(matches!(
        runtime.block_on(job.wait()),
        Err(chronos_core::ChronosError::Cancelled)
    ));
    assert_eq!(host.capacity().available_memory_mb, 200);
    governor.begin_shutdown();
    assert!(host.submit(Operation::ProfileCsv, file(b"a,b")).is_err());
    assert_eq!(authority.capacity().available_memory_mb, 512);
}
