//! Small native Chronos protocol client. No parser, Tokio, GUI or core dependency.
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Csv,
    Mail,
    #[cfg(feature = "ooxml")]
    Ooxml,
}

impl Operation {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Mail => "mail",
            #[cfg(feature = "ooxml")]
            Self::Ooxml => "ooxml",
        }
    }
}

pub const MAX_INPUT: u64 = 8 * 1024 * 1024;
pub const MAX_LINE: usize = 256;
pub const MAX_CSV_RECORDS: usize = 100_000;
pub const MAX_CSV_FIELDS: usize = 256;
pub const MAX_MAIL_PARTS: usize = 128;
pub const MAX_OOXML_ENTRIES: u64 = 256;
pub const MAX_OOXML_EXPANDED: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfficeKind {
    Docx,
    Xlsx,
    Pptx,
}

impl OfficeKind {
    pub const fn from_wire(value: u64) -> Option<Self> {
        match value {
            1 => Some(Self::Docx),
            2 => Some(Self::Xlsx),
            3 => Some(Self::Pptx),
            _ => None,
        }
    }

    pub const fn wire(self) -> u8 {
        match self {
            Self::Docx => 1,
            Self::Xlsx => 2,
            Self::Pptx => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Profile {
    Csv {
        bytes: u64,
        records: u64,
        max_fields: u64,
        delimiter: char,
    },
    #[cfg(feature = "ooxml")]
    Ooxml {
        bytes: u64,
        entries: u64,
        uncompressed_bytes: u64,
        kind: OfficeKind,
    },
    Mail {
        bytes: u64,
        leaf_parts: u64,
        decoded_bytes: u64,
        attachments: u64,
        attachment_bytes: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Accepted(String),
    Pending(String),
    Completed(String, Profile),
    Cancelled(String),
    Failed(String, Failure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    QueueTimeout,
    WorkerCpuBudgetExceeded,
    WorkerWallDeadlineExceeded,
    Execution,
    Internal,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub csv: bool,
    pub mail: bool,
    pub monitor: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub name: String,
    pub available_slots: u64,
    pub available_memory_mib: u64,
    pub session_active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub available_slots: u64,
    pub available_memory_mib: u64,
    pub completed: u64,
    pub failed: u64,
    pub cancelled: u64,
    pub timed_out: u64,
    pub applications: Vec<Application>,
}

/// Reservation statistics, not job completion or measured resource usage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdmissionMetrics {
    pub waiting: u64,
    pub admitted: u64,
    pub rejected: u64,
    pub timed_out: u64,
    pub abandoned: u64,
    pub peak_waiting: u64,
    pub max_wait_usec: u64,
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Protocol,
    InvalidInput,
    Rejected(Rejection),
    Deadline,
    Cancelled,
    /// A submitted job may have executed; never retry automatically.
    OutcomeUnknown,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    Auth,
    Unsupported,
    Busy,
    Input,
    Shutdown,
    Deadline,
    StorageFull,
    Other,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Do not echo wire contents, credential paths, or raw service messages.
        match self {
            Self::Io(_) => f.write_str("Chronos transport unavailable"),
            Self::Protocol => f.write_str("invalid Chronos protocol response"),
            Self::InvalidInput => f.write_str("invalid Chronos client input"),
            Self::Rejected(reason) => write!(f, "Chronos rejected request: {reason:?}"),
            Self::Deadline => f.write_str("Chronos client deadline"),
            Self::Cancelled => f.write_str("Chronos client cancelled"),
            Self::OutcomeUnknown => {
                f.write_str("Chronos job outcome unknown; do not automatically retry")
            }
            Self::Finished => f.write_str("Chronos job already terminal"),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Whether a cancellation control reached the local socket, not an acknowledgement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelRequest {
    Sent,
    DeliveryUnknown,
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{BackgroundJob, Client, Job};
