//! Linux cgroup v2 worker groups. Requires trusted, preconfigured delegation.
//! No controller activation or privilege escalation in the application.
use chronos_core::policy::{ResourceObservation, ResourceProfile};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// Linux CFS minimum quota is 1 ms, with our fixed 100 ms period.
// Keep this backend constraint out of the portable resource contract.
const CPU_PERIOD_USEC: u64 = 100_000;
const CPU_MIN_QUOTA_USEC: u64 = 1_000;

fn linux_cpu_quota_usec(millicores: u32) -> io::Result<u64> {
    let quota = u64::from(millicores) * CPU_PERIOD_USEC / 1_000;
    if quota < CPU_MIN_QUOTA_USEC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Linux worker CPU quota below 1 ms",
        ));
    }
    Ok(quota)
}

pub(crate) fn validate_parent(parent: &Path) -> io::Result<PathBuf> {
    let parent = parent.canonicalize()?;
    let root = Path::new("/sys/fs/cgroup");
    if parent == root || !parent.starts_with(root) {
        return Err(io::Error::other("dedicated cgroup v2 delegation required"));
    }
    let controllers = fs::read_to_string(parent.join("cgroup.subtree_control"))?;
    if !["memory", "cpu", "pids"]
        .iter()
        .all(|name| controllers.split_whitespace().any(|v| v == *name))
    {
        return Err(io::Error::other("worker controllers not delegated"));
    }
    Ok(parent)
}

/// The parent is dedicated to one authority. On restart, remove only empty
/// groups created by Chronos; a surviving worker is a startup failure.
pub(crate) fn recover_empty_groups(parent: &Path) -> io::Result<()> {
    let parent = validate_parent(parent)?;
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(suffix) = name.to_str().and_then(|name| name.strip_prefix("chronos-")) else {
            continue;
        };
        if suffix.len() != 32 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        if !entry.file_type()?.is_dir() {
            return Err(io::Error::other("unexpected worker group entry"));
        }
        let events = fs::read_to_string(entry.path().join("cgroup.events"))?;
        if !events.lines().any(|line| line == "populated 0") {
            return Err(io::Error::other(
                "surviving worker group; supervisor cleanup required",
            ));
        }
        fs::remove_dir(entry.path())?;
    }
    Ok(())
}

pub(crate) struct Group {
    path: PathBuf,
    created: Instant,
    drained: bool,
}

impl Group {
    pub(crate) fn create(parent: &Path, profile: ResourceProfile) -> io::Result<Self> {
        profile
            .require(crate::profiles::STRICT_CAPABILITIES)
            .map_err(|_| io::Error::other("unsupported worker policy"))?;
        let cpu_quota_usec = linux_cpu_quota_usec(profile.cpu_millicores)?;
        let mut random = [0u8; 16];
        File::open("/dev/urandom")?.read_exact(&mut random)?;
        let name = random
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let path = parent.join(format!("chronos-{name}"));
        fs::create_dir(&path)?;
        let configured = (|| -> io::Result<()> {
            fs::write(
                path.join("memory.max"),
                (u64::from(profile.memory_max_mib) * 1024 * 1024).to_string(),
            )?;
            fs::write(path.join("memory.swap.max"), "0")?;
            fs::write(path.join("memory.oom.group"), "1")?;
            fs::write(path.join("pids.max"), profile.max_tasks.to_string())?;
            fs::write(
                path.join("cpu.max"),
                format!("{cpu_quota_usec} {CPU_PERIOD_USEC}"),
            )?;
            // Check that the kernel kill interface is available and writable
            // before launching any work. This group is still empty.
            fs::write(path.join("cgroup.kill"), "1")?;
            Ok(())
        })();
        if let Err(error) = configured {
            let _ = fs::remove_dir(&path);
            return Err(error);
        }
        Ok(Self {
            path,
            created: Instant::now(),
            drained: false,
        })
    }

