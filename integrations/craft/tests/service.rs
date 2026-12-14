#![cfg(target_os = "linux")]
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn open(directory: &Path, app: &str, token: &str, op: &str, body: &[u8]) -> BufReader<UnixStream> {
    let mut stream = UnixStream::connect(directory.join("service.sock")).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    writeln!(stream, "CHRONOS/1 {app} {token} {op} {}", body.len()).unwrap();
    stream.write_all(body).unwrap();
    BufReader::new(stream)
}

fn line(stream: &mut BufReader<UnixStream>) -> String {
    let mut output = String::new();
    assert_ne!(stream.read_line(&mut output).unwrap(), 0);
    output
}

#[test]
#[ignore = "requires Linux bubblewrap and permitted user namespaces"]
fn separate_daemon_process_authenticates_and_profiles_two_clients() {
    // The ordinary test suite remains usable on Linux without user namespaces.
    // CI explicitly runs this test with --ignored and requires the sandbox.
    let parent = tempfile::tempdir().unwrap();
    std::fs::set_permissions(parent.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let cgroup_parent =
        std::env::var_os("CHRONOS_CGROUP_PARENT").expect("delegated cgroup required");
    let mut daemon = Daemon(
        Command::new(env!("CARGO_BIN_EXE_chronos-craft-service"))
            .arg(parent.path())
            .arg(env!("CARGO_BIN_EXE_chronos-craft-worker"))
            .arg(&cgroup_parent)
            .args(["gridcraft:csv", "mailcraft:mail", "chronos-monitor:monitor"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut ready = String::new();
    BufReader::new(daemon.0.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    let directory = Path::new(ready.trim().strip_prefix("READY ").unwrap());
    let grid = std::fs::read_to_string(directory.join("gridcraft.token")).unwrap();
    let mail = std::fs::read_to_string(directory.join("mailcraft.token")).unwrap();

    assert_eq!(
        std::fs::read_to_string(parent.path().join("current"))
            .unwrap()
            .trim(),
        directory.file_name().unwrap().to_str().unwrap()
    );
    let duplicate = Command::new(env!("CARGO_BIN_EXE_chronos-craft-service"))
        .arg(parent.path())
        .arg(env!("CARGO_BIN_EXE_chronos-craft-worker"))
        .arg(&cgroup_parent)
        .arg("gridcraft:csv")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!duplicate.status.success());
    assert!(parent.path().join("current").exists());

    // V2 checks credentials, scope and per-app upload leases before body.
    // Do not send a body on rejection. Existing v1 clients below still work.
    let v2 = |app: &str, token: &str, op: &str, size: usize| {
        let mut stream = UnixStream::connect(directory.join("service.sock")).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        writeln!(stream, "CHRONOS/2 {app} {token} {op} {size}").unwrap();
        BufReader::new(stream)
    };
    let mut wrong = v2("gridcraft", &mail, "csv", 8 * 1024 * 1024);
    assert_eq!(line(&mut wrong), "ERR auth\n");
    let mut wrong = v2("gridcraft", &grid, "mail", 8 * 1024 * 1024);
    assert_eq!(line(&mut wrong), "ERR operation\n");
    let mut held = v2("gridcraft", &grid, "csv", 8 * 1024 * 1024);
    assert_eq!(line(&mut held), "READY\n");
    let mut busy = v2("gridcraft", &grid, "csv", 8 * 1024 * 1024);
    assert_eq!(line(&mut busy), "ERR application-busy\n");
    // SDK receives structured backpressure without sending the large body.
    let grid_sdk = chronos_client::Client::discover(parent.path(), "gridcraft").unwrap();
    let large = tempfile::tempfile().unwrap();
    large.set_len(8 * 1024 * 1024).unwrap();
    assert!(matches!(
        grid_sdk.submit(chronos_client::Operation::Csv, large),
        Err(chronos_client::Error::Rejected(
            chronos_client::Rejection::Busy
        ))
    ));
    held.get_mut().shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(line(&mut held), "ERR upload\n");
    drop(held);

    let caps = grid_sdk.capabilities().unwrap();
    assert!(caps.csv && !caps.mail && !caps.monitor);
    assert!(matches!(
        grid_sdk.snapshot(),
        Err(chronos_client::Error::Rejected(
            chronos_client::Rejection::Unsupported
        ))
    ));
    let monitor = chronos_client::Client::discover(parent.path(), "chronos-monitor").unwrap();
    assert!(monitor.capabilities().unwrap().monitor);
    let state = monitor.snapshot().unwrap();
    assert_eq!(state.available_memory_mib, 512);
    assert_eq!(state.applications.len(), 2);
    assert_eq!(monitor.admission_metrics().unwrap().waiting, 0);
    assert!(grid_sdk.admission_metrics().is_err());

    let mut denied = open(directory, "gridcraft", &grid, "mail", b"");
    assert_eq!(line(&mut denied), "ERR operation\n");
    let mut malformed = UnixStream::connect(directory.join("service.sock")).unwrap();
    malformed
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    malformed.write_all(&[b'x'; 256]).unwrap();
    assert_eq!(line(&mut BufReader::new(malformed)), "ERR header\n");
    let mut invalid_size = UnixStream::connect(directory.join("service.sock")).unwrap();
    invalid_size
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    writeln!(invalid_size, "CHRONOS/1 gridcraft {grid} csv +1").unwrap();
    assert_eq!(line(&mut BufReader::new(invalid_size)), "ERR size\n");

    // A half-closed incomplete upload is rejected before any worker admission.
    let mut incomplete = UnixStream::connect(directory.join("service.sock")).unwrap();
    incomplete
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    writeln!(incomplete, "CHRONOS/1 gridcraft {grid} csv 8").unwrap();
    incomplete.write_all(b"a,b").unwrap();
    incomplete.shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(line(&mut BufReader::new(incomplete)), "ERR upload\n");

    let mut wrong = open(directory, "gridcraft", &mail, "csv", b"");
    assert_eq!(line(&mut wrong), "ERR auth\n");
    let mut unknown = open(directory, "gridcraft", &grid, "unknown", b"");
    assert_eq!(line(&mut unknown), "ERR operation\n");

    let mut csv = open(directory, "gridcraft", &grid, "csv", b"a,b\n1,2\n");
    let mut eml = open(
        directory,
        "mailcraft",
        &mail,
        "mail",
        b"Content-Type: text/plain\r\n\r\nhello",
    );
    let csv_job = line(&mut csv);
    let mail_job = line(&mut eml);
    assert!(csv_job.starts_with("JOB "));
    assert!(mail_job.starts_with("JOB "));
    assert_ne!(csv_job, mail_job);
    let csv_id = csv_job.trim().strip_prefix("JOB ").unwrap();
    let mail_id = mail_job.trim().strip_prefix("JOB ").unwrap();
    assert_eq!(line(&mut csv), format!("OK {csv_id} csv 8 2 2 44\n"));
    assert!(line(&mut eml).starts_with(&format!("OK {mail_id} mail ")));

    // Two independent executable clients, not merely two library handles.
    let csv_path = parent.path().join("sample.csv");
    let eml_path = parent.path().join("sample.eml");
    std::fs::write(&csv_path, b"a,b\n1,2\n").unwrap();
    std::fs::write(&eml_path, b"Content-Type: text/plain\r\n\r\nhello").unwrap();
    let a = Command::new(env!("CARGO_BIN_EXE_chronos-craft-client"))
        .arg(directory)
        .args(["gridcraft", "csv"])
        .arg(csv_path)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_chronos-craft-client"))
        .arg(directory)
        .args(["mailcraft", "mail"])
        .arg(eml_path)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    for child in [a, b] {
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success());
        let output = String::from_utf8(result.stdout).unwrap();
        assert!(output.starts_with("JOB "));
        assert!(output.lines().nth(1).unwrap().starts_with("OK "));
    }

    let mut oversized = UnixStream::connect(directory.join("service.sock")).unwrap();
    oversized
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    writeln!(oversized, "CHRONOS/1 gridcraft {grid} csv 8388609").unwrap();
    assert_eq!(line(&mut BufReader::new(oversized)), "ERR size\n");

    let background = grid_sdk
        .start(
            chronos_client::Operation::Csv,
            std::fs::File::open(parent.path().join("sample.csv")).unwrap(),
        )
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut accepted = false;
    loop {
        match background.try_recv() {
            Ok(Ok(chronos_client::Event::Accepted(_))) => accepted = true,
            Ok(Ok(chronos_client::Event::Completed(
                _,
                chronos_client::Profile::Csv { records: 2, .. },
            ))) => break,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
            other => panic!("unexpected SDK event: {other:?}"),
        }
    }
    assert!(accepted);
    assert!(monitor.snapshot().unwrap().completed >= 5);
    assert!(monitor.admission_metrics().unwrap().admitted >= 5);

    // A small mixed-client soak checks repeated release and re-admission.
    // This is not a throughput benchmark or proof against hostile input.
    std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            for _ in 0..12 {
                let mut job = open(directory, "gridcraft", &grid, "csv", b"a,b\n1,2\n");
                assert!(line(&mut job).starts_with("JOB "));
                assert!(line(&mut job).starts_with("OK "));
            }
        });
        let b = scope.spawn(|| {
            for _ in 0..12 {
                let mut job = open(
                    directory,
                    "mailcraft",
                    &mail,
                    "mail",
                    b"Content-Type: text/plain\r\n\r\nhello",
                );
                assert!(line(&mut job).starts_with("JOB "));
                assert!(line(&mut job).starts_with("OK "));
            }
        });
        a.join().unwrap();
        b.join().unwrap();
    });

    // Closing an accepted connection requests cancellation. Completion
    // may race disconnect; either way the next admission must recover.
    let mut abandoned = open(directory, "gridcraft", &grid, "csv", b"a,b\n1,2\n");
    assert!(line(&mut abandoned).starts_with("JOB "));
    drop(abandoned);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut retry = open(directory, "gridcraft", &grid, "csv", b"a,b\n");
        let answer = line(&mut retry);
        if answer.starts_with("JOB ") {
            assert!(line(&mut retry).starts_with("OK "));
            break;
        }
        assert!(matches!(
            answer.as_str(),
            "ERR application-busy\n" | "ERR admission\n"
        ));
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }

    drop(daemon.0.stdin.take());
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = daemon.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(std::time::Instant::now() < deadline, "daemon did not drain");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!directory.exists());
    assert!(!parent.path().join("current").exists());

    // Crash/restart on an idle authority: discovery and credentials must
    // not outlive the authority. The outer delegated test unit owns cleanup.
    let launch = || {
        Command::new(env!("CARGO_BIN_EXE_chronos-craft-service"))
            .arg(parent.path())
            .arg(env!("CARGO_BIN_EXE_chronos-craft-worker"))
            .arg(&cgroup_parent)
            .args(["--supervised", "gridcraft:csv"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let ready_dir = |child: &mut Child| {
        let mut ready = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        std::path::PathBuf::from(ready.trim().strip_prefix("READY ").unwrap())
    };
    let mut first = Daemon(launch());
    let old_dir = ready_dir(&mut first.0);
    let old_token = std::fs::read_to_string(old_dir.join("gridcraft.token")).unwrap();
    first.0.kill().unwrap();
    assert!(!first.0.wait().unwrap().success());
    let mut second = Daemon(launch());
    let new_dir = ready_dir(&mut second.0);
    assert_ne!(old_dir, new_dir);
    assert!(!old_dir.exists());
    let new_token = std::fs::read_to_string(new_dir.join("gridcraft.token")).unwrap();
    assert_ne!(old_token, new_token);
    let mut stale = open(&new_dir, "gridcraft", &old_token, "csv", b"");
    assert_eq!(line(&mut stale), "ERR auth\n");
    let mut valid = open(&new_dir, "gridcraft", &new_token, "csv", b"a,b\n");
    let job = line(&mut valid);
    assert!(job.starts_with("JOB "));
    assert!(line(&mut valid).starts_with("OK "));
    // Send SIGTERM to the known test child only, exercising the supervised
    // daemon path with stdin closed and no arbitrary process targeting.
    assert!(
        Command::new("/usr/bin/kill")
            .arg("-TERM")
            .arg(second.0.id().to_string())
            .status()
            .unwrap()
            .success()
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = second.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "SIGTERM drain timed out"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!new_dir.exists());
    assert!(!parent.path().join("current").exists());
    assert!(std::fs::read_dir(cgroup_parent).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("chronos-")
    }));
}
