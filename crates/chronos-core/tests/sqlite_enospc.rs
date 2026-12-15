#![cfg(target_os = "linux")]

use chronos_core::{ChronosError, HealthService};
use rusqlite::{Connection, Error, ErrorCode};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const CAP: u64 = 4 * 1024 * 1024;
const PAGE: u64 = 4096;

fn output(program: &str, options: &[&str], path: &Path) -> String {
    let result = Command::new(program)
        .args(options)
        .arg(path)
        .output()
        .unwrap();
    assert!(result.status.success(), "{program} rejected test mount");
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn authorized_mount() -> PathBuf {
    let mount = PathBuf::from(
        std::env::var_os("CHRONOS_SQLITE_ENOSPC_MOUNT").expect("dedicated 4 MiB tmpfs required"),
    )
    .canonicalize()
    .unwrap();
    assert_eq!(
        output(
            "findmnt",
            &[
                "--noheadings",
                "--raw",
                "--output",
                "SOURCE,FSTYPE",
                "--mountpoint"
            ],
            &mount
        ),
        "chronos-sqlite-enospc tmpfs"
    );
    let size = output("stat", &["-f", "--format=%b %S", "--"], &mount);
    let fields: Vec<u64> = size
        .split_whitespace()
        .map(|s| s.parse().unwrap())
        .collect();
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].checked_mul(fields[1]), Some(CAP));
    assert_eq!(fs::read_dir(&mount).unwrap().count(), 0);
    mount
}

fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn rows(db: &Connection) -> (i64, i64, i64) {
    (
        count(db, "nest_metrics"),
        count(db, "vault_metrics"),
        count(db, "demo_events"),
    )
}

#[test]
#[ignore = "requires a dedicated disposable 4 MiB tmpfs"]
fn sqlite_wal_commit_recovers_after_real_enospc() {
    let started = Instant::now();
    let root = tempfile::tempdir_in(authorized_mount()).unwrap();
    let service = HealthService::new(root.path());
    service.initialize_demo().unwrap();
    let db = Connection::open(root.path().join("chronos-showcase.db")).unwrap();
    let journal: String = db
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
    db.execute_batch("CREATE TABLE recovery_probe (payload BLOB)")
        .unwrap();
    service.record_snapshot().unwrap();
    service.checkpoint_wal().unwrap();
    let before = rows(&db);
    assert_eq!(before, (1, 1, 240));

    let filler = root.path().join("capacity-fixture");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&filler)
        .unwrap();
    let mut observed_enospc = false;
    let mut written = 0;
    for _ in 0..=CAP / PAGE {
        match file.write_all(&[0xa5; PAGE as usize]) {
            Ok(()) => written += PAGE,
            Err(err) => {
                assert_eq!(err.raw_os_error(), Some(28), "{err}");
                observed_enospc = true;
                break;
            }
        }
    }
    drop(file);
    assert!(observed_enospc, "bounded tmpfs did not produce ENOSPC");
    assert!(service.snapshot().unwrap().database.integrity_ok);
    assert!(matches!(
        service.record_snapshot(),
        Err(ChronosError::Storage(_))
    ));
    assert_eq!(
        rows(&db),
        before,
        "failed transaction committed part of its pair"
    );
    let error = db
        .execute("INSERT INTO recovery_probe VALUES (zeroblob(8192))", [])
        .unwrap_err();
    assert!(matches!(error, Error::SqliteFailure(code, _) if code.code == ErrorCode::DiskFull));
    assert_eq!(count(&db, "recovery_probe"), 0);

    fs::remove_file(filler).unwrap();
    service.record_snapshot().unwrap();
    service.checkpoint_wal().unwrap();
    assert_eq!(
        rows(&db),
        (2, 2, 240),
        "retry did not add exactly one metric pair"
    );
    assert!(service.snapshot().unwrap().database.integrity_ok);
    assert_eq!(count(&db, "recovery_probe"), 0);
    println!("sqlite_enospc mount_bytes={CAP} fixture_bytes={written} errno=28 sqlite=SQLITE_FULL baseline=1,1,240-after_retry=2,2,240 elapsed_ms={}", started.elapsed().as_millis());
}
