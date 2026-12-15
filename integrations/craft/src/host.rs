//! Native host facade for explicit, finite Craft operations.
//! Do not substitute this for craft_host::Jobs or expose it as remote IPC.
use crate::isolated::IsolatedCraft;
use crate::{CsvProfile, mime::MailProfile};
use chronos_core::governor::CooperativeJob;
use chronos_core::{ChronosResult, WorkspaceCapacity, WorkspaceLimits, WorkspaceRuntime};
use std::fs::File;
use std::path::Path;
use tokio::runtime::Handle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    ProfileCsv,
    ProfileMail,
    ProfileOoxml,
}

#[derive(Debug)]
pub enum Profile {
    Csv(CsvProfile),
    Mail(MailProfile),
    Ooxml(crate::isolated::OfficeProfile),
}

#[derive(Debug)]
pub struct Completed {
    pub job_id: String,
    pub profile: Profile,
}

enum InnerJob {
    Csv(CooperativeJob<CsvProfile>),
    Mail(CooperativeJob<MailProfile>),
    Ooxml(CooperativeJob<crate::isolated::OfficeProfile>),
}

/// An owned observation of a governor job, not a remote authorization token.
/// Dropping the observer does not cancel work. Explicit cancellation is needed.
pub struct HostJob(InnerJob);

impl HostJob {
    pub fn id(&self) -> String {
        match &self.0 {
            InnerJob::Csv(job) => job.id().to_string(),
            InnerJob::Mail(job) => job.id().to_string(),
            InnerJob::Ooxml(job) => job.id().to_string(),
        }
    }

    pub fn cancel(&self) {
        match &self.0 {
            InnerJob::Csv(job) => job.cancel(),
            InnerJob::Mail(job) => job.cancel(),
            InnerJob::Ooxml(job) => job.cancel(),
        }
    }

    pub(crate) fn cancellation_token(&self) -> tokio_util::sync::CancellationToken {
        match &self.0 {
            InnerJob::Csv(job) => job.cancellation_token(),
            InnerJob::Mail(job) => job.cancellation_token(),
            InnerJob::Ooxml(job) => job.cancellation_token(),
        }
    }

    pub async fn wait(self) -> ChronosResult<Completed> {
        match self.0 {
            InnerJob::Csv(job) => {
                let result = job.wait().await?;
                Ok(Completed {
                    job_id: result.job_id.to_string(),
                    profile: Profile::Csv(result.output),
                })
            }
            InnerJob::Ooxml(job) => {
                let result = job.wait().await?;
                Ok(Completed {
                    job_id: result.job_id.to_string(),
                    profile: Profile::Ooxml(result.output),
                })
            }
            InnerJob::Mail(job) => {
                let result = job.wait().await?;
                Ok(Completed {
                    job_id: result.job_id.to_string(),
                    profile: Profile::Mail(result.output),
                })
            }
        }
    }
}

/// One trusted host owns the Governor and workspace. Each application receives
/// a scoped clone, a host-owned runtime handle, and a fixed installed worker.
/// No editor runtime, credentials, path lookup, or network transport is assumed.
#[derive(Clone)]
pub struct CraftHost {
    runtime: Handle,
    workspace: WorkspaceRuntime,
    worker: IsolatedCraft,
}

impl CraftHost {
    pub fn new(
        runtime: Handle,
        authority: &WorkspaceRuntime,
        application_id: &str,
        quota: WorkspaceLimits,
        installed_worker: &Path,
    ) -> ChronosResult<Self> {
        let worker = IsolatedCraft::new(installed_worker)?;
        Self::with_worker(runtime, authority, application_id, quota, worker)
    }

    /// Requires Linux namespaces; no fallback to the trusted-worker mode.
    pub fn sandboxed(
        runtime: Handle,
        authority: &WorkspaceRuntime,
        application_id: &str,
        quota: WorkspaceLimits,
        installed_worker: &Path,
        cgroup_parent: &Path,
    ) -> ChronosResult<Self> {
        let worker = IsolatedCraft::sandboxed(installed_worker, cgroup_parent)?;
        Self::with_worker(runtime, authority, application_id, quota, worker)
    }

    fn with_worker(
        runtime: Handle,
        authority: &WorkspaceRuntime,
        application_id: &str,
        quota: WorkspaceLimits,
        worker: IsolatedCraft,
    ) -> ChronosResult<Self> {
        let workspace = authority.client(application_id, quota)?;
        Ok(Self {
            runtime,
            workspace,
            worker,
        })
    }

    pub const fn operations(&self) -> &'static [Operation] {
        &[Operation::ProfileCsv, Operation::ProfileMail]
    }

    pub fn capacity(&self) -> WorkspaceCapacity {
        self.workspace.capacity()
    }

    /// Bounded FIFO admission for a service session. No UI-thread blocking.
    pub async fn submit_fair(
        &self,
        operation: Operation,
        file: File,
        timeout: std::time::Duration,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> ChronosResult<HostJob> {
        match operation {
            Operation::ProfileOoxml => self
                .worker
                .ooxml_fair(&self.workspace, file, timeout, cancel)
                .await
                .map(|job| HostJob(InnerJob::Ooxml(job))),
            Operation::ProfileCsv => self
                .worker
                .csv_fair(&self.workspace, file, timeout, cancel)
                .await
                .map(|job| HostJob(InnerJob::Csv(job))),
            Operation::ProfileMail => self
                .worker
                .mail_fair(&self.workspace, file, timeout, cancel)
                .await
                .map(|job| HostJob(InnerJob::Mail(job))),
        }
    }

    /// Synchronous admission from a native UI callback is supported. The enter
    /// guard is scoped to submission; no await or blocking wait occurs here.
    /// Caller must authorize the already-open regular file at byte zero.
    pub fn submit(&self, operation: Operation, file: File) -> ChronosResult<HostJob> {
        let _context = self.runtime.enter();
        match operation {
            Operation::ProfileOoxml => Err(chronos_core::ChronosError::WorkloadFailed(
                "OOXML requires strict fair admission".into(),
            )),
            Operation::ProfileCsv => self
                .worker
                .csv(&self.workspace, file)
                .map(|job| HostJob(InnerJob::Csv(job))),
            Operation::ProfileMail => self
                .worker
                .mail(&self.workspace, file)
                .map(|job| HostJob(InnerJob::Mail(job))),
        }
    }
}
