use chronos_core::{Governor, WorkspaceLimits, WorkspaceRuntime};
use chronos_craft::submit_csv_profile;
use std::fs::File;
use std::io;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "provide one UTF-8 CSV file"))?;
    let governor = Governor::default();
    let runtime = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default())?;
    let job = submit_csv_profile(&runtime, File::open(path)?)?;
    let result = job.wait().await?;
    println!("job {}: {:?}", result.job_id, result.output);
    println!("remaining reservations: {:?}", runtime.capacity());
    println!("completed: {}", governor.snapshot().await.total_completed);
    Ok(())
}
