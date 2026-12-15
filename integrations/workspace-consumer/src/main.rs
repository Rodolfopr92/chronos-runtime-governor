#![forbid(unsafe_code)]

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Chronos native consumer fixture requires Linux");
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use chronos_client::{CancelRequest, Client, Error, Event, OfficeKind, Operation, Profile};
    use std::{env, fs::File, io::Write, path::Path};

    let args: Vec<_> = env::args().skip(1).collect();
    assert_eq!(
        args.len(),
        6,
        "MODE RUNTIME APP DOCX EXPANDED_BYTES ENTRIES"
    );
    let client = Client::discover(Path::new(&args[1]), &args[2]);
    if args[0] == "unavailable" {
        assert!(matches!(client, Err(Error::Io(_))));
        println!("UNAVAILABLE");
        return Ok(());
    }
    let client = client?;
    assert!(!client.capabilities()?.monitor);
    let supported = client.supports_ooxml()?;
    if args[0] == "unsupported" {
        assert!(!supported);
        println!("UNSUPPORTED");
        return Ok(());
    }
    assert!(supported);
    let input = File::open(&args[3])?;
    let bytes = input.metadata()?.len();
    let mut job = client.submit(Operation::Ooxml, input)?;
    let id = job.id().to_owned();
    println!("JOB {id}");
    std::io::stdout().flush()?;
    if args[0] == "cancel" {
        let mut control = String::new();
        std::io::stdin().read_line(&mut control)?;
        assert_eq!(control.trim_end(), "cancel");
        assert!(matches!(job.cancel()?, CancelRequest::Sent));
    }
    let terminal = loop {
        match job.next_event() {
            Ok(Event::Pending(_)) => continue,
            value => break value,
        }
    };
    match args[0].as_str() {
        "cancel" => {
            assert_eq!(terminal?, Event::Cancelled(id));
            println!("CANCELLED");
        }
        "lost" => {
            assert!(matches!(terminal, Err(Error::OutcomeUnknown)));
            println!("OUTCOME_UNKNOWN");
        }
        "profile" => {
            assert_eq!(
                terminal?,
                Event::Completed(
                    id,
                    Profile::Ooxml {
                        bytes,
                        entries: args[5].parse()?,
                        uncompressed_bytes: args[4].parse()?,
                        kind: OfficeKind::Docx,
                    }
                )
            );
            println!("DOCX_METADATA");
        }
        _ => panic!("unknown fixture mode"),
    }
    Ok(())
}
