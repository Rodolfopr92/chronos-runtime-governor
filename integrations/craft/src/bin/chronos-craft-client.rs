//! Minimal CLI using the same lightweight SDK as native editors.
#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use chronos_client::{Client, Event, Operation, Profile};
    use std::fs::File;
    use std::path::Path;

    let mut args = std::env::args_os().skip(1);
    let directory = args.next().ok_or("missing service directory")?;
    let application = args.next().ok_or("missing application")?;
    let operation = args.next().ok_or("missing operation")?;
    let path = args.next().ok_or("missing authorized input file")?;
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let app = application.to_str().ok_or("invalid application")?;
    let operation = match operation.to_str() {
        Some("csv") => Operation::Csv,
        Some("mail") => Operation::Mail,
        Some("ooxml") => Operation::Ooxml,
        _ => return Err("unsupported operation".into()),
    };
    let client = Client::open(Path::new(&directory), app)?;
    let mut job = client.submit(operation, File::open(path)?)?;
    println!("JOB {}", job.id());
    loop {
        match job.next_event()? {
            Event::Pending(_) => {}
            Event::Completed(
                id,
                Profile::Csv {
                    bytes,
                    records,
                    max_fields,
                    delimiter,
                },
            ) => {
                println!(
                    "OK {id} csv {bytes} {records} {max_fields} {}",
                    delimiter as u32
                );
                return Ok(());
            }
            Event::Completed(
                id,
                Profile::Mail {
                    bytes,
                    leaf_parts,
                    decoded_bytes,
                    attachments,
                    attachment_bytes,
                },
            ) => {
                println!(
                    "OK {id} mail {bytes} {leaf_parts} {decoded_bytes} {attachments} {attachment_bytes}"
                );
                return Ok(());
            }
            Event::Completed(
                id,
                Profile::Ooxml {
                    bytes,
                    entries,
                    uncompressed_bytes,
                    kind,
                },
            ) => {
                println!(
                    "OK {id} ooxml {bytes} {entries} {uncompressed_bytes} {}",
                    kind.wire()
                );
                return Ok(());
            }
            _ => return Err("service job did not complete".into()),
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("local Craft client is supported on Linux only");
    std::process::exit(1);
}
