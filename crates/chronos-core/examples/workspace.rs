use chronos_core::{ChronosError, Governor, WorkspaceLimits, WorkspaceOperation, WorkspaceRuntime};

#[tokio::main]
async fn main() -> Result<(), ChronosError> {
    let governor = Governor::default();
    let runtime = WorkspaceRuntime::new(governor.clone(), WorkspaceLimits::default())?;
    // A real bounded computation, not a simulated sleep. Replace the input
    // with a document parser or attachment reader in the consuming service.
    let input = b"Astra workspace document\nwith three lines\nand a final line";
    let job = runtime.submit_blocking(WorkspaceOperation::Indexing, 8, move |token| {
        let mut lines = 0;
        for line in input.split(|byte| *byte == b'\n') {
            if token.is_cancelled() {
                return Err(ChronosError::Cancelled);
            }
            if !line.is_empty() {
                lines += 1;
            }
        }
        Ok(lines)
    })?;
    let result = job.wait().await?;
    println!("job {}: {} indexed lines", result.job_id, result.output);
    println!("workspace capacity: {:?}", runtime.capacity());
    println!(
        "completed jobs: {}",
        governor.snapshot().await.total_completed
    );
    Ok(())
}
