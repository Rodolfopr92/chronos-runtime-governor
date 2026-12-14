//! Linux cgroup v2 worker groups. Requires trusted, preconfigured delegation.
//! No controller activation or privilege escalation in the application.
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) const MEMORY_MAX: u64 = 160 * 1024 * 1024;
pub(crate) const PIDS_MAX: u32 = 16;
pub(crate) const CPU_MAX: &str = "100000 100000";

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
}

impl Group {
    pub(crate) fn create(parent: &Path) -> io::Result<Self> {
        let mut random = [0u8; 16];
        File::open("/dev/urandom")?.read_exact(&mut random)?;
        let name = random
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let path = parent.join(format!("chronos-{name}"));
        fs::create_dir(&path)?;
        let configured = (|| -> io::Result<()> {
            fs::write(path.join("memory.max"), MEMORY_MAX.to_string())?;
            fs::write(path.join("memory.swap.max"), "0")?;
            fs::write(path.join("memory.oom.group"), "1")?;
            fs::write(path.join("pids.max"), PIDS_MAX.to_string())?;
            fs::write(path.join("cpu.max"), CPU_MAX)?;
            // Check that the kernel kill interface is available and writable
            // before launching any work. This group is still empty.
            fs::write(path.join("cgroup.kill"), "1")?;
            Ok(())
        })();
        if let Err(error) = configured {
            let _ = fs::remove_dir(&path);
            return Err(error);
        }
        Ok(Self { path })
    }

    pub(crate) fn cpu_usage_usec(&self) -> io::Result<u64> {
        let stat = fs::read_to_string(self.path.join("cpu.stat"))?;
        stat.lines()
            .find_map(|line| line.strip_prefix("usage_usec "))
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| io::Error::other("invalid cgroup CPU accounting"))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // Do not claim resources are free while the kernel still reports
        // descendants. A stuck/uninterruptible task can delay drain; no
        // timeout may turn that into a successful release.
        let mut reported = false;
        loop {
            match fs::read_to_string(self.path.join("cgroup.events")) {
                Ok(events) if events.lines().any(|line| line == "populated 0") => {
                    if let Err(error) = fs::remove_dir(&self.path) {
                        eprintln!("CHRONOS empty cgroup cleanup failed: {error}");
                    }
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    #[test]
    #[ignore = "requires delegated cgroup v2"]
    fn kernel_policy_and_descendant_drain() {
        let parent = std::env::var_os("CHRONOS_CGROUP_PARENT").unwrap();
        let parent = validate_parent(Path::new(&parent)).unwrap();
        let group = Group::create(&parent).unwrap();
        let path = group.path().to_owned();
        assert_eq!(
            fs::read_to_string(path.join("memory.max")).unwrap().trim(),
            MEMORY_MAX.to_string()
        );
        assert_eq!(
            fs::read_to_string(path.join("memory.swap.max"))
                .unwrap()
                .trim(),
            "0"
        );
        assert_eq!(
            fs::read_to_string(path.join("pids.max")).unwrap().trim(),
            PIDS_MAX.to_string()
        );
        assert_eq!(
            fs::read_to_string(path.join("cpu.max")).unwrap().trim(),
            CPU_MAX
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
        assert!(recover_empty_groups(&parent).is_err());
        drop(group);
        assert!(!child.wait().unwrap().success());
        assert!(!path.exists());
        let stale = Group::create(&parent).unwrap();
        let stale_path = stale.path().to_owned();
        recover_empty_groups(&parent).unwrap();
        assert!(!stale_path.exists());
        drop(stale);
    }
}
