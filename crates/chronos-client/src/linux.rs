use crate::{
    AdmissionMetrics, Application, CancelRequest, Capabilities, Error, Event, Failure, Operation,
    Profile, Rejection, Snapshot, MAX_CSV_FIELDS, MAX_CSV_RECORDS, MAX_INPUT, MAX_LINE,
    MAX_MAIL_PARTS,
};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::unix::fs::MetadataExt;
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

fn private_directory(path: &Path) -> Result<(), Error> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_dir()
        || meta.mode() & 0o077 != 0
        || meta.uid() != rustix::process::geteuid().as_raw()
    {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

fn read_small(path: &Path, limit: u64) -> Result<String, Error> {
    use rustix::fs::{open, Mode, OFlags};
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(std::io::Error::from)?;
    let file = File::from(fd);
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.mode() & 0o077 != 0
        || meta.uid() != rustix::process::geteuid().as_raw()
    {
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
    use rustix::net::{
        connect, socket_with, AddressFamily, SocketAddrUnix, SocketFlags, SocketType,
    };
    // AF_UNIX nonblocking connect fails promptly on a full accept backlog.
    // Never switch to a blocking connect as a fallback.
    let addr = SocketAddrUnix::new(directory.join("service.sock").as_path())
        .map_err(std::io::Error::from)?;
    let fd = socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
        None,
    )
    .map_err(std::io::Error::from)?;
    connect(&fd, &addr).map_err(std::io::Error::from)?;
    let stream = UnixStream::from(fd);
    stream.set_nonblocking(false)?;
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

fn send(stream: &mut UnixStream, data: &[u8], deadline: Instant) -> Result<(), Error> {
    send_cancellable(stream, data, deadline, None)
}

fn check_cancel(cancel: Option<&AtomicBool>) -> Result<(), Error> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(Error::Cancelled);
    }
    Ok(())
}

