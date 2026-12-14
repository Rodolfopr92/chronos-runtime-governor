//! Single-process worker. No network, child process or filesystem path API.
#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::fs::File;
    use tokio_util::sync::CancellationToken;

    let mut args = std::env::args_os().skip(1);
    let mode = args.next().ok_or("missing worker mode")?;
    if mode == "--join-cgroup" {
        let group = args.next().ok_or("missing worker cgroup")?;
        let executable = args.next().ok_or("missing worker executable")?;
        let parser = args.next().ok_or("missing parser mode")?;
        chronos_craft::isolated::launch_sandbox(
            std::path::Path::new(&group),
            std::path::Path::new(&executable),
            parser.to_str().ok_or("invalid parser mode")?,
        )?;
        return Err("launcher returned without exec".into());
    }
    let mode = mode.to_str().ok_or("invalid worker mode")?;
    if mode == "probe" {
        let status = std::fs::read_to_string("/proc/self/status")?;
        let caps = status
            .lines()
            .find_map(|line| line.strip_prefix("CapEff:"))
            .ok_or("missing capabilities")?;
        if u64::from_str_radix(caps.trim(), 16)? != 0
            || std::path::Path::new("/etc/passwd").exists()
            || std::path::Path::new("/sys/fs/cgroup/cgroup.procs").exists()
            || std::fs::OpenOptions::new()
                .write(true)
                .open("/worker")
                .is_ok()
        {
            return Err("unexpected sandbox capability".into());
        }
        let namespaces =
            ["mnt", "pid", "net"].map(|name| std::fs::read_link(format!("/proc/self/ns/{name}")));
        let [mnt, pid, net] = namespaces;
        println!(
            "probe {} {} {}",
            mnt?.display(),
            pid?.display(),
            net?.display()
        );
        return Ok(());
    }
    let file = File::open("/proc/self/fd/0")?;
    let token = CancellationToken::new();
    match mode {
        "csv" => {
            let p = chronos_craft::profile_csv(file, &token)?;
            println!(
                "csv {} {} {} {}",
                p.bytes, p.records, p.max_fields, p.delimiter as u32
            );
        }
        "mail" => {
            let p = chronos_craft::mime::profile_mail(file, &token)?;
            println!(
                "mail {} {} {} {} {}",
                p.input_bytes,
                p.leaf_parts,
                p.decoded_bytes,
                p.attachment_candidates,
                p.attachment_bytes
            );
        }
        _ => return Err("unknown worker mode".into()),
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("isolated Craft worker is supported on Linux only");
    std::process::exit(1);
}
