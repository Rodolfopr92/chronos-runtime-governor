//! Bounded inspection of raw Internet messages, without writing attachments.
use crate::{MAX_BYTES, check_file, failed, read_bounded};
use chronos_core::governor::CooperativeJob;
use chronos_core::{ChronosError, ChronosResult, WorkspaceOperation, WorkspaceRuntime};
use std::fs::File;

#[derive(Debug, PartialEq, Eq)]
pub struct MailProfile {
    pub input_bytes: usize,
    pub leaf_parts: usize,
    pub decoded_bytes: usize,
    /// Named or explicitly marked attachment leaves, including named inline
    /// resources. This is a routing hint, not a security classification.
    pub attachment_candidates: usize,
    pub attachment_bytes: usize,
}

/// The caller must authorize and open the message file at its start.
/// No message contents, subjects, filenames or credentials are returned.
pub fn submit_mail_profile(
    runtime: &WorkspaceRuntime,
    file: File,
) -> ChronosResult<CooperativeJob<MailProfile>> {
    check_file(&file)?;
    runtime.submit_blocking(WorkspaceOperation::AttachmentProcessing, 64, move |token| {
        profile_mail(file, &token)
    })
}

/// Trusted in-process worker entry point; use isolated adapter for external inputs.
pub fn profile_mail(
    mut file: File,
    token: &tokio_util::sync::CancellationToken,
) -> ChronosResult<MailProfile> {
    check_file(&file)?;
    let bytes = read_bounded(&mut file, token)?;
    if token.is_cancelled() {
        return Err(ChronosError::Cancelled);
    }
    let limits = craft_mime::Limits {
        max_input: MAX_BYTES,
        max_header_fields: 64,
        max_header_value: 4 * 1024,
        max_header_block: 32 * 1024,
        max_depth: 12,
        max_parts: chronos_client::MAX_MAIL_PARTS,
        max_decoded: MAX_BYTES,
        ..craft_mime::Limits::default()
    };
    let message = craft_mime::parse(&bytes, &limits);
    if token.is_cancelled() {
        return Err(ChronosError::Cancelled);
    }
    if message.truncated {
        return Err(failed("MIME parser limit exceeded"));
    }
    let mut result = MailProfile {
        input_bytes: bytes.len(),
        leaf_parts: 0,
        decoded_bytes: 0,
        attachment_candidates: 0,
        attachment_bytes: 0,
    };
    for part in message.root.leaves() {
        if token.is_cancelled() {
            return Err(ChronosError::Cancelled);
        }
        let size = part.data().len();
        result.leaf_parts += 1;
        result.decoded_bytes += size;
        if part.disposition().value.eq_ignore_ascii_case("attachment") || part.file_name().is_some()
        {
            result.attachment_candidates += 1;
            result.attachment_bytes += size;
        }
    }
    Ok(result)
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

    #[tokio::test]
    async fn profiles_decoded_attachment_without_exposing_name() {
        let runtime =
            WorkspaceRuntime::new(Governor::default(), WorkspaceLimits::default()).unwrap();
        let data = concat!(
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/mixed; boundary=x\r\n\r\n",
            "--x\r\nContent-Type: text/plain\r\n\r\nhello\r\n",
            "--x\r\nContent-Type: application/octet-stream\r\n",
            "Content-Disposition: attachment; filename=../../secret\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\nYWJj\r\n--x--\r\n",
        );
        let profile = submit_mail_profile(&runtime, input(data.as_bytes()))
            .unwrap()
            .wait()
            .await
            .unwrap()
            .output;
        assert_eq!(profile.leaf_parts, 2);
        assert_eq!(profile.attachment_candidates, 1);
        assert_eq!(profile.attachment_bytes, 3);
        assert_eq!(runtime.capacity().available_memory_mb, 512);
    }

    #[tokio::test]
    async fn refuses_truncated_message() {
        let runtime =
            WorkspaceRuntime::new(Governor::default(), WorkspaceLimits::default()).unwrap();
        let mut data = "X-Example: x\r\n".repeat(70);
        data.push_str("\r\nhello");
        let result = submit_mail_profile(&runtime, input(data.as_bytes()))
            .unwrap()
            .wait()
            .await;
        assert!(result.is_err());
        assert_eq!(runtime.capacity().available_slots, 8);
    }

    #[tokio::test]
    async fn mail_and_indexing_work_compete_for_the_same_reservations() {
        let runtime = WorkspaceRuntime::new(
            Governor::default(),
            WorkspaceLimits {
                max_outstanding: 2,
                memory_budget_mb: 100,
            },
        )
        .unwrap();
        let (release, held) = tokio::sync::oneshot::channel::<()>();
        let job = runtime
            .submit(WorkspaceOperation::Indexing, 48, |_| async move {
                held.await.unwrap();
                Ok(())
            })
            .unwrap();
        assert!(submit_mail_profile(&runtime, input(b"\r\nhello")).is_err());
        release.send(()).unwrap();
        job.wait().await.unwrap();
        let result = submit_mail_profile(&runtime, input(b"\r\nhello"))
            .unwrap()
            .wait()
            .await
            .unwrap();
        assert_eq!(result.output.leaf_parts, 1);
        assert_eq!(runtime.capacity().available_memory_mb, 100);
    }

    #[tokio::test]
    async fn shared_budget_applies_to_mail() {
        let runtime = WorkspaceRuntime::new(
            Governor::default(),
            WorkspaceLimits {
                max_outstanding: 2,
                memory_budget_mb: 63,
            },
        )
        .unwrap();
        assert!(submit_mail_profile(&runtime, input(b"\r\nhello")).is_err());
        assert_eq!(runtime.capacity().available_slots, 2);
    }
}
