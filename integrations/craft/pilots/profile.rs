//! Local pilot overlay for a native Craft CLI. No renderer or parser changes.
use chronos_client::{Client, Event, Operation, Profile};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

pub fn run(args: &[String], app: &str, operation: Operation) -> Result<(), String> {
    if args.len() != 2 {
        return Err("usage: chronos-profile RUNTIME_PARENT AUTHORIZED_FILE".into());
    }
    let client = Client::discover(Path::new(&args[0]), app).map_err(|e| e.to_string())?;
    let caps = client.capabilities().map_err(|e| e.to_string())?;
    if !match operation {
        Operation::Csv => caps.csv,
        Operation::Mail => caps.mail,
    } {
        return Err("operation not available from Chronos".into());
    }
    let file = File::open(&args[1]).map_err(|_| "cannot open input".to_owned())?;
    let mut job = client.submit(operation, file).map_err(|e| e.to_string())?;
    println!("JOB {}", job.id());
    let verify_cancellation = std::env::var_os("CHRONOS_PILOT_VERIFY_CANCEL").as_deref()
        == Some(std::ffi::OsStr::new("1"));
    if verify_cancellation {
        // Disposable pilot only: admission and a confirmed running fixture
        // can be synchronized by CI without changing the ordinary CLI path.
        io::stdout().flush().map_err(|e| e.to_string())?;
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut command = [0; 7];
            let result = io::stdin().read_exact(&mut command).is_ok() && &command == b"CANCEL\n";
            let _ = sender.send(result);
        });
        if receiver.recv_timeout(Duration::from_secs(4)) != Ok(true) {
            return Err("verification cancellation control was not received".into());
        }
        let delivery = job.cancel().map_err(|e| e.to_string())?;
        println!("CANCEL_REQUESTED {delivery:?}");
    }
    loop {
        match job.next_event().map_err(|e| e.to_string())? {
            Event::Pending(_) => {}
            Event::Completed(
                id,
                Profile::Csv {
                    records,
                    max_fields,
                    ..
                },
            ) => {
                println!("OK {id} csv {records} {max_fields}");
                return Ok(());
            }
            Event::Completed(
                id,
                Profile::Mail {
                    leaf_parts,
                    attachments,
                    ..
                },
            ) => {
                println!("OK {id} mail {leaf_parts} {attachments}");
                return Ok(());
            }
            Event::Cancelled(id) if verify_cancellation => {
                println!("CANCELLED {id}");
                return Ok(());
            }
            _ => return Err("Chronos job did not complete".into()),
        }
    }
}
