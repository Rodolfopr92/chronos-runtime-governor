//! Linux-only, resource-limited subprocess adapter for the trusted Craft worker.
//! Trusted mode uses rlimits; strict mode requires namespaces and cgroup v2.
use crate::cgroup::{Group, validate_parent};
use crate::{CsvProfile, MAX_BYTES, check_file, failed, mime::MailProfile};
use chronos_core::governor::CooperativeJob;
use chronos_core::policy::ResourceProfile;
use chronos_core::{ChronosError, ChronosResult, WorkspaceOperation, WorkspaceRuntime};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Construct only from a trusted installation path, never from remote input.
/// The worker must not create descendants; this is not a security sandbox.
#[derive(Clone)]
pub struct IsolatedCraft {
    executable: PathBuf,
    cgroup_parent: Option<PathBuf>,
}

impl IsolatedCraft {
    pub fn new(executable: &Path) -> ChronosResult<Self> {
        if !executable.is_absolute() {
            return Err(failed("worker path must be absolute"));
        }
        let executable = executable
            .canonicalize()
            .map_err(|_| failed("worker unavailable"))?;
        if !executable.is_file() || !Path::new("/usr/bin/prlimit").is_file() {
            return Err(failed("worker or Linux prlimit unavailable"));
        }
        Ok(Self {
            executable,
            cgroup_parent: None,
        })
    }

    /// Explicitly require namespaces. A launch/setup failure is terminal;
    /// never retry outside the sandbox.
    pub fn sandboxed(executable: &Path, cgroup_parent: &Path) -> ChronosResult<Self> {
        let mut worker = Self::new(executable)?;
        if !Path::new("/usr/bin/bwrap").is_file() {
            return Err(failed("bubblewrap unavailable"));
        }
        let parent =
            validate_parent(cgroup_parent).map_err(|_| failed("cgroup delegation unavailable"))?;
        let probe = Group::create(&parent, crate::profiles::profile("probe"))
            .map_err(|_| failed("cgroup policy unavailable"))?;
        drop(probe);
        worker.cgroup_parent = Some(parent);
        Ok(worker)
    }

    fn reservation(&self, mode: &str) -> u32 {
        if self.cgroup_parent.is_some() {
            crate::profiles::profile(mode).reservation_mib
        } else {
            144
        }
    }

    pub fn csv(
        &self,
        runtime: &WorkspaceRuntime,
        file: File,
    ) -> ChronosResult<CooperativeJob<CsvProfile>> {
        check_file(&file)?;
        runtime.submit_blocking(
            WorkspaceOperation::Indexing,
            self.reservation("csv"),
            self.csv_task(file),
        )
    }

    pub async fn csv_fair(
        &self,
        runtime: &WorkspaceRuntime,
        file: File,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> ChronosResult<CooperativeJob<CsvProfile>> {
        check_file(&file)?;
        runtime
            .submit_blocking_fair(
                WorkspaceOperation::Indexing,
                self.reservation("csv"),
                timeout,
                cancel,
                self.csv_task(file),
            )
            .await
    }

    fn csv_task(
        &self,
        file: File,
    ) -> impl FnOnce(CancellationToken) -> ChronosResult<CsvProfile> + Send + 'static {
        let worker = self.clone();
        move |token| {
            let response = run_worker(
                &worker.executable,
                "csv",
                file,
                &token,
                Duration::from_millis(crate::profiles::profile("csv").wall_time_ms),
                worker.cgroup_parent.as_deref(),
            )?;
            let v = numbers(&response, "csv", 4)?;
            let delimiter = u32::try_from(v[3])
                .ok()
                .and_then(char::from_u32)
                .ok_or_else(|| failed("invalid worker delimiter"))?;
            if v[0] > MAX_BYTES
                || v[1] > chronos_client::MAX_CSV_RECORDS
                || v[2] > chronos_client::MAX_CSV_FIELDS
            {
                return Err(failed("invalid worker CSV counts"));
            }
            Ok(CsvProfile {
                bytes: v[0],
                records: v[1],
                max_fields: v[2],
                delimiter,
            })
        }
    }

