//! A bounded Linux local service for trusted same-user Craft clients.
//! Credentials scope application quotas; they are not isolation from the OS user.
use crate::MAX_BYTES;
use crate::host::{CraftHost, Operation, Profile};
use chronos_core::{Governor, WorkspaceLimits, WorkspaceRuntime};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

const MAX_SESSIONS: usize = 8;
const MAX_HEADER: usize = chronos_client::MAX_LINE;
const MAX_CONTROLS: usize = 64;
const IO_TIMEOUT: Duration = Duration::from_millis(100);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(10);
const SESSION_TIMEOUT: Duration = Duration::from_secs(90);

struct Client {
    secret: String,
    host: CraftHost,
    csv: bool,
    mail: bool,
    ooxml: bool,
    monitor: bool,
    active: AtomicBool,
}

struct SessionLease<'a>(&'a AtomicBool);
impl Drop for SessionLease<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct Discovery {
    path: PathBuf,
    _lock: File,
}
impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub struct LocalService {
    listener: Option<UnixListener>,
    directory: tempfile::TempDir,
    clients: Arc<HashMap<String, Client>>,
    governor: Governor,
    authority: WorkspaceRuntime,
    runtime: Handle,
    uid: u32,
    _discovery: Discovery,
}

// POLLHUP represents full peer shutdown on the local Unix stream. A
// write-half-close keeps the peer able to receive and is not abandonment.
fn peer_hung_up(stream: &UnixStream) -> io::Result<bool> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let mut fds = [PollFd::new(stream, PollFlags::empty())];
    let zero = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    poll(&mut fds, Some(&zero)).map_err(io::Error::from)?;
    Ok(fds[0].revents().contains(PollFlags::HUP))
}

// The result remains in the existing one-place channel. eventfd carries only
// a readiness bit; the session remains the sole writer of terminal frames.
struct CompletionSignal(Arc<rustix::fd::OwnedFd>);

impl Drop for CompletionSignal {
    fn drop(&mut self) {
        // A cancelled/panicking publisher must also wake the session so it
        // can observe channel disconnection. No result is inferred from wake.
        while matches!(
            rustix::io::write(&self.0, &1u64.to_ne_bytes()),
            Err(rustix::io::Errno::INTR)
        ) {}
        // No retry loop on WouldBlock or other errors. The bounded poll
        // timeout still observes completion, shutdown and deadline.
    }
}

struct CompletionPublisher<T> {
    // Fields drop in declaration order, including an aborted future that
    // never started. Disconnect the channel before the drop signal.
    sender: std::sync::mpsc::SyncSender<T>,
    _notification: Option<CompletionSignal>,
}

impl<T> CompletionPublisher<T> {
    fn publish(self, result: T) {
        let _ = self.sender.send(result);
    }
}

fn completion_notification_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var_os("CHRONOS_CRAFT_COMPLETION_NOTIFY").as_deref()
            == Some(std::ffi::OsStr::new("1"))
    })
}

fn completion_descriptor() -> io::Result<Arc<rustix::fd::OwnedFd>> {
    use rustix::event::{EventfdFlags, eventfd};
    eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)
        .map(Arc::new)
        .map_err(io::Error::from)
}

fn wait_for_session_event(
    stream: &UnixStream,
    completion: &rustix::fd::OwnedFd,
    peer_write_closed: bool,
) -> io::Result<bool> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    // Keep full-hangup observation after a harmless client write half-close,
    // but don't spin on the permanent readable EOF of that half-close.
    let control = if peer_write_closed {
        PollFlags::empty()
    } else {
        PollFlags::IN
    };
    let mut fds = [
        PollFd::new(stream, control),
        PollFd::new(completion, PollFlags::IN),
    ];
    let timeout = Timespec {
        tv_sec: IO_TIMEOUT.as_secs() as _,
        tv_nsec: IO_TIMEOUT.subsec_nanos() as _,
    };
    match poll(&mut fds, Some(&timeout)) {
        Ok(_) => Ok(!fds[0].revents().is_empty()),
        Err(rustix::io::Errno::INTR) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn other(message: &str) -> io::Error {
    io::Error::other(message.to_owned())
}

// Use Tokio's safe SO_PEERCRED wrapper. Registration is synchronous and
// the socket is returned to blocking mode before the session reads from it.
fn checked_peer(stream: UnixStream, runtime: &Handle) -> io::Result<(UnixStream, u32)> {
    stream.set_nonblocking(true)?;
    let _entered = runtime.enter();
    let stream = tokio::net::UnixStream::from_std(stream)?;
    let uid = stream.peer_cred()?.uid();
    let stream = stream.into_std()?;
    stream.set_nonblocking(false)?;
    Ok((stream, uid))
}

fn effective_uid(runtime: &Handle) -> io::Result<u32> {
    let (local, _peer) = UnixStream::pair()?;
    let (_, uid) = checked_peer(local, runtime)?;
    Ok(uid)
}

fn private_parent(parent: &Path, uid: u32) -> io::Result<PathBuf> {
    let meta = std::fs::symlink_metadata(parent)?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(other("runtime parent must be an owned private directory"));
    }
    parent.canonicalize()
}

