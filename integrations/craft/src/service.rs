//! A bounded Linux local service for trusted same-user Craft clients.
//! Credentials scope application quotas; they are not isolation from the OS user.
use crate::MAX_BYTES;
use crate::host::{CraftHost, Operation, Profile};
use chronos_core::{Governor, WorkspaceLimits, WorkspaceRuntime};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

const MAX_SESSIONS: usize = 8;
const MAX_HEADER: usize = 256;
const MAX_CONTROLS: usize = 64;
const IO_TIMEOUT: Duration = Duration::from_millis(100);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(10);
const SESSION_TIMEOUT: Duration = Duration::from_secs(90);

struct Client {
    secret: String,
    host: CraftHost,
    csv: bool,
    mail: bool,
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
    listener: UnixListener,
    directory: tempfile::TempDir,
    clients: Arc<HashMap<String, Client>>,
    governor: Governor,
    runtime: Handle,
    uid: u32,
    _discovery: Discovery,
}

fn other(message: &str) -> io::Error {
    io::Error::other(message.to_owned())
}

fn effective_uid() -> u32 {
    // SAFETY: geteuid takes no arguments and has no memory preconditions.
    unsafe { libc::geteuid() }
}

fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: stream keeps the fd live; cred and size are initialized,
    // writable objects of the exact sizes required by SO_PEERCRED.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut size,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    if size as usize != std::mem::size_of::<libc::ucred>() {
        return Err(other("invalid peer credentials"));
    }
    Ok(cred.uid)
}

fn private_parent(parent: &Path, uid: u32) -> io::Result<PathBuf> {
    let meta = std::fs::symlink_metadata(parent)?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(other("runtime parent must be an owned private directory"));
    }
    parent.canonicalize()
}

fn application_policy(spec: &str) -> io::Result<(&str, bool, bool)> {
    let (name, scope) = spec.split_once(':').unwrap_or((spec, "csv,mail"));
    match scope {
        "csv" => Ok((name, true, false)),
        "mail" => Ok((name, false, true)),
        "csv,mail" | "mail,csv" => Ok((name, true, true)),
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
        let uid = effective_uid();
        let parent = private_parent(parent, uid)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(parent.join("authority.lock"))?;
        lock.try_lock()
            .map_err(|_| other("authority already running"))?;
        let discovery = Discovery {
            path: parent.join("current"),
            _lock: lock,
        };
        match std::fs::remove_file(&discovery.path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        crate::cgroup::recover_empty_groups(cgroup_parent)?;
        crate::isolated::verify_sandbox(worker, cgroup_parent)
            .map_err(|_| other("sandbox startup probe failed"))?;
        let directory = tempfile::Builder::new()
            .prefix("chronos-")
            .tempdir_in(&parent)?;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        let governor = Governor::default();
        let authority = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default())
            .map_err(|_| other("workspace unavailable"))?;
        let mut clients = HashMap::new();
        for spec in applications {
            let (name, csv, mail) = application_policy(spec)?;
            if clients.contains_key(name) {
                return Err(other("duplicate application"));
            }
            let host = CraftHost::sandboxed(
                runtime.clone(),
                &authority,
                name,
                WorkspaceLimits {
                    max_outstanding: 1,
                    memory_budget_mb: 200,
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
            listener,
            directory,
            clients: Arc::new(clients),
            governor,
            runtime,
            uid,
            _discovery: discovery,
        })
    }

    pub fn directory(&self) -> &Path {
        self.directory.path()
    }

    /// The caller must drive the supplied Tokio runtime while serving.
    pub fn serve(self, stop: CancellationToken) -> io::Result<()> {
        let mut sessions: Vec<thread::JoinHandle<()>> = Vec::new();
        let result = loop {
            sessions.retain(|session| !session.is_finished());
            if stop.is_cancelled() {
                break Ok(());
            }
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    if sessions.len() >= MAX_SESSIONS {
                        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                        let _ = stream.write_all(b"ERR busy\n");
                        continue;
                    }
                    let uid = self.uid;
                    let clients = self.clients.clone();
                    let runtime = self.runtime.clone();
                    let stop = stop.clone();
                    match thread::Builder::new().spawn(move || {
                        let _ = session(stream, &clients, &runtime, &stop, uid);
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
        stop.cancel();
        self.governor.begin_shutdown();
        for session in sessions {
            let _ = session.join();
        }
        if !self
            .runtime
            .block_on(self.governor.shutdown(Duration::from_secs(15)))
        {
            return Err(other("service drain incomplete"));
        }
        result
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
    mut stream: UnixStream,
    clients: &HashMap<String, Client>,
    runtime: &Handle,
    stop: &CancellationToken,
    uid: u32,
) -> io::Result<()> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    if peer_uid(&stream)? != uid {
        return stream.write_all(b"ERR auth\n");
    }
    let deadline = Instant::now() + UPLOAD_TIMEOUT;
    let line = match header(&mut stream, deadline, stop) {
        Ok(line) => line,
        Err(_) => return stream.write_all(b"ERR header\n"),
    };
    let words: Vec<_> = line.split_ascii_whitespace().collect();
    if words.len() != 5 || words[0] != "CHRONOS/1" {
        return stream.write_all(b"ERR protocol\n");
    }
    let Some(client) = clients.get(words[1]) else {
        return stream.write_all(b"ERR auth\n");
    };
    if !matches_secret(words[2], &client.secret) {
        return stream.write_all(b"ERR auth\n");
    }
    let operation = match words[3] {
        "csv" if client.csv => Operation::ProfileCsv,
        "mail" if client.mail => Operation::ProfileMail,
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
    let mut file = tempfile::tempfile()?;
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
        file.write_all(&buffer[..count])?;
        remaining -= count;
    }
    file.rewind()?;
    if stop.is_cancelled() {
        return stream.write_all(b"ERR shutdown\n");
    }
    let Ok(job) = client.host.submit(operation, file) else {
        return stream.write_all(b"ERR admission\n");
    };
    let id = job.id();
    let cancel = job.cancellation_token();
    // Cancel on any early return, including disconnected or slow clients.
    let _cancel_on_drop = cancel.clone().drop_guard();
    stream.write_all(format!("JOB {id}\n").as_bytes())?;
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    runtime.spawn(async move {
        let _ = send.send(job.wait().await);
    });
    let deadline = Instant::now() + SESSION_TIMEOUT;
    let mut controls = 0;
    loop {
        if stop.is_cancelled() || Instant::now() >= deadline {
            return stream.write_all(b"ERR deadline\n");
        }
        match receive.try_recv() {
            Ok(Ok(result)) => {
                let output = match result.profile {
                    Profile::Csv(p) => format!(
                        "OK {id} csv {} {} {} {}\n",
                        p.bytes, p.records, p.max_fields, p.delimiter as u32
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
                return stream.write_all(output.as_bytes());
            }
            Ok(Err(chronos_core::ChronosError::Cancelled)) => {
                drop(lease);
                return stream.write_all(format!("CANCELLED {id}\n").as_bytes());
            }
            Ok(Err(_)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                drop(lease);
                return stream.write_all(format!("FAILED {id}\n").as_bytes());
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        let mut command = [0u8];
        match stream.read(&mut command) {
            Ok(0) => return Ok(()),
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
