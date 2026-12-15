#![cfg(target_os = "linux")]
use chronos_core::{Governor, WorkspaceLimits, WorkspaceRuntime};
use chronos_craft::isolated::IsolatedCraft;
use std::io::{Seek, Write};
use std::path::Path;

#[tokio::test]
async fn real_worker_profiles_csv_and_mail_and_returns_budget() {
    let runtime = WorkspaceRuntime::new(Governor::default(), WorkspaceLimits::default()).unwrap();
    let worker = IsolatedCraft::new(Path::new(env!("CARGO_BIN_EXE_chronos-craft-worker"))).unwrap();
    let mut csv = tempfile::tempfile().unwrap();
    csv.write_all(b"a,b\n1,2\n").unwrap();
    csv.rewind().unwrap();
    let result = worker
        .csv(&runtime, csv)
        .unwrap()
        .wait()
        .await
        .unwrap()
        .output;
    assert_eq!(result.records, 2);
    assert_eq!(result.max_fields, 2);
    let mut mail = tempfile::tempfile().unwrap();
    mail.write_all(b"Content-Type: text/plain\r\n\r\nhello")
        .unwrap();
    mail.rewind().unwrap();
    let result = worker
        .mail(&runtime, mail)
        .unwrap()
        .wait()
        .await
        .unwrap()
        .output;
    assert_eq!(result.leaf_parts, 1);
    assert_eq!(runtime.capacity().available_memory_mb, 512);
}