// Only retire the previous session named in our private discovery record.
// Never follow arbitrary paths supplied by a client or scan unrelated files.
fn retire_discovery(parent: &Path, path: &Path) -> io::Result<()> {
    let old = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !old.metadata()?.is_file() {
        return Err(other("invalid discovery record"));
    }
    let mut record = String::new();
    old.take(128).read_to_string(&mut record)?;
    let name = record.trim_end_matches('\n');
    let valid = name.strip_prefix("chronos-").is_some_and(|suffix| {
        suffix.len() == 6 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    if !valid {
        return Err(other("invalid previous session name"));
    }
    let session = parent.join(name);
    match std::fs::symlink_metadata(&session) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(session)?,
        Ok(_) => return Err(other("invalid prior session directory")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    std::fs::remove_file(path)
}

fn application_policy(spec: &str) -> io::Result<(&str, bool, bool, bool, bool)> {
    let (name, scope) = spec.split_once(':').unwrap_or((spec, "csv,mail"));
    match scope {
        "csv" => Ok((name, true, false, false, false)),
        "mail" => Ok((name, false, true, false, false)),
        "csv,mail" | "mail,csv" => Ok((name, true, true, false, false)),
        "ooxml" => Ok((name, false, false, true, false)),
        "monitor" => Ok((name, false, false, false, true)),
        _ => Err(other("invalid application operation scope")),
    }
}

impl LocalService {
    /// The launcher supplies trusted app names and a trusted installed worker.
    /// The socket and credentials live in a new private directory.
    pub fn bind(
        runtime: Handle,
        parent: &Path,
        worker: &Path,
        cgroup_parent: &Path,
        applications: &[String],
    ) -> io::Result<Self> {
        if applications.is_empty() || applications.len() > 32 {
            return Err(other("invalid application count"));
        }
        let uid = effective_uid(&runtime)?;
        let parent = private_parent(parent, uid)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(parent.join("authority.lock"))?;
        let meta = lock.metadata()?;
        if !meta.is_file() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
            return Err(other("invalid authority lock"));
        }
        lock.try_lock()
            .map_err(|_| other("authority already running"))?;
        let discovery_path = parent.join("current");
        crate::cgroup::recover_empty_groups(cgroup_parent)?;
        retire_discovery(&parent, &discovery_path)?;
        let discovery = Discovery {
            path: discovery_path,
            _lock: lock,
        };
        crate::isolated::verify_sandbox(worker, cgroup_parent)
            .map_err(|_| other("sandbox startup probe failed"))?;
        let directory = tempfile::Builder::new()
            .prefix("chronos-")
            .rand_bytes(6)
            .tempdir_in(&parent)?;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        let governor = Governor::default();
        let authority = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default())
            .map_err(|_| other("workspace unavailable"))?;
        let mut clients = HashMap::new();
        for spec in applications {
            let (name, csv, mail, ooxml, monitor) = application_policy(spec)?;
            if clients.contains_key(name) {
                return Err(other("duplicate application"));
            }
            let host = CraftHost::sandboxed(
                runtime.clone(),
                &authority,
                name,
                WorkspaceLimits {
                    max_outstanding: 1,
                    memory_budget_mb: if ooxml { 320 } else { 200 },
                },
                worker,
                cgroup_parent,
            )
            .map_err(|_| other("invalid application or sandbox unavailable"))?;
            let mut bytes = [0u8; 32];
            File::open("/dev/urandom")?.read_exact(&mut bytes)?;
            let secret = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
            let mut credential = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(directory.path().join(format!("{name}.token")))?;
            credential.write_all(secret.as_bytes())?;
            clients.insert(
                name.to_owned(),
                Client {
                    secret,
                    host,
                    csv,
                    mail,
                    ooxml,
                    monitor,
                    active: AtomicBool::new(false),
                },
            );
        }
        let socket = directory.path().join("service.sock");
        let listener = UnixListener::bind(&socket)?;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        // Publish discovery only after all credentials and the socket exist.
        let mut current = tempfile::NamedTempFile::new_in(&parent)?;
        let name = directory
            .path()
            .file_name()
            .ok_or_else(|| other("missing session directory"))?;
        current.write_all(name.as_encoded_bytes())?;
        current.write_all(b"\n")?;
        current.persist(&discovery.path)?;
        Ok(Self {
            listener: Some(listener),
            directory,
            clients: Arc::new(clients),
            governor,
            authority,
            runtime,
            uid,
            _discovery: discovery,
        })
    }

    pub fn directory(&self) -> &Path {
        self.directory.path()
    }

    /// The caller must drive the supplied Tokio runtime while serving.
    pub fn serve(&mut self, stop: CancellationToken) -> io::Result<()> {
        let listener = self
            .listener
            .take()
            .ok_or_else(|| other("authority listener already closed"))?;
        if completion_notification_enabled() {
            eprintln!("CHRONOS_NOTIFY_MODE eventfd");
        }
        let mut sessions: Vec<thread::JoinHandle<()>> = Vec::new();
        let result = loop {
            sessions.retain(|session| !session.is_finished());
            if stop.is_cancelled() {
                break Ok(());
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if sessions.len() >= MAX_SESSIONS {
                        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                        let _ = stream.write_all(b"ERR busy\n");
                        continue;
                    }
                    let uid = self.uid;
                    let clients = self.clients.clone();
                    let runtime = self.runtime.clone();
                    let governor = self.governor.clone();
                    let authority = self.authority.clone();
                    let stop = stop.clone();
                    match thread::Builder::new().spawn(move || {
                        let _ = session(
                            stream,
                            &clients,
                            &runtime,
                            &stop,
                            uid,
                            (&governor, &authority),
                        );
                    }) {
                        Ok(handle) => sessions.push(handle),
                        Err(error) => break Err(error),
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => break Err(error),
            }
        };
        // Stop accepting new connections immediately; the singleton remains
        // owned by the service until its separately owned runtime has drained.
        drop(listener);
        stop.cancel();
        self.governor.begin_shutdown();
        for session in sessions {
            let _ = session.join();
        }
        self.drain(Duration::from_secs(15))?;
        result
    }

    fn drain(&self, timeout: Duration) -> io::Result<()> {
        if !self.runtime.block_on(self.governor.shutdown(timeout)) {
            return Err(other("service drain incomplete"));
        }
        Ok(())
    }
}

fn retry(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

fn read_until(
    stream: &mut UnixStream,
    buffer: &mut [u8],
    deadline: Instant,
    stop: &CancellationToken,
) -> io::Result<usize> {
    loop {
        if stop.is_cancelled() || Instant::now() >= deadline {
            return Err(other("request deadline"));
        }
        match stream.read(buffer) {
            Err(error) if retry(&error) => continue,
            result => return result,
        }
    }
}

fn header(
    stream: &mut UnixStream,
    deadline: Instant,
    stop: &CancellationToken,
) -> io::Result<String> {
    let mut bytes = Vec::new();
    while bytes.len() < MAX_HEADER {
        let mut byte = [0];
        if read_until(stream, &mut byte, deadline, stop)? == 0 {
            return Err(other("incomplete header"));
        }
        if byte[0] == b'\n' {
            return String::from_utf8(bytes).map_err(|_| other("invalid header"));
        }
        bytes.push(byte[0]);
    }
    Err(other("oversized header"))
}

fn matches_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |difference, (x, y)| difference | (x ^ y))
            == 0
}

fn session(
    stream: UnixStream,
    clients: &HashMap<String, Client>,
    runtime: &Handle,
    stop: &CancellationToken,
    uid: u32,
    control: (&Governor, &WorkspaceRuntime),
) -> io::Result<()> {
    let trace =
        std::env::var_os("CHRONOS_CRAFT_PHASE_TRACE").as_deref() == Some(std::ffi::OsStr::new("1"));
    let authentication_started = trace.then(Instant::now);
    let (mut stream, peer) = checked_peer(stream, runtime)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    if peer != uid {
        return stream.write_all(b"ERR auth\n");
    }
    let deadline = Instant::now() + UPLOAD_TIMEOUT;
    let line = match header(&mut stream, deadline, stop) {
        Ok(line) => line,
        Err(_) => return stream.write_all(b"ERR header\n"),
    };
    let words: Vec<_> = line.split_ascii_whitespace().collect();
    if words.len() != 5 || !matches!(words[0], "CHRONOS/1" | "CHRONOS/2") {
        return stream.write_all(b"ERR protocol\n");
    }
    let version = if words[0] == "CHRONOS/2" { 2 } else { 1 };
    let Some(client) = clients.get(words[1]) else {
        return stream.write_all(b"ERR auth\n");
    };
    if !matches_secret(words[2], &client.secret) {
        return stream.write_all(b"ERR auth\n");
    }
    if words[3] == "caps" && words[4] == "0" {
        return writeln!(
            stream,
            "CAPS {version}{}{}{}{}{}",
            if client.csv { " csv" } else { "" },
            if client.mail { " mail" } else { "" },
            if version == 2 && client.ooxml {
                " ooxml"
            } else {
                ""
            },
            if client.monitor { " monitor" } else { "" },
            if version == 2 && (client.csv || client.mail || client.ooxml) {
                " limit-errors"
            } else {
                ""
            },
        );
    }
    if version == 2 && words[3] == "admission" && words[4] == "0" && client.monitor {
        let stats = control.1.admission_snapshot();
        return writeln!(
            stream,
            "ADMISSION 2 {} {} {} {} {} {} {}",
            stats.waiting,
            stats.admitted,
            stats.rejected,
            stats.timed_out,
            stats.abandoned,
            stats.peak_waiting,
            stats.max_wait_usec,
        );
    }
    if words[3] == "monitor" && words[4] == "0" && client.monitor {
        let snapshot = runtime.block_on(control.0.snapshot());
        let capacity = control.1.capacity();
        writeln!(
            stream,
            "STATE {version} {} {} {} {} {} {}",
            capacity.available_slots,
            capacity.available_memory_mb,
            snapshot.total_completed,
            snapshot.total_failed,
            snapshot.total_cancelled,
            snapshot.total_timed_out,
        )?;
        let mut apps: Vec<_> = clients.iter().filter(|(_, app)| !app.monitor).collect();
        apps.sort_unstable_by_key(|(name, _)| *name);
        for (name, app) in apps {
            let capacity = app.host.capacity();
            writeln!(
                stream,
                "APP {} {} {} {}",
                name,
                capacity.available_slots,
                capacity.available_memory_mb,
                u8::from(app.active.load(Ordering::Acquire)),
            )?;
        }
        return stream.write_all(b"END\n");
    }
    let detailed_limits =
        version == 2 && matches!(words[3], "csv-limits" | "mail-limits" | "ooxml-limits");
    let operation = match words[3] {
        "csv-limits" if detailed_limits && client.csv => Operation::ProfileCsv,
        "mail-limits" if detailed_limits && client.mail => Operation::ProfileMail,
        "csv" if client.csv => Operation::ProfileCsv,
        "mail" if client.mail => Operation::ProfileMail,
        "ooxml-limits" if detailed_limits && client.ooxml => Operation::ProfileOoxml,
        "ooxml" if version == 2 && client.ooxml => Operation::ProfileOoxml,
        _ => return stream.write_all(b"ERR operation\n"),
    };
    if !words[4].bytes().all(|b| b.is_ascii_digit()) {
        return stream.write_all(b"ERR size\n");
    }
    let Ok(mut remaining) = words[4].parse::<usize>() else {
        return stream.write_all(b"ERR size\n");
    };
    if remaining > MAX_BYTES {
        return stream.write_all(b"ERR size\n");
    }
    if client
        .active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return stream.write_all(b"ERR application-busy\n");
    }
    let lease = SessionLease(&client.active);
    // Opt-in only: sanitized, successful-workload traces to local stderr.
    let staging_started = trace.then(Instant::now);
    let mut file = match tempfile::tempfile() {
        Ok(file) => file,
        Err(error) if version == 2 && error.raw_os_error() == Some(libc::ENOSPC) => {
            return stream.write_all(b"ERR storage-full\n");
        }
        Err(error) => return Err(error),
    };
    // V2 explicitly accepts the header before the client sends any bytes.
    // Allocate the experimental descriptor before upload/admission. If the
    // host cannot allocate it, reject this request before any job exists.
    let completion = if completion_notification_enabled() {
        match completion_descriptor() {
            Ok(fd) => Some(fd),
            Err(_) => return stream.write_all(b"ERR busy\n"),
        }
    } else {
        None
    };
    // V1 clients continue to send the body immediately, without this reply.
    if version == 2 {
        stream.write_all(b"READY\n")?;
    }
    let mut buffer = [0u8; 16384];
    while remaining != 0 {
        let limit = remaining.min(buffer.len());
        let count = match read_until(&mut stream, &mut buffer[..limit], deadline, stop) {
            Ok(count) if count != 0 => count,
            _ => {
                drop(lease);
                return stream.write_all(b"ERR upload\n");
            }
        };
        if let Err(error) = file.write_all(&buffer[..count]) {
            if version == 2 && error.raw_os_error() == Some(libc::ENOSPC) {
                return stream.write_all(b"ERR storage-full\n");
            }
            return Err(error);
        }
        remaining -= count;
    }
    file.rewind()?;
    if stop.is_cancelled() {
        return stream.write_all(b"ERR shutdown\n");
    }
    let admission_started = trace.then(Instant::now);
    // At most two seconds in the workspace FIFO, before job registration.
    // The existing per-session lease bounds staged inputs while waiting.
    let admitted = runtime.block_on(async {
        let disconnected = async {
            loop {
                if peer_hung_up(&stream)? {
                    return Ok::<(), io::Error>(());
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            biased;
            result = disconnected => result.map(|()| None),
            result = client.host.submit_fair(operation, file, Duration::from_secs(2), stop) => {
                Ok(Some(result))
            },
        }
    })?;
    // Dropping the admission future removes its FIFO waiter synchronously.
    // This does not resolve a close the server has not observed yet.
    let Some(admitted) = admitted else {
        return Ok(());
    };
    let job = match admitted {
        Ok(job) => job,
        Err(chronos_core::ChronosError::Cancelled) => return stream.write_all(b"ERR shutdown\n"),
        Err(_) => return stream.write_all(b"ERR admission\n"),
    };
    let id = job.id();
    let cancel = job.cancellation_token();
    // Cancel on any early return, including disconnected or slow clients.
    let _cancel_on_drop = cancel.clone().drop_guard();
    let admitted_at = trace.then(Instant::now);
    stream.write_all(format!("JOB {id}\n").as_bytes())?;
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    let publisher = CompletionPublisher {
        sender: send,
        _notification: completion.clone().map(CompletionSignal),
    };
    runtime.spawn(async move {
        let result = job.wait().await;
        publisher.publish((result, trace.then(Instant::now)));
    });
    let deadline = Instant::now() + SESSION_TIMEOUT;
    let mut controls = 0;
    let mut peer_write_closed = false;
    let mut control_ready = false;
    loop {
        if stop.is_cancelled() || Instant::now() >= deadline {
            return stream.write_all(b"ERR deadline\n");
        }
        match receive.try_recv() {
            Ok((Ok(result), published_at)) => {
                let noticed_at = trace.then(Instant::now);
                let output = match result.profile {
                    Profile::Csv(p) => format!(
                        "OK {id} csv {} {} {} {}\n",
                        p.bytes, p.records, p.max_fields, p.delimiter as u32
                    ),
                    Profile::Ooxml(p) => format!(
                        "OK {id} ooxml {} {} {} {}\n",
                        p.input_bytes,
                        p.entries,
                        p.uncompressed_bytes,
                        p.kind.wire()
                    ),
                    Profile::Mail(p) => format!(
                        "OK {id} mail {} {} {} {} {}\n",
                        p.input_bytes,
                        p.leaf_parts,
                        p.decoded_bytes,
                        p.attachment_candidates,
                        p.attachment_bytes
                    ),
                };
                drop(lease);
                let written = stream.write_all(output.as_bytes());
                if let (
                    true,
                    Some(authentication),
                    Some(staging),
                    Some(admission),
                    Some(admitted),
                    Some(published),
                    Some(noticed),
                ) = (
                    written.is_ok(),
                    authentication_started,
                    staging_started,
                    admission_started,
                    admitted_at,
                    published_at,
                    noticed_at,
                ) {
                    let terminal = Instant::now();
                    let mut stderr = io::stderr().lock();
                    let _ = writeln!(
                        stderr,
                        "CHRONOS_PHASE_US {} {} {} {} {} {} {}",
                        words[3],
                        (staging - authentication).as_micros(),
                        (admission - staging).as_micros(),
                        (admitted - admission).as_micros(),
                        (published - admitted).as_micros(),
                        (noticed - published).as_micros(),
                        (terminal - noticed).as_micros(),
                    );
                }
                return written;
            }
            Ok((Err(chronos_core::ChronosError::Cancelled), _)) => {
                drop(lease);
                return stream.write_all(format!("CANCELLED {id}\n").as_bytes());
            }
            Ok((Err(error), _)) => {
                drop(lease);
                if version == 1 {
                    return writeln!(stream, "FAILED {id}");
                }
                let code = match error {
                    chronos_core::ChronosError::QueueTimeout { .. } => "queue-timeout",
                    chronos_core::ChronosError::WorkerCpuBudgetExceeded if detailed_limits => {
                        "worker-cpu-budget"
                    }
                    chronos_core::ChronosError::WorkerWallDeadlineExceeded if detailed_limits => {
                        "worker-wall-deadline"
                    }
                    chronos_core::ChronosError::WorkerCpuBudgetExceeded
                    | chronos_core::ChronosError::WorkerWallDeadlineExceeded
                    | chronos_core::ChronosError::WorkloadFailed(_) => "execution",
                    _ => "internal",
                };
                return writeln!(stream, "FAILED {id} {code}");
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                drop(lease);
                if version == 1 {
                    return writeln!(stream, "FAILED {id}");
                }
                return stream.write_all(b"ERR outcome-unknown\n");
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        if let Some(completion) = &completion {
            if !control_ready {
                control_ready = wait_for_session_event(&stream, completion, peer_write_closed)?;
                // Recheck the result before acting on socket readiness. If
                // both arrived together a published terminal wins.
                continue;
            }
            control_ready = false;
        }
        if peer_write_closed {
            if peer_hung_up(&stream)? {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        let mut command = [0u8];
        match stream.read(&mut command) {
            Ok(0) if peer_hung_up(&stream)? => return Ok(()),
            Ok(0) => peer_write_closed = true,
            Ok(_) if controls >= MAX_CONTROLS => return stream.write_all(b"ERR control-limit\n"),
            Ok(_) if command[0] == b'C' => {
                controls += 1;
                cancel.cancel();
            }
            Ok(_) if command[0] == b'S' => {
                controls += 1;
                stream.write_all(format!("PENDING {id}\n").as_bytes())?;
            }
            Ok(_) => return stream.write_all(b"ERR control\n"),
            Err(error) if retry(&error) => {}
            Err(error) => return Err(error),
        }
    }
}

/// Connect a trusted local client. A dedicated connection owns one job.
pub fn connect(directory: &Path) -> io::Result<UnixStream> {
    let socket: PathBuf = directory.join("service.sock");
    UnixStream::connect(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification_fixture<T>() -> (
        Arc<rustix::fd::OwnedFd>,
        CompletionPublisher<T>,
        std::sync::mpsc::Receiver<T>,
    ) {
        let fd = completion_descriptor().unwrap();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let publisher = CompletionPublisher {
            sender,
            _notification: Some(CompletionSignal(fd.clone())),
        };
        (fd, publisher, receiver)
    }

    #[test]
    fn completion_published_before_poll_stays_ready_alongside_control() {
        let (mut service, mut client) = UnixStream::pair().unwrap();
        let (fd, publisher, result) = notification_fixture();
        publisher.publish(7);
        client.write_all(b"C").unwrap();
        assert!(wait_for_session_event(&service, &fd, false).unwrap());
        // The session checks the result before reading a ready control byte.
        assert_eq!(result.try_recv().unwrap(), 7);
        let mut command = [0u8; 1];
        service.read_exact(&mut command).unwrap();
        assert_eq!(command, *b"C");
        assert!(matches!(
            result.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn blocked_session_wakes_and_capability_to_read_survives_write_half_close() {
        let (mut service, mut client) = UnixStream::pair().unwrap();
        let (fd, publisher, result) = notification_fixture::<u8>();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        assert!(!peer_hung_up(&service).unwrap());
        let barrier = std::sync::Barrier::new(2);
        thread::scope(|scope| {
            scope.spawn(|| {
                barrier.wait();
                thread::sleep(Duration::from_millis(5));
                publisher.publish(7);
            });
            barrier.wait();
            assert!(!wait_for_session_event(&service, &fd, true).unwrap());
            assert_eq!(result.try_recv().unwrap(), 7);
        });
        service.write_all(b"T").unwrap();
        let mut reply = [0u8; 1];
        client.read_exact(&mut reply).unwrap();
        assert_eq!(reply, *b"T");
        drop(client);
        assert!(wait_for_session_event(&service, &fd, true).unwrap());
        assert!(peer_hung_up(&service).unwrap());
    }

    #[test]
    fn publisher_drop_wakes_without_inventing_a_terminal_result() {
        let (service, _client) = UnixStream::pair().unwrap();
        let (fd, publisher, result) = notification_fixture::<u8>();
        drop(publisher);
        assert!(!wait_for_session_event(&service, &fd, false).unwrap());
        assert!(matches!(
            result.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    #[ignore = "requires a runner permitting Unix pathname socket bind"]
    fn stopping_listener_keeps_discovery_lock_until_authority_drop() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let parent = tempfile::tempdir().unwrap();
        let directory = tempfile::tempdir_in(parent.path()).unwrap();
        let socket = directory.path().join("service.sock");
        let current = parent.path().join("current");
        std::fs::write(&current, b"test").unwrap();
        let lock_path = parent.path().join("authority.lock");
        let lock = File::create(&lock_path).unwrap();
        lock.try_lock().unwrap();
        let contender = OpenOptions::new().write(true).open(lock_path).unwrap();
        let governor = Governor::default();
        let mut service = LocalService {
            listener: Some(UnixListener::bind(&socket).unwrap()),
            directory,
            clients: Arc::new(HashMap::new()),
            authority: WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default()).unwrap(),
            governor,
            runtime: runtime.handle().clone(),
            uid: effective_uid(runtime.handle()).unwrap(),
            _discovery: Discovery {
                path: current.clone(),
                _lock: lock,
            },
        };
        let stop = CancellationToken::new();
        stop.cancel();
        service.serve(stop).unwrap();
        assert!(UnixStream::connect(socket).is_err());
        assert!(contender.try_lock().is_err());
        assert!(current.exists());
        drop(runtime);
        drop(service);
        assert!(!current.exists());
        contender.try_lock().unwrap();
    }

    // Invoked by the lifecycle test in a separate process, never in production.
    #[test]
    #[ignore = "subprocess fixture for the cross-process lifecycle test"]
    fn lifecycle_lock_probe() {
        let lock_path = std::env::var_os("CHRONOS_LIFECYCLE_LOCK_PROBE").unwrap();
        let lock = OpenOptions::new().write(true).open(lock_path).unwrap();
        let mode = std::env::var("CHRONOS_LIFECYCLE_LOCK_EXPECTED").unwrap();
        match mode.as_str() {
            "held" => assert!(matches!(
                lock.try_lock(),
                Err(std::fs::TryLockError::WouldBlock)
            )),
            "released" => lock.try_lock().unwrap(),
            _ => panic!("unknown lock fixture mode"),
        }
    }

    fn check_lock_in_child(lock_path: &Path, mode: &str) {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "service::tests::lifecycle_lock_probe",
            ])
            .env("CHRONOS_LIFECYCLE_LOCK_PROBE", lock_path)
            .env("CHRONOS_LIFECYCLE_LOCK_EXPECTED", mode)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && stdout.contains("1 passed"),
            "lock probe {mode}: {stdout} {}",
            String::from_utf8_lossy(&child.stderr)
        );
    }

    #[test]
    fn incomplete_drain_keeps_singleton_while_runtime_owns_worker() {
        let parent = tempfile::tempdir().unwrap();
        let lock_path = parent.path().join("authority.lock");
        let current = parent.path().join("current");
        std::fs::write(&current, b"test").unwrap();
        let lock = File::create(&lock_path).unwrap();
        lock.try_lock().unwrap();
        let directory = tempfile::tempdir_in(parent.path()).unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (drain_tx, drain_rx) = std::sync::mpsc::channel();
        let (incomplete_tx, incomplete_rx) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            let governor = Governor::default();
            let service = LocalService {
                listener: None,
                directory,
                clients: Arc::new(HashMap::new()),
                authority: WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default())
                    .unwrap(),
                governor,
                runtime: runtime.handle().clone(),
                uid: 0,
                _discovery: Discovery {
                    path: current,
                    _lock: lock,
                },
            };
            let job = {
                let _entered = runtime.enter();
                service
                    .authority
                    .submit_blocking(chronos_core::WorkspaceOperation::Indexing, 1, move |_| {
                        started_tx.send(()).unwrap();
                        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                        Ok(())
                    })
                    .unwrap()
            };
            drain_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(
                service
                    .drain(Duration::from_millis(10))
                    .unwrap_err()
                    .to_string(),
                "service drain incomplete"
            );
            incomplete_tx.send(()).unwrap();
            drop(runtime);
            drop(job);
            drop(service);
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        drain_tx.send(()).unwrap();
        incomplete_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        check_lock_in_child(&lock_path, "held");
        release_tx.send(()).unwrap();
        worker.join().unwrap();
        assert!(!parent.path().join("current").exists());
        check_lock_in_child(&lock_path, "released");
    }

    #[test]
    fn peer_credentials_use_safe_runtime_boundary() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let uid = effective_uid(runtime.handle()).unwrap();
        let (local, mut peer) = UnixStream::pair().unwrap();
        let (mut local, observed) = checked_peer(local, runtime.handle()).unwrap();
        assert_eq!(observed, uid);
        peer.write_all(b"x").unwrap();
        let mut data = [0];
        local.read_exact(&mut data).unwrap();
        assert_eq!(data, [b'x']);
    }

    #[test]
    fn discovery_recovery_rejects_path_escape() {
        let parent = tempfile::tempdir().unwrap();
        let record = parent.path().join("current");
        std::fs::write(&record, "../outside\n").unwrap();
        assert!(retire_discovery(parent.path(), &record).is_err());
        assert!(record.exists());
        let session = parent.path().join("chronos-abc123");
        std::fs::create_dir(&session).unwrap();
        std::fs::write(session.join("token"), "fixture").unwrap();
        std::fs::write(&record, "chronos-abc123\n").unwrap();
        retire_discovery(parent.path(), &record).unwrap();
        assert!(!session.exists());
        assert!(!record.exists());
    }

    #[test]
    fn header_deadline_bounds_slow_peer() {
        let (mut reader, _writer) = UnixStream::pair().unwrap();
        reader
            .set_read_timeout(Some(Duration::from_millis(10)))
            .unwrap();
        let result = header(
            &mut reader,
            Instant::now() + Duration::from_millis(25),
            &CancellationToken::new(),
        );
        assert!(result.is_err());
    }

    #[test]
    fn app_operation_scope_is_explicit() {
        assert_eq!(
            application_policy("gridcraft:csv").unwrap(),
            ("gridcraft", true, false, false, false)
        );
        assert!(application_policy("gridcraft:exec").is_err());
    }
}