    pub fn mail(
        &self,
        runtime: &WorkspaceRuntime,
        file: File,
    ) -> ChronosResult<CooperativeJob<MailProfile>> {
        check_file(&file)?;
        runtime.submit_blocking(
            WorkspaceOperation::AttachmentProcessing,
            self.reservation("mail"),
            self.mail_task(file),
        )
    }

    pub async fn mail_fair(
        &self,
        runtime: &WorkspaceRuntime,
        file: File,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> ChronosResult<CooperativeJob<MailProfile>> {
        check_file(&file)?;
        runtime
            .submit_blocking_fair(
                WorkspaceOperation::AttachmentProcessing,
                self.reservation("mail"),
                timeout,
                cancel,
                self.mail_task(file),
            )
            .await
    }

    fn mail_task(
        &self,
        file: File,
    ) -> impl FnOnce(CancellationToken) -> ChronosResult<MailProfile> + Send + 'static {
        let worker = self.clone();
        move |token| {
            let response = run_worker(
                &worker.executable,
                "mail",
                file,
                &token,
                Duration::from_millis(crate::profiles::profile("mail").wall_time_ms),
                worker.cgroup_parent.as_deref(),
            )?;
            let v = numbers(&response, "mail", 5)?;
            if v[0] > MAX_BYTES
                || v[1] > chronos_client::MAX_MAIL_PARTS
                || v[2] > MAX_BYTES
                || v[3] > v[1]
                || v[4] > v[2]
            {
                return Err(failed("invalid worker mail counts"));
            }
            Ok(MailProfile {
                input_bytes: v[0],
                leaf_parts: v[1],
                decoded_bytes: v[2],
                attachment_candidates: v[3],
                attachment_bytes: v[4],
            })
        }
    }
}

#[derive(Debug)]
pub struct OfficeProfile {
    pub input_bytes: u64,
    pub entries: u64,
    pub uncompressed_bytes: u64,
    pub kind: chronos_client::OfficeKind,
}

