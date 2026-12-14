//! Minimal native client for the versioned, one-job-per-connection service.
#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use chronos_craft::service::connect;
    use std::fs::File;
    use std::io::{self, BufRead, BufReader, Read, Write};
    use std::path::Path;
    use std::time::Duration;

    let mut args = std::env::args_os().skip(1);
    let directory = args.next().ok_or("missing service directory")?;
    let application = args.next().ok_or("missing application")?;
    let operation = args.next().ok_or("missing operation")?;
    let path = args.next().ok_or("missing authorized input file")?;
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let application = application.to_str().ok_or("invalid application")?;
    if application.is_empty()
        || application.len() > 64
        || !application
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("invalid application ID".into());
    }
    let operation = operation.to_str().ok_or("invalid operation")?;
    if !matches!(operation, "csv" | "mail") {
        return Err("unsupported operation".into());
    }
    let directory = Path::new(&directory);
    let mut token = String::new();
    File::open(directory.join(format!("{application}.token")))?
        .take(65)
        .read_to_string(&mut token)?;
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid credential".into());
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > 8 * 1024 * 1024 {
        return Err("input must be a bounded regular file".into());
    }
    let mut stream = connect(directory)?;
    stream.set_read_timeout(Some(Duration::from_secs(100)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    writeln!(
        stream,
        "CHRONOS/1 {application} {token} {operation} {}",
        metadata.len()
    )?;
    if io::copy(&mut file.take(metadata.len()), &mut stream)? != metadata.len() {
        return Err("input changed during upload".into());
    }
    let mut reader = BufReader::new(stream);
    let mut response = String::new();
    let mut accepted = None;
    loop {
        response.clear();
        let count = reader.by_ref().take(257).read_line(&mut response)?;
        if count == 0 || count > 256 || !response.ends_with('\n') {
            return Err("invalid or incomplete service response".into());
        }
        let mut words = response.split_ascii_whitespace();
        match words.next() {
            Some("JOB") if accepted.is_none() => {
                accepted = Some(words.next().ok_or("missing job identity")?.to_owned());
                print!("{response}");
            }
            Some("OK") if words.next() == accepted.as_deref() && accepted.is_some() => {
                print!("{response}");
                return Ok(());
            }
            _ => return Err("service rejected or failed the job".into()),
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("local Craft client is supported on Linux only");
    std::process::exit(1);
}
