//! Messages between the host and the decode worker: one JSON object per line, on the worker's stdin and stdout. They
//! never carry pixels.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Bumped on any change to these messages or to the region layout.
pub const PROTOCOL_VERSION: u32 = 2;

/// The right to fill one named slot, once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub slot: u8,
    /// Never repeats within a session.
    pub generation: u64,
}

/// From the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "command")]
pub enum Command {
    Decode {
        job: u64,
        lease: Lease,
        path: PathBuf,
        max_pixels: u64,
        /// Optional thumbnail longest-edge cap; when set, the worker uses the fast thumbnail path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_edge: Option<u32>,
    },
    /// The host no longer wants `job`. The worker answers [`Event::Cancelled`] when it gave the job up, or the
    /// job's own answer when it was too late; a job it does not know is ignored.
    Cancel {
        job: u64,
    },
    Shutdown,
}

/// From the worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "event")]
pub enum Event {
    Ready {
        protocol: u32,
        session: u64,
    },
    Decoded {
        job: u64,
        lease: Lease,
        /// The region's total size, which the host checks against the header and the mapping.
        byte_len: u64,
    },
    Failed {
        job: u64,
        lease: Lease,
        message: String,
    },
    /// The job was given up at the host's request, and left no region.
    Cancelled {
        job: u64,
        lease: Lease,
    },
}