impl IsolatedCraft {
    pub async fn ooxml_fair(
        &self,
        runtime: &WorkspaceRuntime,
        file: File,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> ChronosResult<CooperativeJob<OfficeProfile>> {
        check_file(&file)?;
        let parent = self
            .cgroup_parent
            .clone()
            .ok_or_else(|| failed("OOXML requires strict worker isolation"))?;
        let executable = self.executable.clone();
        let profile = crate::profiles::profile("ooxml");
        runtime
            .submit_blocking_fair(
                WorkspaceOperation::AttachmentProcessing,
                profile.reservation_mib,
                timeout,
                cancel,
                move |token| {
                    let response = run_worker(
                        &executable,
                        "ooxml",
                        file,
                        &token,
                        Duration::from_millis(profile.wall_time_ms),
                        Some(&parent),
                    )?;
                    let v = numbers(&response, "ooxml", 4)?;
                    let kind = chronos_client::OfficeKind::from_wire(v[3] as u64)
                        .ok_or_else(|| failed("invalid worker OOXML kind"))?;
                    if v[0] == 0
                        || v[0] > MAX_BYTES
                        || v[1] == 0
                        || v[1] as u64 > chronos_client::MAX_OOXML_ENTRIES
                        || v[2] == 0
                        || v[2] as u64 > chronos_client::MAX_OOXML_EXPANDED
                    {
                        return Err(failed("invalid worker OOXML counts"));
                    }
                    Ok(OfficeProfile {
                        input_bytes: v[0] as u64,
                        entries: v[1] as u64,
                        uncompressed_bytes: v[2] as u64,
                        kind,
                    })
                },
            )
            .await
    }
}

/// Check the actual strict worker before publishing service readiness.
/// Probe is a fixed diagnostic, never a client-selectable operation.
pub(crate) fn verify_sandbox(executable: &Path, parent: &Path) -> ChronosResult<()> {
    let worker = IsolatedCraft::sandboxed(executable, parent)?;
    let file = tempfile::tempfile().map_err(|_| failed("probe input unavailable"))?;
    let response = run_worker(
        &worker.executable,
        "probe",
        file,
        &CancellationToken::new(),
        Duration::from_millis(crate::profiles::profile("probe").wall_time_ms),
        worker.cgroup_parent.as_deref(),
    )?;
    let mut words = response.split_whitespace();
    if words.next() != Some("probe") {
        return Err(failed("invalid sandbox probe"));
    }
    for namespace in ["mnt", "pid", "net"] {
        let host = std::fs::read_link(format!("/proc/self/ns/{namespace}"))
            .map_err(|_| failed("host namespace unavailable"))?;
        if words.next().is_none_or(|value| host.as_os_str() == value) {
            return Err(failed("sandbox namespace not isolated"));
        }
    }
    if words.next().is_some() {
        return Err(failed("invalid sandbox probe"));
    }
    Ok(())
}

fn numbers(response: &str, mode: &str, count: usize) -> ChronosResult<Vec<usize>> {
    let mut words = response.split_whitespace();
    if words.next() != Some(mode) {
        return Err(failed("invalid worker response"));
    }
    let values = words
        .map(|word| {
            word.parse::<usize>()
                .map_err(|_| failed("invalid worker number"))
        })
        .collect::<ChronosResult<Vec<_>>>()?;
    if values.len() != count {
        return Err(failed("invalid worker response length"));
    }
    Ok(values)
}

// On every error or unwind, kill and reap the single trusted child.
struct Reap(Option<Child>);
impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[doc(hidden)]
pub const WORKER_STDOUT_ENOSPC_EXIT: i32 = 73;

fn run_worker(
    executable: &Path,
    mode: &str,
    mut file: File,
    token: &CancellationToken,
    wall_time: Duration,
    cgroup_parent: Option<&Path>,
) -> ChronosResult<String> {
    if token.is_cancelled() {
        return Err(ChronosError::Cancelled);
    }
    let profile = crate::profiles::profile(if cgroup_parent.is_some() {
        mode
    } else {
        "probe"
    });
    check_file(&file)?;
    if file
        .stream_position()
        .map_err(|_| failed("cannot inspect input position"))?
        != 0
    {
        return Err(failed("worker input must start at byte zero"));
    }
    // In strict mode never expose the caller's original inode. Linux procfs
    // can reopen a read-only descriptor with different access flags when
    // inode permissions allow it. Copy into a bounded anonymous staging file.
    let trace = cgroup_parent.is_some()
        && mode != "probe"
        && std::env::var_os("CHRONOS_CRAFT_PHASE_TRACE").as_deref()
            == Some(std::ffi::OsStr::new("1"));
    let copy_started = trace.then(Instant::now);
    let source = if cgroup_parent.is_some() {
        let mut staged = tempfile::tempfile().map_err(|_| failed("cannot stage worker input"))?;
        let mut buffer = [0u8; 16384];
        let mut total = 0;
        loop {
            if token.is_cancelled() {
                return Err(ChronosError::Cancelled);
            }
            let count = file
                .read(&mut buffer)
                .map_err(|_| failed("cannot read worker input"))?;
            if count == 0 {
                break;
            }
            total += count;
            if total as u64 > profile.max_input_bytes {
                return Err(failed("worker input exceeds limit"));
            }
            staged.write_all(&buffer[..count]).map_err(|error| {
                if error.raw_os_error() == Some(libc::ENOSPC) {
                    eprintln!("chronos-worker-storage stage=worker-input-copy errno=ENOSPC");
                }
                failed("cannot stage worker input")
            })?;
        }
        staged
            .rewind()
            .map_err(|_| failed("cannot rewind staged input"))?;
        staged
    } else {
        file
    };
    let input = File::open(format!("/proc/self/fd/{}", source.as_raw_fd()))
        .map_err(|_| failed("cannot reopen input read-only"))?;
    drop(source);
    let mut output = tempfile::tempfile().map_err(|_| failed("cannot create anonymous output"))?;
    let stdout = output
        .try_clone()
        .map_err(|_| failed("cannot duplicate output"))?;
    // Declared before the child guard: on unwind the direct child is reaped
    // first, then the whole cgroup is killed/drained before returning.
    let cgroup_started = trace.then(Instant::now);
    let group = cgroup_parent
        .map(|parent| Group::create(parent, profile))
        .transpose()
        .map_err(|_| failed("cannot allocate worker cgroup"))?;
    let launch_started = trace.then(Instant::now);
    let mut command = if let Some(group) = &group {
        // This trusted launcher joins its group BEFORE executing bubblewrap.
        // No untrusted bytes are read outside the namespace.
        let mut cmd = Command::new(executable);
        cmd.arg("--join-cgroup")
            .arg(group.path())
            .arg(executable)
            .arg(mode);
        cmd
    } else {
        let mut cmd = Command::new("/usr/bin/prlimit");
        limits(&mut cmd, profile).arg(executable).arg(mode);
        cmd
    };
    let child = command
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::from(input))
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| failed("cannot launch limited worker"))?;
    let mut child = Reap(Some(child));
    let start = Instant::now();
    loop {
        // Observe an already-exited child before deciding to terminate it.
        if let Some(status) = child
            .0
            .as_mut()
            .unwrap()
            .try_wait()
            .map_err(|_| failed("worker wait failed"))?
        {
            child.0.take();
            if !status.success() {
                if mode != "probe" && status.code() == Some(WORKER_STDOUT_ENOSPC_EXIT) {
                    eprintln!("chronos-worker-storage stage=worker-output-write errno=ENOSPC");
                }
                return Err(failed("limited worker failed"));
            }
            let observed_before_deadline = start.elapsed() < wall_time;
            let exit_observed = trace.then(Instant::now);
            let final_cpu = group.map(Group::finish).transpose();
            if let (Some(copy), Some(cgroup), Some(launch), Some(exit)) =
                (copy_started, cgroup_started, launch_started, exit_observed)
            {
                let mut stderr = std::io::stderr().lock();
                let _ = writeln!(
                    stderr,
                    "CHRONOS_WORKER_PHASE_US {} {} {} {} {} {}",
                    mode,
                    (cgroup - copy).as_micros(),
                    (launch - cgroup).as_micros(),
                    (start - launch).as_micros(),
                    (exit - start).as_micros(),
                    exit.elapsed().as_micros()
                );
            }
            accept_completed(
                observed_before_deadline,
                final_cpu,
                profile.cpu_time_ms * 1000,
            )?;
            break;
        }
        if token.is_cancelled() {
            return Err(ChronosError::Cancelled);
        }
        if let Some(group) = &group
            && group
                .cpu_usage_usec()
                .map_err(|_| failed("worker CPU accounting unavailable"))?
                >= profile.cpu_time_ms * 1000
        {
            return Err(ChronosError::WorkerCpuBudgetExceeded);
        }
        if start.elapsed() >= wall_time {
            return Err(ChronosError::WorkerWallDeadlineExceeded);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    output
        .rewind()
        .map_err(|_| failed("cannot rewind worker output"))?;
    let mut response = String::new();
    output
        .take(profile.max_output_bytes + 1)
        .read_to_string(&mut response)
        .map_err(|_| failed("invalid worker output"))?;
    if response.len() as u64 > profile.max_output_bytes {
        return Err(failed("worker output too large"));
    }
    Ok(response)
}

/// A successful exit is only a candidate result. The observation time is
/// conservative: waitpid reports status, not an authoritative exit timestamp.
fn accept_completed(
    observed_before_deadline: bool,
    final_cpu: std::io::Result<Option<u64>>,
    cpu_budget_usec: u64,
) -> ChronosResult<()> {
    if final_cpu
        .map_err(|_| failed("worker final CPU accounting unavailable"))?
        .is_some_and(|usage| usage >= cpu_budget_usec)
    {
        return Err(ChronosError::WorkerCpuBudgetExceeded);
    }
    if !observed_before_deadline {
        return Err(ChronosError::WorkerWallDeadlineExceeded);
    }
    Ok(())
}

fn limits(command: &mut Command, profile: ResourceProfile) -> &mut Command {
    let address_space = u64::from(profile.address_space_mib) * 1024 * 1024;
    let cpu_seconds = profile.cpu_time_ms.div_ceil(1000);
    let output = profile.max_output_bytes;
    command
        .arg(format!("--as={address_space}:{address_space}"))
        .arg(format!("--cpu={cpu_seconds}:{cpu_seconds}"))
        .arg(format!("--fsize={output}:{output}"))
        .args(["--core=0:0", "--nofile=32:32", "--"])
}

/// Internal trusted launcher entry point. The host supplies all paths; client
/// input only reaches stdin after successful cgroup membership and sandbox exec.
#[doc(hidden)]
pub fn launch_sandbox(group: &Path, executable: &Path, mode: &str) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    if !matches!(mode, "csv" | "mail" | "probe" | "ooxml") {
        return Err(std::io::Error::other("invalid parser mode"));
    }
    std::fs::write(group.join("cgroup.procs"), std::process::id().to_string())?;
    let mut command = Command::new("/usr/bin/bwrap");
    command.args([
        "--unshare-user",
        "--unshare-pid",
        "--unshare-net",
        "--unshare-ipc",
        "--unshare-uts",
        "--unshare-cgroup",
        "--disable-userns",
        "--die-with-parent",
        "--new-session",
        "--cap-drop",
        "ALL",
        "--clearenv",
        "--ro-bind",
        "/usr/lib",
        "/usr/lib",
        "--ro-bind-try",
        "/usr/lib64",
        "/usr/lib64",
        "--ro-bind-try",
        "/lib",
        "/lib",
        "--ro-bind-try",
        "/lib64",
        "/lib64",
        "--ro-bind",
        "/usr/bin/prlimit",
        "/limit",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--ro-bind",
    ]);
    command.arg(executable).args([
        "/worker",
        "--remount-ro",
        "/",
        "--chdir",
        "/",
        "--",
        "/limit",
    ]);
    limits(&mut command, crate::profiles::profile(mode)).args(["/worker", mode]);
    Err(command.exec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_worker_requires_known_strict_budget_and_timely_observation() {
        let budget = 5_000_000;
        assert!(accept_completed(true, Ok(Some(budget - 1)), budget).is_ok());
        assert!(matches!(
            accept_completed(true, Ok(Some(budget)), budget),
            Err(ChronosError::WorkerCpuBudgetExceeded)
        ));
        assert!(matches!(
            accept_completed(false, Ok(Some(10)), budget),
            Err(ChronosError::WorkerWallDeadlineExceeded)
        ));
        assert!(matches!(
            accept_completed(true, Err(std::io::ErrorKind::NotFound.into()), budget),
            Err(ChronosError::WorkloadFailed(message)) if message == "worker final CPU accounting unavailable"
        ));
        assert!(accept_completed(true, Ok(None), budget).is_ok());
    }

    #[test]
    fn deadline_kills_and_reaps_trusted_single_child() {
        let result = run_worker(
            Path::new("/usr/bin/sleep"),
            "5",
            tempfile::tempfile().unwrap(),
            &CancellationToken::new(),
            Duration::from_millis(30),
            None,
        );
        assert!(matches!(
            result,
            Err(ChronosError::WorkerWallDeadlineExceeded)
        ));
    }

    #[test]
    fn child_observes_kernel_address_space_and_cpu_limits() {
        for (mode, expected) in [("--as", "134217728"), ("--cpu", "5")] {
            let output = run_worker(
                Path::new("/usr/bin/prlimit"),
                mode,
                tempfile::tempfile().unwrap(),
                &CancellationToken::new(),
                Duration::from_secs(2),
                None,
            )
            .unwrap();
            assert_eq!(
                output.split_whitespace().filter(|v| *v == expected).count(),
                2
            );
        }
    }

    #[test]
    fn cancellation_reaps_trusted_single_child() {
        let token = CancellationToken::new();
        let cancel = token.clone();
        let trigger = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            cancel.cancel();
        });
        let result = run_worker(
            Path::new("/usr/bin/sleep"),
            "5",
            tempfile::tempfile().unwrap(),
            &token,
            Duration::from_secs(2),
            None,
        );
        trigger.join().unwrap();
        assert!(matches!(result, Err(ChronosError::Cancelled)));
    }

    #[test]
    fn output_limit_rejects_unbounded_writer() {
        let result = run_worker(
            Path::new("/usr/bin/yes"),
            "x",
            tempfile::tempfile().unwrap(),
            &CancellationToken::new(),
            Duration::from_secs(2),
            None,
        );
        assert!(result.is_err());
    }
}
