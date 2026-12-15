// Only included by scripts/test_strict_profile_limits.py in the archived worker.
use std::hint::black_box;
use std::io::{self, Read, Write};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const MIB: usize = 1024 * 1024;
const HOLD: Duration = Duration::from_secs(12);
fn marker(name: &str) {
    eprintln!("QARES worker {name}");
}

fn consume_memory() {
    let mut data = vec![0u8; 64 * MIB];
    for chunk in data.chunks_mut(4096) {
        chunk[0] = black_box(23);
    }
    marker("memory-touched");
    thread::sleep(HOLD);
    black_box(data);
}

fn consume_cpu() {
    let start = Instant::now();
    let mut state = 1_u64;
    while start.elapsed() < HOLD {
        for _ in 0..2048 {
            state = black_box(state.wrapping_mul(7809847782465536322).wrapping_add(1));
        }
    }
}

pub fn child(kind: &str) -> bool {
    match kind {
        "qa-memory-child" => consume_memory(),
        "qa-cpu-child" => {
            marker("cpu-child-start");
            consume_cpu();
        }
        "qa-idle-child" => thread::sleep(HOLD),
        _ => return false,
    }
    true
}

pub fn exercise(mut input: std::fs::File) -> io::Result<bool> {
    let mut prefix = [0_u8; 16];
    if input.read_exact(&mut prefix).is_err() || &prefix[..12] != b"CHRONOS-RND:" {
        return Ok(false);
    }
    marker(std::str::from_utf8(&prefix[12..]).unwrap_or("bad-mode"));
    // The fixture is deliberately finite even if every containment layer fails.
    match &prefix[12..] {
        b"oom!" => {
            let children = (0..2).map(|_| {
                Command::new("/worker").arg("qa-memory-child").spawn()
            }).collect::<io::Result<Vec<_>>>()?;
            consume_memory();
            wait(children)?;
        }
        b"addr" => {
            let limits = std::fs::read_to_string("/proc/self/limits")?;
            let line = limits.lines().find(|line| line.starts_with("Max address space"))
                .ok_or_else(|| io::Error::other("missing address-space limit"))?;
            let maximum = line.split_whitespace().nth(3).unwrap_or("unavailable");
            marker(&format!("address-space-max-{maximum}"));
            let mut data = Vec::<u8>::new();
            if data.try_reserve_exact(144 * MIB).is_ok() {
                return Err(io::Error::other("address-space cap absent"));
            }
            marker("address-space-allocation-denied");
            return Err(io::Error::other("test allocation failed as expected"));
        }
        b"cpu!" => {
            let children = (0..2).map(|_| {
                Command::new("/worker").arg("qa-cpu-child").spawn()
            }).collect::<io::Result<Vec<_>>>()?;
            consume_cpu();
            wait(children)?;
        }
        b"pids" => {
            let mut children = Vec::new();
            let mut denied = false;
            for _ in 0..16 {
                match Command::new("/worker").arg("qa-idle-child").spawn() {
                    Ok(child) => children.push(child),
                    Err(e) if e.raw_os_error() == Some(11) => {
                        denied = true;
                        break;
                    }
                    Err(e) => return Err(e),
                }
            }
            for child in &mut children {
                child.kill()?;
            }
            wait(children)?;
            if !denied {
                return Err(io::Error::other("task cap absent"));
            }
            marker("task-create-eagain");
            return Err(io::Error::other("test submission failed after task denial"));
        }
        b"wall" => thread::sleep(HOLD),
        b"out!" => {
            marker("attempt-output-1025");
            io::stdout().write_all(&[42; 1025])?;
            io::stdout().flush()?;
            marker("output-cap-absent");
            return Err(io::Error::other("output cap absent"));
        }
        _ => return Err(io::Error::other("unknown test fixture")),
    }
    marker("unexpected-natural-finish");
    Err(io::Error::other("test workload should have been stopped"))
}

fn wait(children: Vec<std::process::Child>) -> io::Result<()> {
    for mut child in children {
        child.wait()?;
    }
    Ok(())
}
