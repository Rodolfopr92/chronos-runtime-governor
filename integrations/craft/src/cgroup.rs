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
                    if let Err(error) = fs::write(self.path.join("cgroup.kill"), "1") {
                        if !reported {
                            eprintln!("CHRONOS cgroup drain blocked: {error}");
                            reported = true;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
}