    pub(crate) fn cpu_usage_usec(&self) -> io::Result<u64> {
        let stat = fs::read_to_string(self.path.join("cpu.stat"))?;
        stat.lines()
            .find_map(|line| line.strip_prefix("usage_usec "))
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| io::Error::other("invalid cgroup CPU accounting"))
    }

    fn observation(&self) -> io::Result<ResourceObservation> {
        let field = |file: &str, key: &str| {
            fs::read_to_string(self.path.join(file)).ok().and_then(|s| {
                s.lines().find_map(|line| {
                    let (name, value) = line.split_once(' ')?;
                    (name == key).then(|| value.parse::<u64>().ok()).flatten()
                })
            })
        };
        let pressure = |file: &str| {
            fs::read_to_string(self.path.join(file)).ok().and_then(|s| {
                s.lines()
                    .find(|line| line.starts_with("some "))?
                    .split_ascii_whitespace()
                    .find_map(|word| word.strip_prefix("total=")?.parse::<u64>().ok())
            })
        };
        let io_bytes = |key: &str| {
            let stat = fs::read_to_string(self.path.join("io.stat")).ok()?;
            let mut sum = 0u64;
            let mut found = false;
            for word in stat.split_ascii_whitespace() {
                if let Some(value) = word.strip_prefix(key) {
                    sum = sum.checked_add(value.parse::<u64>().ok()?)?;
                    found = true;
                }
            }
            found.then_some(sum)
        };
        Ok(ResourceObservation {
            cpu_usec: self.cpu_usage_usec()?,
            memory_peak_bytes: fs::read_to_string(self.path.join("memory.peak"))
                .ok()
                .and_then(|s| s.trim().parse().ok()),
            io_read_bytes: io_bytes("rbytes="),
            io_write_bytes: io_bytes("wbytes="),
            oom_kills: field("memory.events", "oom_kill"),
            cpu_throttled_usec: field("cpu.stat", "throttled_usec"),
            cpu_pressure_some_usec: pressure("cpu.pressure"),
            memory_pressure_some_usec: pressure("memory.pressure"),
            wall_usec: self.created.elapsed().as_micros().min(u128::from(u64::MAX)) as u64,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Group {
    /// Sample the final cumulative usage with all members gone, before removal.
    pub(crate) fn finish(mut self) -> io::Result<u64> {
        self.drain(true)
    }

    fn drain(&mut self, account: bool) -> io::Result<u64> {
        if self.drained {
            return Ok(0);
        }
        // Do not claim resources are free while the kernel still reports
        // descendants. A stuck/uninterruptible task can delay drain; no
        // timeout may turn that into a successful release.
        let mut reported = false;
        loop {
            match fs::read_to_string(self.path.join("cgroup.events")) {
                Ok(events) if events.lines().any(|line| line == "populated 0") => {
                    // Opt-in host diagnostics, numeric counters only; no paths or contents.
                    if std::env::var_os("CHRONOS_RESOURCE_TELEMETRY").as_deref()
                        == Some(std::ffi::OsStr::new("1"))
                    {
                        match self.observation() {
                            Ok(o) => eprintln!("CHRONOS_RESOURCE {o:?}"),
                            Err(_) => eprintln!("CHRONOS_RESOURCE unavailable"),
                        }
                    }
                    let final_usage = if account {
                        self.cpu_usage_usec()
                    } else {
                        Ok(0)
                    };
                    let removal = fs::remove_dir(&self.path);
                    self.drained = true;
                    if let Err(error) = removal {
                        eprintln!("CHRONOS empty cgroup cleanup failed: {error}");
                        return Err(error);
                    }
                    return final_usage;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    self.drained = true;
                    return Err(error);
                }
                _ => {
                    if let Err(error) = fs::write(self.path.join("cgroup.kill"), "1")
                        && !reported
                    {
                        eprintln!("CHRONOS cgroup drain blocked: {error}");
                        reported = true;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = self.drain(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    #[test]
    fn unrepresentable_cpu_quota_is_rejected_before_creating_group() {
        let parent = tempfile::tempdir().unwrap();
        let mut policy = crate::profiles::profile("csv");
        for millicores in [1, 9] {
            policy.cpu_millicores = millicores;
            assert!(
                policy.validate().is_ok(),
                "portable contract remains independent"
            );
            let result = Group::create(parent.path(), policy);
            let entries = fs::read_dir(parent.path()).unwrap().count();
            // Avoid treating this regular filesystem as a delegated cgroup.
            // It exists solely to observe whether validation was side-effect free.
            if let Ok(mut group) = result {
                group.drained = true;
                panic!("unrepresentable quota reached filesystem; created {entries} group(s)");
            }
            assert_eq!(entries, 0);
        }
        policy.cpu_millicores = 10;
        assert_eq!(linux_cpu_quota_usec(policy.cpu_millicores).unwrap(), 1000);
        assert_eq!(linux_cpu_quota_usec(1000).unwrap(), 100000);
        assert_eq!(linux_cpu_quota_usec(64000).unwrap(), 6400000);
    }

    #[test]
    #[ignore = "requires delegated cgroup v2"]
    fn kernel_policy_and_descendant_drain() {
        let parent = std::env::var_os("CHRONOS_CGROUP_PARENT").unwrap();
        let parent = validate_parent(Path::new(&parent)).unwrap();
        let group = Group::create(&parent, crate::profiles::profile("csv")).unwrap();
        let path = group.path().to_owned();
        assert_eq!(
            fs::read_to_string(path.join("memory.max")).unwrap().trim(),
            (160u64 * 1024 * 1024).to_string()
        );
        assert_eq!(
            fs::read_to_string(path.join("memory.swap.max"))
                .unwrap()
                .trim(),
            "0"
        );
        assert_eq!(
            fs::read_to_string(path.join("pids.max")).unwrap().trim(),
            16.to_string()
        );
        assert_eq!(
            fs::read_to_string(path.join("cpu.max")).unwrap().trim(),
            "100000 100000"
        );
        // Fixed trusted test fixture, never an application-supplied command.
        // Join before spawning a descendant; signal readiness via stdout.
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "printf '%s' $$ > \"$1/cgroup.procs\" || exit 1; sleep 60 & echo ready; wait",
                "fixture",
            ])
            .arg(&path)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        assert_eq!(ready.trim(), "ready");
        let members = fs::read_to_string(path.join("cgroup.procs")).unwrap();
        assert!(members.lines().count() >= 2);
        assert!(group.cpu_usage_usec().is_ok());
        let observation = group.observation().unwrap();
        assert!(observation.wall_usec > 0);
        assert!(recover_empty_groups(&parent).is_err());
        drop(group);
        assert!(!child.wait().unwrap().success());
        assert!(!path.exists());
        let stale = Group::create(&parent, crate::profiles::profile("csv")).unwrap();
        let stale_path = stale.path().to_owned();
        recover_empty_groups(&parent).unwrap();
        assert!(!stale_path.exists());
        drop(stale);
    }

    #[test]
    #[ignore = "requires a dedicated delegated cgroup v2 test service"]
    fn kernel_enforces_small_process_group_budgets() {
        use std::os::unix::process::ExitStatusExt;
        let parent = std::env::var_os("CHRONOS_CGROUP_PARENT").unwrap();
        let parent = validate_parent(Path::new(&parent)).unwrap();
        assert_eq!(
            parent.file_name().and_then(|name| name.to_str()),
            Some("chronos-ci-sandbox.service"),
            "refusing to run fault fixtures outside the dedicated unit"
        );
        let mut profile = crate::profiles::profile("csv");
        // Standalone small test groups, not a change to the service policy.
        profile.memory_max_mib = 24;
        profile.cpu_millicores = 100;
        profile.max_tasks = 3;
        let fixtures = [
            (
                "oom",
                "import mmap\nm = mmap.mmap(-1, 32*1024*1024)\nfor i in range(0, len(m), 4096): m[i] = 1\n",
            ),
            (
                "cpu",
                "import time\nend = time.process_time()+0.28\nwatch = time.monotonic()+6\nwhile time.process_time()<end and time.monotonic()<watch: pass\nassert time.process_time()>=end\n",
            ),
            (
                "pids",
                "import errno, subprocess\nchildren=[]\ntry:\n for _ in range(2): children.append(subprocess.Popen(['/usr/bin/sleep','4']))\n try: unexpected=subprocess.Popen(['/usr/bin/sleep','4'])\n except OSError as e: assert e.errno==errno.EAGAIN\n else:\n  children.append(unexpected)\n  raise AssertionError('task ceiling not enforced')\nfinally:\n for child in children: child.terminate()\n for child in children: child.wait(timeout=2)\n",
            ),
        ];
        for (label, fixture) in fixtures {
            let group = Group::create(&parent, profile).unwrap();
            let path = group.path().to_owned();
            let mut child = Command::new("/bin/sh")
                .args(["-c", "printf '%s' $$ > \"$1/cgroup.procs\" || exit 1; exec /usr/bin/python3 -I -c \"$2\"", "fixture"])
                .arg(&path)
                .arg(fixture)
                .stdin(Stdio::null())
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(8);
            let status = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break status;
                }
                if Instant::now() >= deadline {
                    drop(group);
                    let _ = child.wait();
                    panic!("bounded cgroup fixture timed out: {label}");
                }
                std::thread::sleep(Duration::from_millis(15));
            };
            let observed = group.observation().unwrap();
            match label {
                "oom" => {
                    assert_eq!(status.signal(), Some(9));
                    assert!(observed.oom_kills.unwrap_or_default() > 0);
                }
                "cpu" => {
                    assert!(status.success());
                    assert!(observed.cpu_usec >= 250_000);
                    assert!(observed.cpu_throttled_usec.unwrap_or_default() > 0);
                }
                "pids" => {
                    assert!(status.success());
                    let denied: u64 = fs::read_to_string(path.join("pids.events"))
                        .unwrap()
                        .lines()
                        .find_map(|line| line.strip_prefix("max "))
                        .unwrap()
                        .parse()
                        .unwrap();
                    assert!(denied > 0);
                    println!("cgroup fixture pids max_events={denied}");
                }
                _ => unreachable!(),
            }
            println!("cgroup fixture {label}: {observed:?}");
            drop(group);
            assert!(!path.exists());
        }
    }
}