fn send_cancellable(
    stream: &mut UnixStream,
    mut data: &[u8],
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Result<(), Error> {
    while !data.is_empty() {
        check_cancel(cancel)?;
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
    fn upload_chunk(
        &mut self,
        data: &[u8],
        deadline: Instant,
        cancel: Option<&AtomicBool>,
    ) -> Result<(), Error> {
        let error = match send_cancellable(&mut self.stream, data, deadline, cancel) {
            Ok(()) => return Ok(()),
            Err(error @ Error::Io(_)) => error,
            Err(error) => return Err(error),
        };
        // The server may have rejected staging while more body bytes were
        // in flight. Only the exact pre-admission frame is definitive.
        let response_deadline = deadline.min(Instant::now() + IO);
        if self
            .line_cancellable(response_deadline, cancel)
            .as_deref()
            .ok()
            == Some("ERR storage-full")
        {
            return Err(Error::Rejected(Rejection::StorageFull));
        }
        Err(error)
    }

    fn line(&mut self, deadline: Instant) -> Result<String, Error> {
        self.line_cancellable(deadline, None)
    }

    fn line_cancellable(
        &mut self,
        deadline: Instant,
        cancel: Option<&AtomicBool>,
    ) -> Result<String, Error> {
        loop {
            check_cancel(cancel)?;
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
        "storage-full" => Rejection::StorageFull,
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
        private_directory(parent)?;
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
        private_directory(directory)?;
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

    /// Session generation, not an authentication credential or durable instance ID.
    pub fn generation(&self) -> Option<&str> {
        self.directory.file_name()?.to_str()
    }

    fn request(&self, operation: &str, size: u64) -> Result<Wire, Error> {
        let mut wire = Wire {
            stream: socket(&self.directory)?,
            partial: Vec::new(),
        };
        let header = format!("CHRONOS/2 {} {} {operation} {size}\n", self.app, self.token);
        let deadline = Instant::now() + REQUEST;
        if let Err(error) = send(&mut wire.stream, header.as_bytes(), deadline) {
            // A globally saturated service can reject before reading even the header.
            if let Some(rejected) = wire
                .line(deadline.min(Instant::now() + IO))
                .ok()
                .as_deref()
                .and_then(rejection)
            {
                return Err(rejected);
            }
            return Err(error);
        }
        Ok(wire)
    }

    pub fn capabilities(&self) -> Result<Capabilities, Error> {
        self.capabilities_and_extensions().map(|(caps, _, _)| caps)
    }

    /// Query support for the additive v2 limit-details extension.
    /// This does not change how any submission is encoded.
    pub fn supports_limit_details(&self) -> Result<bool, Error> {
        self.capabilities_and_extensions()
            .map(|(_, supported, _)| supported)
    }

    /// Query whether this authenticated application identity can inspect OOXML over v2.
    pub fn supports_ooxml(&self) -> Result<bool, Error> {
        self.capabilities_and_extensions()
            .map(|(_, _, office)| office)
    }

    fn capabilities_and_extensions(&self) -> Result<(Capabilities, bool, bool), Error> {
        let mut wire = self.request("caps", 0)?;
        let line = wire.line(Instant::now() + REQUEST)?;
        if let Some(error) = rejection(&line) {
            return Err(error);
        }
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("CAPS") || words.next() != Some("2") {
            return Err(Error::Protocol);
        }
        let mut caps = Capabilities {
            csv: false,
            mail: false,
            monitor: false,
        };
        let mut limit_details = false;
        let mut ooxml = false;
        for word in words {
            match word {
                "limit-errors" => limit_details = true,
                "csv" if !caps.csv => caps.csv = true,
                "mail" if !caps.mail => caps.mail = true,
                "ooxml" if !ooxml => ooxml = true,
                "monitor" if !caps.monitor => caps.monitor = true,
                "csv" | "mail" | "monitor" | "ooxml" => return Err(Error::Protocol),
                _ => {} // Future additive capabilities do not change v2 semantics.
            }
        }
        Ok((caps, limit_details, ooxml))
    }

    pub fn snapshot(&self) -> Result<Snapshot, Error> {
        let mut wire = self.request("monitor", 0)?;
        let deadline = Instant::now() + REQUEST;
        let line = wire.line(deadline)?;
        if let Some(error) = rejection(&line) {
            return Err(error);
        }
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("STATE") || words.next() != Some("2") {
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

    /// Optional read-only queue statistics. Older servers may reject this
    /// additive v2 request; existing snapshot framing remains unchanged.
    pub fn admission_metrics(&self) -> Result<AdmissionMetrics, Error> {
        let mut wire = self.request("admission", 0)?;
        let line = wire.line(Instant::now() + REQUEST)?;
        if let Some(error) = rejection(&line) {
            return Err(error);
        }
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("ADMISSION") || words.next() != Some("2") {
            return Err(Error::Protocol);
        }
        let metrics = AdmissionMetrics {
            waiting: number(words.next())?,
            admitted: number(words.next())?,
            rejected: number(words.next())?,
            timed_out: number(words.next())?,
            abandoned: number(words.next())?,
            peak_waiting: number(words.next())?,
            max_wait_usec: number(words.next())?,
        };
        if words.next().is_some() {
            return Err(Error::Protocol);
        }
        Ok(metrics)
    }

    /// Blocking upload and admission. Run on a worker, not on a UI frame.
    /// One connection owns the job; dropping it requests cancellation server-side.
    pub fn submit(&self, operation: Operation, file: File) -> Result<Job, Error> {
        self.submit_inner(operation, file, None, false)
    }

    /// Explicitly opt in to typed supervisor failures. Older authorities reject
    /// this operation at the header; no automatic fallback or replay occurs.
    pub fn submit_with_limit_details(
        &self,
        operation: Operation,
        file: File,
    ) -> Result<Job, Error> {
        self.submit_inner(operation, file, None, true)
    }

    fn submit_inner(
        &self,
        operation: Operation,
        mut file: File,
        cancel: Option<&AtomicBool>,
        detailed_limits: bool,
    ) -> Result<Job, Error> {
        check_cancel(cancel)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > MAX_INPUT || file.stream_position()? != 0 {
            return Err(Error::InvalidInput);
        }
        let request = match (detailed_limits, operation) {
            (true, Operation::Csv) => "csv-limits",
            (true, Operation::Mail) => "mail-limits",
            #[cfg(feature = "ooxml")]
            (true, Operation::Ooxml) => "ooxml-limits",
            (false, op) => op.wire(),
        };
        let mut wire = self.request(request, meta.len())?;
        let deadline = Instant::now() + REQUEST;
        let response = wire
            .line_cancellable(deadline, if meta.len() == 0 { None } else { cancel })
            .map_err(|error| {
                // A zero-byte request may be admitted immediately after READY.
                if meta.len() == 0 {
                    Error::OutcomeUnknown
                } else {
                    error
                }
            })?;
        if let Some(error) = rejection(&response) {
            return Err(error);
        }
        if response != "READY" {
            return Err(if meta.len() == 0 {
                Error::OutcomeUnknown
            } else {
                Error::Protocol
            });
        }
        let mut remaining = meta.len();
        let mut buffer = [0; 16384];
        while remaining > 0 {
            check_cancel(cancel)?;
            let limit = remaining.min(buffer.len() as u64) as usize;
            let n = file.read(&mut buffer[..limit])?;
            if n == 0 {
                return Err(Error::InvalidInput);
            }
            wire.upload_chunk(&buffer[..n], deadline, cancel)?;
            remaining -= n as u64;
        }
        // The full body is sent. A lost acceptance reply is now ambiguous.
        let line = wire.line(deadline).map_err(|_| Error::OutcomeUnknown)?;
        if let Some(error) = rejection(&line) {
            return Err(error);
        }
        let id = line
            .strip_prefix("JOB ")
            .filter(|v| identity(v))
            .ok_or(Error::OutcomeUnknown)?
            .to_owned();
        Ok(Job {
            wire,
            id,
            operation,
            deadline: Instant::now() + RESULT,
            finished: false,
        })
    }

    /// Synchronous UI entry: at most one background thread per cloned Client.
    /// Poll completion with try_recv; drop/cancel requests cancellation.
    /// This helper does not require an async runtime or execute a UI callback.
    pub fn start(&self, operation: Operation, file: File) -> Result<BackgroundJob, Error> {
        self.start_inner(operation, file, false)
    }

    /// Background equivalent of `submit_with_limit_details`.
    /// Probe `supports_limit_details` first if the authority may be older.
    /// A rejection or lost response never causes a fallback or replay.
    pub fn start_with_limit_details(
        &self,
        operation: Operation,
        file: File,
    ) -> Result<BackgroundJob, Error> {
        self.start_inner(operation, file, true)
    }

    fn start_inner(
        &self,
        operation: Operation,
        file: File,
        detailed_limits: bool,
    ) -> Result<BackgroundJob, Error> {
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
                let mut job = client.submit_inner(operation, file, Some(&flag), detailed_limits)?;
                let _ = sender.try_send(Ok(Event::Accepted(job.id.clone())));
                let mut requested = false;
                loop {
                    if flag.load(Ordering::Acquire) && !requested {
                        // A failed write can race a buffered successful terminal reply.
                        // Keep reading; only an observed terminal response resolves the job.
                        let _delivery = job.cancel()?;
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
    finished: bool,
}
impl Job {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn cancel(&mut self) -> Result<CancelRequest, Error> {
        if self.finished {
            return Err(Error::Finished);
        }
        let control_deadline = self.deadline.min(Instant::now() + IO);
        Ok(match send(&mut self.wire.stream, b"C", control_deadline) {
            Ok(()) => CancelRequest::Sent,
            Err(_) => CancelRequest::DeliveryUnknown,
        })
    }
    pub fn request_status(&mut self) -> Result<(), Error> {
        if self.finished {
            return Err(Error::Finished);
        }
        let control_deadline = self.deadline.min(Instant::now() + IO);
        send(&mut self.wire.stream, b"S", control_deadline)
    }
    pub fn next_event(&mut self) -> Result<Event, Error> {
        self.next_until(self.deadline)
    }
    fn next_until(&mut self, deadline: Instant) -> Result<Event, Error> {
        if self.finished {
            return Err(Error::Finished);
        }
        let result = self
            .wire
            .line(deadline)
            .and_then(|line| parse_event(&line, &self.id, self.operation));
        match result {
            Ok(event @ Event::Pending(_)) => Ok(event),
            Ok(event) => {
                self.finished = true;
                let _ = self.wire.stream.shutdown(std::net::Shutdown::Both);
                Ok(event)
            }
            Err(Error::Deadline) if Instant::now() < self.deadline => Err(Error::Deadline),
            Err(_) => {
                self.finished = true;
                let _ = self.wire.stream.shutdown(std::net::Shutdown::Both);
                Err(Error::OutcomeUnknown)
            }
        }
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
        "FAILED" => Event::Failed(
            id.to_owned(),
            match w.next().ok_or(Error::Protocol)? {
                "queue-timeout" => Failure::QueueTimeout,
                "execution" => Failure::Execution,
                "worker-cpu-budget" => Failure::WorkerCpuBudgetExceeded,
                "worker-wall-deadline" => Failure::WorkerWallDeadlineExceeded,
                "internal" => Failure::Internal,
                _ => Failure::Other,
            },
        ),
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
                    if records > MAX_CSV_RECORDS as u64 || max_fields > MAX_CSV_FIELDS as u64 {
                        return Err(Error::Protocol);
                    }
                    Profile::Csv {
                        bytes,
                        records,
                        max_fields,
                        delimiter,
                    }
                }
                #[cfg(feature = "ooxml")]
                Operation::Ooxml => {
                    let entries = number(w.next())?;
                    let uncompressed_bytes = number(w.next())?;
                    let kind =
                        crate::OfficeKind::from_wire(number(w.next())?).ok_or(Error::Protocol)?;
                    if bytes == 0
                        || entries == 0
                        || entries > crate::MAX_OOXML_ENTRIES
                        || uncompressed_bytes == 0
                        || uncompressed_bytes > crate::MAX_OOXML_EXPANDED
                    {
                        return Err(Error::Protocol);
                    }
                    Profile::Ooxml {
                        bytes,
                        entries,
                        uncompressed_bytes,
                        kind,
                    }
                }
                Operation::Mail => {
                    let leaf_parts = number(w.next())?;
                    let decoded_bytes = number(w.next())?;
                    let attachments = number(w.next())?;
                    let attachment_bytes = number(w.next())?;
                    if leaf_parts > MAX_MAIL_PARTS as u64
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
    #[test]
    fn recognizes_explicit_worker_supervisor_failures() {
        for (code, failure) in [
            ("worker-cpu-budget", Failure::WorkerCpuBudgetExceeded),
            ("worker-wall-deadline", Failure::WorkerWallDeadlineExceeded),
            ("execution", Failure::Execution),
            ("oom", Failure::Other),
        ] {
            assert_eq!(
                parse_event(&format!("FAILED id {code}"), "id", Operation::Csv).unwrap(),
                Event::Failed("id".into(), failure),
            );
        }
    }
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
            finished: false,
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
        assert!(matches!(job.cancel(), Err(Error::Finished)));
        assert!(matches!(job.next_event(), Err(Error::Finished)));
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
        assert_eq!(
            parse_event("FAILED id queue-timeout", "id", Operation::Csv).unwrap(),
            Event::Failed("id".into(), Failure::QueueTimeout)
        );
    }

    #[test]
    fn completion_wins_failed_cancel_write() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        stream.set_read_timeout(Some(IO)).unwrap();
        peer.write_all(b"OK id csv 8 2 2 44\n").unwrap();
        drop(peer);
        let mut job = Job {
            wire: Wire {
                stream,
                partial: Vec::new(),
            },
            id: "id".into(),
            operation: Operation::Csv,
            deadline: Instant::now() + Duration::from_secs(1),
            finished: false,
        };
        assert_eq!(job.cancel().unwrap(), CancelRequest::DeliveryUnknown);
        assert!(matches!(job.next_event(), Ok(Event::Completed(_, _))));
        assert!(matches!(job.request_status(), Err(Error::Finished)));
    }

    #[test]
    fn lost_terminal_response_is_not_a_retryable_rejection() {
        let (stream, peer) = UnixStream::pair().unwrap();
        drop(peer);
        let mut job = Job {
            wire: Wire {
                stream,
                partial: Vec::new(),
            },
            id: "id".into(),
            operation: Operation::Csv,
            deadline: Instant::now() + Duration::from_secs(1),
            finished: false,
        };
        assert!(matches!(job.next_event(), Err(Error::OutcomeUnknown)));
        assert!(matches!(job.next_event(), Err(Error::Finished)));
    }

    #[test]
    fn discovery_does_not_follow_symlinks_or_block_on_fifo() {
        use rustix::fs::{mkfifoat, Mode, CWD};
        use std::os::unix::fs::symlink;

        let path = std::env::temp_dir().join(format!("chronos-client-fifo-{}", std::process::id()));
        mkfifoat(CWD, &path, Mode::RUSR | Mode::WUSR).unwrap();
        let result = read_small(&path, 64);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(result, Err(Error::InvalidInput)));
        symlink("/dev/null", &path).unwrap();
        let result = read_small(&path, 64);
        std::fs::remove_file(&path).unwrap();
        assert!(result.is_err());
    }

    #[test]
    fn cancelled_transfer_writes_no_more_bytes() {
        let (mut stream, mut peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(true).unwrap();
        let cancelled = AtomicBool::new(true);
        assert!(matches!(
            send_cancellable(
                &mut stream,
                b"document",
                Instant::now() + Duration::from_secs(1),
                Some(&cancelled),
            ),
            Err(Error::Cancelled)
        ));
        assert_eq!(
            peer.read(&mut [0]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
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

#[cfg(test)]
mod storage_rejection_tests {
    #[test]
    fn upload_write_failure_preserves_explicit_storage_rejection_only() {
        use super::*;
        use std::net::Shutdown;
        for explicit in [true, false] {
            let (stream, mut peer) = UnixStream::pair().unwrap();
            stream.set_read_timeout(Some(IO)).unwrap();
            if explicit {
                peer.write_all(b"ERR storage-full\n").unwrap();
            }
            peer.shutdown(Shutdown::Read).unwrap();
            drop(peer);
            let mut wire = Wire {
                stream,
                partial: Vec::new(),
            };
            let result =
                wire.upload_chunk(b"document", Instant::now() + Duration::from_secs(1), None);
            if explicit {
                assert!(matches!(
                    result,
                    Err(Error::Rejected(Rejection::StorageFull))
                ));
            } else {
                assert!(matches!(result, Err(Error::Io(_))));
            }
        }
    }

    #[test]
    fn storage_full_is_definitive_pre_admission_rejection() {
        assert!(matches!(
            super::rejection("ERR storage-full"),
            Some(super::Error::Rejected(super::Rejection::StorageFull))
        ));
    }
}

#[cfg(all(test, feature = "ooxml"))]
mod ooxml_contract_tests {
    use super::*;

    #[test]
    fn accepts_only_bounded_typed_office_results_for_office_jobs() {
        assert!(matches!(
            parse_event("OK id ooxml 200 2 300 1", "id", Operation::Ooxml),
            Ok(Event::Completed(
                _,
                Profile::Ooxml {
                    kind: crate::OfficeKind::Docx,
                    ..
                }
            ))
        ));
        for frame in [
            "OK other ooxml 200 2 300 1",
            "OK id ooxml 200 2 300 4",
            "OK id ooxml 200 257 300 1",
            "OK id ooxml 200 2 16777217 1",
            "OK id csv 8 2 2 44",
        ] {
            assert!(matches!(
                parse_event(frame, "id", Operation::Ooxml),
                Err(Error::Protocol)
            ));
        }
    }
}
