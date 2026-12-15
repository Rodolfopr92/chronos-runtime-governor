//! Foreground local service. The trusted launcher keeps stdin open; EOF stops it.
#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use chronos_craft::service::LocalService;
    use std::io::{self, Read, Write};
    use std::path::Path;
    use tokio_util::sync::CancellationToken;

    let mut args = std::env::args().skip(1);
    let parent = args.next().ok_or("missing private runtime parent")?;
    let worker = args.next().ok_or("missing installed worker path")?;
    let cgroup_parent = args.next().ok_or("missing delegated cgroup parent")?;
    let mut applications: Vec<_> = args.collect();
    let supervised = applications
        .first()
        .is_some_and(|arg| arg == "--supervised");
    if supervised {
        applications.remove(0);
    }
    // Declare the authority first so the runtime also drops before it on
    // unwind. The authority owns the singleton lock and discovery record.
    let mut service;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    service = LocalService::bind(
        runtime.handle().clone(),
        Path::new(&parent),
        Path::new(&worker),
        Path::new(&cgroup_parent),
        &applications,
    )?;
    let stop = CancellationToken::new();
    // Register before publishing readiness. SIGTERM works even with no stdin.
    let mut terminate = {
        let _entered = runtime.enter();
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?
    };
    let signal = stop.clone();
    runtime.spawn(async move {
        terminate.recv().await;
        signal.cancel();
    });
    if !supervised {
        let signal = stop.clone();
        std::thread::spawn(move || {
            let _ = io::stdin().read(&mut [0u8; 1]);
            signal.cancel();
        });
    }
    println!("READY {}", service.directory().display());
    io::stdout().flush()?;
    let result = service.serve(stop);
    // Incomplete drain is an error, but a started blocking task can still
    // own a worker. Keep the singleton until Tokio's blocking work stops.
    drop(runtime);
    result?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("local Craft service is supported on Linux only");
    std::process::exit(1);
}
