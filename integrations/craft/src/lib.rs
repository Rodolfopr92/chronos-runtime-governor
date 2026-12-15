//! A native, bounded CSV inspection adapter using the real Craft parser.
#![forbid(unsafe_code)]

use chronos_core::governor::CooperativeJob;
use chronos_core::{ChronosError, ChronosResult, WorkspaceOperation, WorkspaceRuntime};
use std::fs::File;
use std::io::Read;
use tokio_util::sync::CancellationToken;

#[cfg(target_os = "linux")]
mod cgroup;
#[cfg(target_os = "linux")]
pub mod host;
#[cfg(target_os = "linux")]
pub mod isolated;
pub mod mime;
#[cfg(target_os = "linux")]
mod profiles;
#[cfg(target_os = "linux")]
pub mod service;

const MAX_BYTES: usize = chronos_client::MAX_INPUT as usize;
const MAX_RECORDS: usize = chronos_client::MAX_CSV_RECORDS;
const MAX_FIELDS: usize = chronos_client::MAX_CSV_FIELDS;

/// A summary, not a retained copy of the input or a database write.
#[derive(Debug, PartialEq, Eq)]
pub struct CsvProfile {
    pub bytes: usize,
    pub records: usize,
    pub max_fields: usize,
    pub delimiter: char,
}

fn failed(message: &str) -> ChronosError {
    ChronosError::WorkloadFailed(message.into())
}

fn check_file(file: &File) -> ChronosResult<()> {
    let meta = file
        .metadata()
        .map_err(|_| failed("cannot inspect input file"))?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err(failed("input is not a bounded regular file"));
    }
    Ok(())
}

fn read_bounded(file: &mut File, token: &CancellationToken) -> ChronosResult<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buf = [0_u8; 16 * 1024];
    loop {
        if token.is_cancelled() {
            return Err(ChronosError::Cancelled);
        }
        let n = file
            .read(&mut buf)
            .map_err(|_| failed("cannot read input"))?;
        if n == 0 {
            break;
        }
        if n > MAX_BYTES - bytes.len() {
            return Err(failed("input exceeds byte limit"));
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    Ok(bytes)
}

/// The caller must authorize and open the regular file first. No paths, shell
/// commands or arbitrary parser options cross this adapter's boundary.
/// Input and per-record limits are hard logical caps. The reservation is an
/// estimate, not an OS-enforced memory ceiling.
pub fn submit_csv_profile(
    runtime: &WorkspaceRuntime,
    file: File,
) -> ChronosResult<CooperativeJob<CsvProfile>> {
    check_file(&file)?;
    // Reserve against the maximum, not initial metadata: a file may grow.
    // Allow for input, decoded data, per-field allocations and parser scratch.
    runtime.submit_blocking(WorkspaceOperation::Indexing, 48, move |token| {
        profile_csv(file, &token)
    })
}

/// Trusted in-process worker entry point; use isolated adapter for external inputs.
pub fn profile_csv(
    mut file: File,
    token: &tokio_util::sync::CancellationToken,
) -> ChronosResult<CsvProfile> {
    check_file(&file)?;
    let bytes = read_bounded(&mut file, token)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| failed("CSV must be UTF-8"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let delimiter = char::from(craft_csv::sniff_csv_delimiter(text, '"'));
    let mut records = 0;
    let mut max_fields = 0;
    let mut problem = None;
    craft_csv::parse_records(text, delimiter, '"', MAX_FIELDS + 1, |row| {
        if token.is_cancelled() {
            problem = Some(ChronosError::Cancelled);
            return false;
        }
        if records == MAX_RECORDS || row.len() > MAX_FIELDS {
            problem = Some(failed("CSV record or field limit exceeded"));
            return false;
        }
        records += 1;
        max_fields = max_fields.max(row.len());
        true
    });
    if let Some(error) = problem {
        return Err(error);
    }
    if token.is_cancelled() {
        return Err(ChronosError::Cancelled);
    }
    Ok(CsvProfile {
        bytes: bytes.len(),
        records,
        max_fields,
        delimiter,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chronos_core::{Governor, WorkspaceLimits};
    use std::io::{Seek, Write};

    fn input(data: &[u8]) -> File {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(data).unwrap();
        file.rewind().unwrap();
        file
    }

    fn runtime() -> WorkspaceRuntime {
        WorkspaceRuntime::new(Governor::default(), WorkspaceLimits::default()).unwrap()
    }

    #[tokio::test]
    async fn profiles_quoted_multiline_records() {
        let runtime = runtime();
        let job = submit_csv_profile(&runtime, input(b"name,note\nAda,\"a\nb\"\n")).unwrap();
        let result = job.wait().await.unwrap().output;
        assert_eq!(result.records, 2);
        assert_eq!(result.max_fields, 2);
        assert_eq!(result.delimiter, ',');
        assert_eq!(runtime.capacity().available_memory_mb, 512);
    }

    #[tokio::test]
    async fn rejects_excess_fields_and_recovers_budget() {
        let runtime = runtime();
        let row = ",".repeat(MAX_FIELDS);
        let job = submit_csv_profile(&runtime, input(row.as_bytes())).unwrap();
        assert!(job.wait().await.is_err());
        assert_eq!(runtime.capacity().available_memory_mb, 512);
    }

    #[tokio::test]
    async fn rejects_oversize_before_admission() {
        let runtime = runtime();
        let file = tempfile::tempfile().unwrap();
        file.set_len(MAX_BYTES as u64 + 1).unwrap();
        assert!(submit_csv_profile(&runtime, file).is_err());
        assert_eq!(runtime.capacity().available_slots, 8);
    }

    #[tokio::test]
    async fn rejects_invalid_utf8() {
        let runtime = runtime();
        let job = submit_csv_profile(&runtime, input(&[0xff])).unwrap();
        assert!(job.wait().await.is_err());
    }

    #[tokio::test]
    async fn refuses_insufficient_budget() {
        let runtime = WorkspaceRuntime::new(
            Governor::default(),
            WorkspaceLimits {
                max_outstanding: 1,
                memory_budget_mb: 47,
            },
        )
        .unwrap();
        assert!(submit_csv_profile(&runtime, input(b"a,b")).is_err());
        assert_eq!(runtime.capacity().available_slots, 1);
    }
}
