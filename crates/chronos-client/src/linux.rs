use crate::{
    Application, Capabilities, Error, Event, Operation, Profile, Rejection, Snapshot, MAX_INPUT,
    MAX_LINE,
};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const IO: Duration = Duration::from_millis(100);
const REQUEST: Duration = Duration::from_secs(10);
const RESULT: Duration = Duration::from_secs(95);

#[derive(Clone)]
pub struct Client {
    directory: PathBuf,
    app: String,
    // Intentionally no Debug implementation; do not expose this to a renderer.
    token: String,
    active: Arc<AtomicBool>,
}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn read_small(path: &Path, limit: u64) -> Result<String, Error> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Error::InvalidInput);
    }
    let mut value = String::new();
    file.take(limit + 1).read_to_string(&mut value)?;
    if value.len() as u64 > limit {
        return Err(Error::InvalidInput);
    }
    Ok(value)
}

fn socket(directory: &Path) -> Result<UnixStream, Error> {
    let stream = UnixStream::connect(directory.join("service.sock"))?;
    stream.set_read_timeout(Some(IO))?;
    stream.set_write_timeout(Some(IO))?;
    Ok(stream)
}

fn retry(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::WouldBlock
    )
}

fn send(stream: &mut UnixStream, mut data: &[u8], deadline: Instant) -> Result<(), Error> {
    while !data.is_empty() {
        if Instant::now() >= deadline {
            return Err(Error::Deadline);
        }
        match stream.write(data) {
            Ok(0) => return Err(Error::Protocol),
            Ok(n) => data = &data[n..],
            Err(e) if retry(&e) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

struct Wire {
    stream: UnixStream,
    partial: Vec<u8>,
}

impl Wire {
    fn line(&mut self, deadline: Instant) -> Result<String, Error> {
        loop {
            if Instant::now() >= deadline {
                return Err(Error::Deadline);
            }
            let mut byte = [0];
            match self.stream.read(&mut byte) {
                Ok(0) => return Err(Error::Protocol),
                Ok(_) if byte[0] == b'\n' => {
                    return String::from_utf8(std::mem::take(&mut self.partial))
                        .map_err(|_| Error::Protocol);
                }
                Ok(_) => {
                    self.partial.push(byte[0]);
                    if self.partial.len() >= MAX_LINE {
                        return Err(Error::Protocol);
                    }
                }
                Err(e) if retry(&e) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

fn rejection(line: &str) -> Option<Error> {
    let code = line.strip_prefix("ERR ")?;
    Some(Error::Rejected(match code {
        "auth" => Rejection::Auth,
        "operation" | "protocol" => Rejection::Unsupported,
        "busy" | "application-busy" | "admission" => Rejection::Busy,
        "size" | "header" | "upload" => Rejection::Input,
        "shutdown" => Rejection::Shutdown,
        "deadline" => Rejection::Deadline,
        _ => Rejection::Other,
    }))
}

fn number(value: Option<&str>) -> Result<u64, Error> {
    let value = value.ok_or(Error::Protocol)?;
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Protocol);
    }
    value.parse().map_err(|_| Error::Protocol)
}

fn identity(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

impl Client {
    /// A trusted launcher supplies the runtime parent; never accept it from web content.
    /// Discovery is not automatic reconnection or authorization to other OS identities.
    pub fn discover(parent: &Path, app: &str) -> Result<Self, Error> {
        let record = read_small(&parent.join("current"), 128)?;
        let name = record.strip_suffix('\n').ok_or(Error::Protocol)?;
        if !name
            .strip_prefix("chronos-")
            .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err(Error::Protocol);
        }
        Self::open(&parent.join(name), app)
    }

    pub fn open(directory: &Path, app: &str) -> Result<Self, Error> {
        if !valid_name(app) {
            return Err(Error::InvalidInput);
        }
        let token = read_small(&directory.join(format!("{app}.token")), 64)?;
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::InvalidInput);
        }
        Ok(Self {
            directory: directory.to_owned(),
            app: app.to_owned(),
            token,
            active: Arc::new(AtomicBool::new(false)),
        })
    }

    fn request(&self, operation: &str, size: u64) -> Result<Wire, Error> {
        let mut stream = socket(&self.directory)?;
        let header = format!("CHRONOS/1 {} {} {operation} {size}\n", self.app, self.token);
        send(&mut stream, header.as_bytes(), Instant::now() + REQUEST)?;
        Ok(Wire {
            stream,
            partial: Vec::new(),
        })
    }

    pub fn capabilities(&self) -> Result<Capabilities, Error> {
        let mut wire = self.request("caps", 0)?;
        let line = wire.line(Instant::now() + REQUEST)?;
        if let Some(error) = rejection(&line) {
            return Err(error);
        }
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("CAPS") || words.next() != Some("1") {
            return Err(Error::Protocol);
        }
        let mut caps = Capabilities {
            csv: false,
            mail: false,
            monitor: false,
        };
        for word in words {
            match word {
                "csv" if !caps.csv => caps.csv = true,
                "mail" if !caps.mail => caps.mail = true,
                "monitor" if !caps.monitor => caps.monitor = true,
                _ => return Err(Error::Protocol),
            }
        }
        Ok(caps)
    }

    pub fn snapshot(&self) -> Result<Snapshot, Error> {
        let mut wire = self.request("monitor", 0)?;
        let deadline = Instant::now() + REQUEST;
        let line = wire.line(deadline)?;
        if let Some(error) = rejection(&line) {
            return Err(error);
        }
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("STATE") || words.next() != Some("1") {
            return Err(Error::Protocol);
        }
        let mut snapshot = Snapshot {
            available_slots: number(words.next())?,
            available_memory_mib: number(words.next())?,
            completed: number(words.next())?,
            failed: number(words.next())?,
            cancelled: number(words.next())?,
            timed_out: number(words.next())?,
            applications: Vec::new(),
        };
        if words.next().is_some() {
            return Err(Error::Protocol);
        }
        loop {
            let line = wire.line(deadline)?;
            if line == "END" {
                return Ok(snapshot);
            }
            if snapshot.applications.len() >= 32 {
                return Err(Error::Protocol);
            }
            let mut w = line.split_ascii_whitespace();
            if w.next() != Some("APP") {
                return Err(Error::Protocol);
            }
            let name = w.next().filter(|s| valid_name(s)).ok_or(Error::Protocol)?;
            if snapshot.applications.iter().any(|a| a.name == name) {
                return Err(Error::Protocol);
            }
            let available_slots = number(w.next())?;
            let available_memory_mib = number(w.next())?;
            let session_active = match w.next() {
                Some("0") => false,
                Some("1") => true,
                _ => return Err(Error::Protocol),
            };
            if w.next().is_some() {
                return Err(Error::Protocol);
            }
            snapshot.applications.push(Application {
                name: name.to_owned(),
                available_slots,
                available_memory_mib,
                session_active,
            });
        }
    }

    /// Blocking upload and admission. Run on a worker, not on a UI frame.
    /// One connection owns the job; dropping it requests cancellation server-side.
    pub fn submit(&self, operation: Operation, mut file: File) -> Result<Job, Error> {
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > MAX_INPUT || file.stream_position()? != 0 {
            return Err(Error::InvalidInput);
        }
        let mut wire = self.request(operation.wire(), meta.len())?;
        let deadline = Instant::now() + REQUEST;
        let mut remaining = meta.len();
        let mut buffer = [0; 16384];
        while remaining > 0 {
            let limit = remaining.min(buffer.len() as u64) as usize;
            let n = file.read(&mut buffer[..limit])?;
            if n == 0 {
                return Err(Error::InvalidInput);
            }
            send(&mut wire.stream, &buffer[..n], deadline)?;
            remaining -= n as u64;
        }
        let line = wire.line(deadline)?;
        if let Some(error) = rejection(&line) {
            return Err(error);
        }
        let id = line
            .strip_prefix("JOB ")
            .filter(|v| identity(v))
            .ok_or(Error::Protocol)?
            .to_owned();
        Ok(Job {
            wire,
            id,
            operation,
            deadline: Instant::now() + RESULT,
        })
    }

    /// Synchronous UI entry: at most one background thread per cloned Client.
    /// Poll completion with try_recv; drop/cancel requests cancellation.
    /// This helper does not require an async runtime or execute a UI callback.
    pub fn start(&self, operation: Operation, file: File) -> Result<BackgroundJob, Error> {
        if self
            .active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(Error::Rejected(Rejection::Busy));
        }
        let active = Active(self.active.clone());
        let client = self.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (sender, receiver) = mpsc::sync_channel(2);
        std::thread::Builder::new().spawn(move || {
            let result = (|| {
                if flag.load(Ordering::Acquire) {
                    return Err(Error::Cancelled);
                }
                let mut job = client.submit(operation, file)?;
                let _ = sender.try_send(Ok(Event::Accepted(job.id.clone())));
                let mut requested = false;
                loop {
                    if flag.load(Ordering::Acquire) && !requested {
                        job.cancel()?;
                        requested = true;
                    }
                    match job.next_until((Instant::now() + IO).min(job.deadline)) {
                        Err(Error::Deadline) if Instant::now() < job.deadline => continue,
                        Ok(Event::Pending(_)) => continue,
                        result => return result,
                    }
                }
            })();
            drop(active);
            let _ = sender.send(result);
        })?;
        Ok(BackgroundJob { receiver, cancel })
    }
}

struct Active(Arc<AtomicBool>);
impl Drop for Active {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub struct BackgroundJob {
    receiver: mpsc::Receiver<Result<Event, Error>>,
    cancel: Arc<AtomicBool>,
}
impl BackgroundJob {
    pub fn try_recv(&self) -> Result<Result<Event, Error>, mpsc::TryRecvError> {
        self.receiver.try_recv()
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Drop for BackgroundJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub struct Job {
    wire: Wire,
    id: String,
    operation: Operation,
    deadline: Instant,
}
impl Job {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn cancel(&mut self) -> Result<(), Error> {
        send(&mut self.wire.stream, b"C", self.deadline)
    }
    pub fn request_status(&mut self) -> Result<(), Error> {
        send(&mut self.wire.stream, b"S", self.deadline)
    }
    pub fn next_event(&mut self) -> Result<Event, Error> {
        self.next_until(self.deadline)
    }
    fn next_until(&mut self, deadline: Instant) -> Result<Event, Error> {
        let line = self.wire.line(deadline)?;
        parse_event(&line, &self.id, self.operation)
    }
}

fn parse_event(line: &str, id: &str, operation: Operation) -> Result<Event, Error> {
    if let Some(error) = rejection(line) {
        return Err(error);
    }
    let mut w = line.split_ascii_whitespace();
    let kind = w.next().ok_or(Error::Protocol)?;
    if w.next() != Some(id) {
        return Err(Error::Protocol);
    }
    let event = match kind {
        "PENDING" => Event::Pending(id.to_owned()),
        "CANCELLED" => Event::Cancelled(id.to_owned()),
        "FAILED" => Event::Failed(id.to_owned()),
        "OK" => {
            if w.next() != Some(operation.wire()) {
                return Err(Error::Protocol);
            }
            let bytes = number(w.next())?;
            if bytes > MAX_INPUT {
                return Err(Error::Protocol);
            }
            let profile = match operation {
                Operation::Csv => {
                    let records = number(w.next())?;
                    let max_fields = number(w.next())?;
                    let delimiter = u32::try_from(number(w.next())?)
                        .ok()
                        .and_then(char::from_u32)
                        .ok_or(Error::Protocol)?;
                    if records > 100_000 || max_fields > 256 {
                        return Err(Error::Protocol);
                    }
                    Profile::Csv {
                        bytes,
                        records,
                        max_fields,
                        delimiter,
                    }
                }
                Operation::Mail => {
                    let leaf_parts = number(w.next())?;
                    let decoded_bytes = number(w.next())?;
                    let attachments = number(w.next())?;
                    let attachment_bytes = number(w.next())?;
                    if leaf_parts > 128
                        || decoded_bytes > MAX_INPUT
                        || attachments > leaf_parts
                        || attachment_bytes > decoded_bytes
                    {
                        return Err(Error::Protocol);
                    }
                    Profile::Mail {
                        bytes,
                        leaf_parts,
                        decoded_bytes,
                        attachments,
                        attachment_bytes,
                    }
                }
            };
            Event::Completed(id.to_owned(), profile)
        }
        _ => return Err(Error::Protocol),
    };
    if w.next().is_some() {
        return Err(Error::Protocol);
    }
    Ok(event)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_cross_job_wrong_type_and_extra_fields() {
        assert!(parse_event("OK other csv 8 2 2 44", "id", Operation::Csv).is_err());
        assert!(parse_event("OK id mail 8 2 2 44", "id", Operation::Csv).is_err());
        assert!(parse_event("CANCELLED id extra", "id", Operation::Csv).is_err());
        assert_eq!(
            parse_event("OK id csv 8 2 2 44", "id", Operation::Csv).unwrap(),
            Event::Completed(
                "id".into(),
                Profile::Csv {
                    bytes: 8,
                    records: 2,
                    max_fields: 2,
                    delimiter: ','
                }
            )
        );
    }
    #[test]
    fn typed_job_controls_and_terminal_cancellation() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut job = Job {
            wire: Wire {
                stream,
                partial: Vec::new(),
            },
            id: "id".into(),
            operation: Operation::Csv,
            deadline: Instant::now() + Duration::from_secs(1),
        };
        job.request_status().unwrap();
        let mut control = [0u8; 1];
        peer.read_exact(&mut control).unwrap();
        assert_eq!(control, [b'S']);
        peer.write_all(b"PENDING id\n").unwrap();
        assert_eq!(job.next_event().unwrap(), Event::Pending("id".into()));
        job.cancel().unwrap();
        peer.read_exact(&mut control).unwrap();
        assert_eq!(control, [b'C']);
        peer.write_all(b"CANCELLED id\n").unwrap();
        assert_eq!(job.next_event().unwrap(), Event::Cancelled("id".into()));
    }

    #[test]
    fn rejects_oversized_response_and_invalid_counts() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        let mut wire = Wire {
            stream,
            partial: Vec::new(),
        };
        peer.write_all(&[b'x'; MAX_LINE]).unwrap();
        assert!(matches!(
            wire.line(Instant::now() + Duration::from_secs(1)),
            Err(Error::Protocol)
        ));
        assert!(parse_event("OK id mail 8 1 8 2 0", "id", Operation::Mail).is_err());
        assert!(parse_event("OK id csv 8 100001 2 44", "id", Operation::Csv).is_err());
    }

    #[test]
    fn partial_line_survives_poll_deadline() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(5)))
            .unwrap();
        let mut wire = Wire {
            stream,
            partial: Vec::new(),
        };
        peer.write_all(b"PEND").unwrap();
        assert!(matches!(
            wire.line(Instant::now() + Duration::from_millis(10)),
            Err(Error::Deadline)
        ));
        peer.write_all(b"ING id\n").unwrap();
        assert_eq!(
            wire.line(Instant::now() + Duration::from_secs(1)).unwrap(),
            "PENDING id"
        );
    }
}
