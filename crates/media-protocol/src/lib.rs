use std::cmp::Ordering;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum JobPriority {
    Focus,
    Visible,
    Overscan,
    Predicted,
    Cache,
    Metadata,
}

impl JobPriority {
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::Focus => 5,
            Self::Visible => 4,
            Self::Overscan => 3,
            Self::Predicted => 2,
            Self::Cache => 1,
            Self::Metadata => 0,
        }
    }
}

impl Ord for JobPriority {
    fn cmp(&self, other: &Self) -> Ordering {
        self.rank().cmp(&other.rank())
    }
}

impl PartialOrd for JobPriority {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum MediaJobKind {
    ScanMetadata,
    DecodePreview { max_edge: u16 },
    BuildLod { edge: u16 },
    ExtractEmbeddedPreview { max_edge: u16 },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct MediaSource {
    pub path: String,
    pub expected_byte_size: Option<u64>,
    pub expected_modified_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct MediaJobKey {
    pub asset_id: Uuid,
    pub geometry_revision: u64,
    pub kind: MediaJobKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediaJob {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub priority: JobPriority,
    pub geometry_revision: u64,
    pub source: MediaSource,
    pub kind: MediaJobKind,
}

impl MediaJob {
    #[must_use]
    pub fn key(&self) -> MediaJobKey {
        MediaJobKey {
            asset_id: self.asset_id,
            geometry_revision: self.geometry_revision,
            kind: self.kind.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LeaseTransport {
    File,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BufferLease {
    pub lease_id: Uuid,
    pub byte_len: u64,
    pub mapping_name: String,
    pub transport: LeaseTransport,
    pub checksum_blake3: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PixelFormat {
    Rgba8Unorm,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ColorSpace {
    Srgb,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImageMetadata {
    pub media_type: String,
    pub source_width: u32,
    pub source_height: u32,
    pub display_width: u32,
    pub display_height: u32,
    pub orientation: u8,
    pub byte_size: u64,
    pub modified_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImageBufferDescriptor {
    pub width: u32,
    pub height: u32,
    pub stride_bytes: u32,
    pub pixel_format: PixelFormat,
    pub color_space: ColorSpace,
    pub content_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum MediaJobResult {
    Metadata {
        metadata: ImageMetadata,
    },
    Preview {
        metadata: ImageMetadata,
        image: ImageBufferDescriptor,
        lease: BufferLease,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorkerHealth {
    Starting,
    Ready,
    Busy,
    Degraded,
    Crashed,
    Restarting,
    Stopping,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkerCapabilities {
    pub protocol_version: u32,
    pub capabilities: Vec<String>,
    pub max_parallel_decodes: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WorkerCommand {
    Submit { job: MediaJob },
    Cancel { job_id: Uuid },
    ReleaseLease { lease_id: Uuid },
    Ping { nonce: u64 },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WorkerEvent {
    Hello {
        health: WorkerHealth,
        capabilities: WorkerCapabilities,
    },
    HealthChanged {
        health: WorkerHealth,
    },
    Heartbeat {
        sequence: u64,
        uptime_ms: u64,
        queued_jobs: usize,
        active_jobs: usize,
    },
    JobStarted {
        job_id: Uuid,
        asset_id: Uuid,
    },
    JobFinished {
        job_id: Uuid,
        asset_id: Uuid,
        result: MediaJobResult,
    },
    JobCancelled {
        job_id: Uuid,
    },
    JobFailed {
        job_id: Uuid,
        retryable: bool,
        message: String,
    },
    LeaseReleased {
        lease_id: Uuid,
    },
    Pong {
        nonce: u64,
    },
    ProtocolError {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::{JobPriority, MediaJob, MediaJobKind, MediaSource, WorkerCommand};
    use uuid::Uuid;

    #[test]
    fn focus_jobs_sort_above_background_jobs() {
        assert!(JobPriority::Focus > JobPriority::Visible);
        assert!(JobPriority::Visible > JobPriority::Cache);
        assert!(JobPriority::Cache > JobPriority::Metadata);
    }

    #[test]
    fn commands_round_trip_through_json() -> Result<(), serde_json::Error> {
        let command = WorkerCommand::Submit {
            job: MediaJob {
                id: Uuid::new_v4(),
                asset_id: Uuid::new_v4(),
                priority: JobPriority::Visible,
                geometry_revision: 0,
                source: MediaSource {
                    path: "/library/photo.jpg".to_owned(),
                    expected_byte_size: Some(42),
                    expected_modified_at_ms: Some(123),
                },
                kind: MediaJobKind::DecodePreview { max_edge: 320 },
            },
        };
        let encoded = serde_json::to_string(&command)?;
        let decoded: WorkerCommand = serde_json::from_str(&encoded)?;
        assert_eq!(decoded, command);
        Ok(())
    }
}
