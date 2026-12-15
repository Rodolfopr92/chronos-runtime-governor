// Only included by scripts/test_strict_profile_limits.py in the archived worker.
use std::hint::black_box;
use std::io::{self, Read, Write};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const MIB: usize = 1024 * 1024;
const HOLD: Duration = Duration::from_secs(12);
fn marker(name: &str) {
    // Emit one short record to the shared stderr pipe; formatted output can
    // split into multiple writes and interleave across child processes.
    let line = format!("QARES worker {name}\n");
    io::stderr().write_all(line.as_bytes()).expect("write fixture marker");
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

// Linux proc stat fields 14 and 15 are this process's user/system CPU ticks.
fn cpu_ticks() -> io::Result<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat")?;
    let fields: Vec<_> = stat.rsplit_once(')').ok_or_else(|| io::Error::other("missing stat comm"))?
        .1.split_whitespace().collect();
    [11, 12].into_iter().try_fold(0_u64, |sum, index| {
        fields.get(index).and_then(|v| v.parse::<u64>().ok()).and_then(|v| sum.checked_add(v))
            .ok_or_else(|| io::Error::other("invalid CPU ticks"))
    })
}

fn finish_cpu() -> io::Result<()> {
    let initial = cpu_ticks()?;
    let wall = Instant::now();
    let mut state = 1_u64;
    while cpu_ticks()?.saturating_sub(initial) < 185 {
        assert!(wall.elapsed() < Duration::from_secs(8), "bounded CPU fixture deadline");
        for _ in 0..32768 {
            state = black_box(state.wrapping_mul(7809847782465536322).wrapping_add(1));
        }
    }
    Ok(())
}

pub fn child(kind: &str) -> bool {
    match kind {
        "qa-memory-child" => consume_memory(),
        "qa-cpu-child" => {
            marker("cpu-child-start");
            consume_cpu();
        }
        "qa-cpu-finish-child" => finish_cpu().expect("CPU fixture"),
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
        b"late" | b"over" => {
            if &prefix[12..] == b"late" {
                thread::sleep(Duration::from_millis(10_150));
            } else {
                let mut children = (0..2).map(|_| Command::new("/worker")
                    .arg("qa-cpu-finish-child").spawn()).collect::<io::Result<Vec<_>>>()?;
                finish_cpu()?;
                for child in &mut children {
                    assert!(child.wait()?.success(), "CPU fixture child failed");
                }
            }
            // A valid profile and process exit 0 must not be sufficient.
            println!("csv 16 1 1 44");
            return Ok(true);
        }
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
