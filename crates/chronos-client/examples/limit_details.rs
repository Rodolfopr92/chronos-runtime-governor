//! Standalone consumer: cargo run -p chronos-client --example limit_details -- RUNTIME APP CSV
//! Also executed with a private protocol fixture by cargo test --example limit_details.
#[cfg(target_os = "linux")]
mod native {
    use chronos_client::{Client, Event, Operation, Profile};
    use std::fs::File;
    use std::path::Path;
    use std::sync::mpsc::TryRecvError;
    use std::time::Duration;

    pub fn run(parent: &Path, application: &str, input: File) -> Result<Profile, String> {
        let client = Client::discover(parent, application).map_err(|e| e.to_string())?;
        if !client.supports_limit_details().map_err(|e| e.to_string())? {
            return Err("authority does not advertise limit-errors".into());
        }
        let job = client
            .start_with_limit_details(Operation::Csv, input)
            .map_err(|e| e.to_string())?;
        loop {
            match job.try_recv() {
                Ok(Ok(Event::Completed(_, profile))) => return Ok(profile),
                Ok(Ok(Event::Failed(_, failure))) => {
                    return Err(format!("job failed: {failure:?}"));
                }
                Ok(Ok(Event::Cancelled(_))) => return Err("job cancelled".into()),
                Ok(Err(error)) => return Err(error.to_string()),
                Ok(Ok(Event::Accepted(_) | Event::Pending(_))) => {}
                Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(10)),
                Err(TryRecvError::Disconnected) => {
                    return Err("job outcome unknown; do not automatically retry".into());
                }
            }
        }
    }

    pub fn entry() -> Result<(), String> {
        let args: Vec<_> = std::env::args().collect();
        if args.len() != 4 {
            return Err("usage: limit_details RUNTIME APP CSV".into());
        }
        let profile = run(
            Path::new(&args[1]),
            &args[2],
            File::open(&args[3]).map_err(|e| e.to_string())?,
        )?;
        println!("{profile:?}");
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::fs::{self, DirBuilder, OpenOptions};
        use std::io::{BufRead, BufReader, Read, Write};
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
        use std::os::unix::net::{UnixListener, UnixStream};
        use std::path::PathBuf;
        use std::time::{Instant, SystemTime, UNIX_EPOCH};

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        fn private_write(path: &Path, data: &[u8]) {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
                .unwrap()
                .write_all(data)
                .unwrap();
        }
        fn accept(listener: &UnixListener) -> UnixStream {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream
                            .set_read_timeout(Some(Duration::from_secs(3)))
                            .unwrap();
                        return stream;
                    }
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("fixture accept: {e}"),
                }
            }
        }

        #[test]
        fn executable_consumer_distinguishes_terminals_and_never_replays() {
            let cases = [
                (true, Some("OK {} csv 4 2 1 44\n"), None),
                (
                    true,
                    Some("FAILED {} worker-cpu-budget\n"),
                    Some("job failed: WorkerCpuBudgetExceeded"),
                ),
                (
                    true,
                    Some("FAILED {} worker-wall-deadline\n"),
                    Some("job failed: WorkerWallDeadlineExceeded"),
                ),
                (true, Some("CANCELLED {}\n"), Some("job cancelled")),
                (
                    true,
                    None,
                    Some("Chronos job outcome unknown; do not automatically retry"),
                ),
                (
                    false,
                    None,
                    Some("authority does not advertise limit-errors"),
                ),
            ];
            for (index, (supported, terminal, expected_error)) in cases.into_iter().enumerate() {
                let ns = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos();
                let root = Scratch(
                    std::env::temp_dir()
                        .join(format!("ch-example-{}-{ns}-{index}", std::process::id())),
                );
                DirBuilder::new().mode(0o700).create(&root.0).unwrap();
                let session = root.0.join("chronos-abcdef");
                DirBuilder::new().mode(0o700).create(&session).unwrap();
                let token = "a".repeat(64);
                private_write(&root.0.join("current"), b"chronos-abcdef\n");
                private_write(&session.join("fixture.token"), token.as_bytes());
                let input = root.0.join("input");
                private_write(&input, b"a\n1\n");
                let socket = session.join("service.sock");
                let listener = UnixListener::bind(&socket).unwrap();
                fs::set_permissions(&socket, fs::Permissions::from_mode(0o600)).unwrap();
                listener.set_nonblocking(true).unwrap();
                let worker = std::thread::spawn(move || {
                    let mut caps = BufReader::new(accept(&listener));
                    let mut line = String::new();
                    caps.read_line(&mut line).unwrap();
                    assert_eq!(line, format!("CHRONOS/2 fixture {token} caps 0\n"));
                    caps.get_mut()
                        .write_all(if supported {
                            b"CAPS 2 csv limit-errors\n"
                        } else {
                            b"CAPS 2 csv\n"
                        })
                        .unwrap();
                    if supported {
                        let mut submission = BufReader::new(accept(&listener));
                        line.clear();
                        submission.read_line(&mut line).unwrap();
                        assert_eq!(line, format!("CHRONOS/2 fixture {token} csv-limits 4\n"));
                        submission.get_mut().write_all(b"READY\n").unwrap();
                        let mut body = [0; 4];
                        submission.read_exact(&mut body).unwrap();
                        assert_eq!(&body, b"a\n1\n");
                        let id = "00000000-0000-0000-0000-000000000001";
                        write!(submission.get_mut(), "JOB {id}\n").unwrap();
                        if let Some(frame) = terminal {
                            submission
                                .get_mut()
                                .write_all(frame.replace("{}", id).as_bytes())
                                .unwrap();
                        }
                    }
                    listener
                });
                let result = run(&root.0, "fixture", File::open(input).unwrap());
                match expected_error {
                    None => assert!(matches!(result, Ok(Profile::Csv { records: 2, .. }))),
                    Some(expected) => assert_eq!(result.unwrap_err(), expected),
                }
                let listener = worker.join().unwrap();
                assert!(
                    matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
                );
            }
        }
    }
}
fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    let result = native::entry();
    #[cfg(not(target_os = "linux"))]
    let result: Result<(), String> = Err("local Chronos transport requires Linux".into());
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
