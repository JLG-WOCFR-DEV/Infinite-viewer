pub mod lease_broker;
pub mod lease_metrics;
pub mod lease_transport;
use std::cmp::Ordering;
use std::fmt;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

use atlas_native_file_id::{NativeFileIdKey, NativeFileIdKeyError};
use atlas_native_path_key::{MAX_PAYLOAD_LEN, NativePathKey, NativePathKeyError, NativePathKind};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 7;
pub const MAX_COMMAND_FRAME_BYTES: usize = 512 * 1024;
pub const MAX_EVENT_FRAME_BYTES: usize = 128 * 1024;
pub const MAX_STDERR_FRAME_BYTES: usize = 8 * 1024;
pub const MAX_PREVIEW_EDGE: u16 = 4_096;
const NATIVE_WIRE_VERSION: u8 = 1;
const MAX_NATIVE_WIRE_BLOB_LEN: usize = MAX_PAYLOAD_LEN + 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundedLine {
    EndOfInput,
    Line,
    TooLarge,
}

/// Reads one newline-delimited frame without allowing the backing buffer to exceed `maximum + 1`.
/// Oversized input is drained through its newline so the next call starts at a frame boundary.
///
/// # Errors
///
/// Returns an I/O error from the underlying buffered reader.
pub fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    buffer: &mut Vec<u8>,
    maximum: usize,
) -> io::Result<BoundedLine> {
    buffer.clear();
    let mut too_large = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(if buffer.is_empty() && !too_large {
                BoundedLine::EndOfInput
            } else if too_large {
                BoundedLine::TooLarge
            } else {
                BoundedLine::Line
            });
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let payload_len = newline.unwrap_or(available.len());
        if !too_large {
            let retained_limit = maximum.saturating_add(1);
            let remaining = retained_limit.saturating_sub(buffer.len());
            let retained = payload_len.min(remaining);
            buffer.extend_from_slice(&available[..retained]);
            too_large = buffer.len() > maximum || retained < payload_len;
        }
        let consumed = newline.map_or(available.len(), |index| index.saturating_add(1));
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(if too_large {
                BoundedLine::TooLarge
            } else {
                BoundedLine::Line
            });
        }
    }
}

/// A validated native absolute path sent only over the Rust worker transport.
///
/// It deliberately has no display string and no conversion to web-facing data. The JSON envelope
/// carries the exact bounded `IVPK` BLOB, never a lossy or UTF-8 path representation.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct NativePathWire {
    blob: Box<[u8]>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct NativeFileIdWire {
    blob: Box<[u8]>,
}

impl fmt::Debug for NativePathWire {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NativePathWire")
            .field("redacted", &true)
            .finish()
    }
}

impl fmt::Debug for NativeFileIdWire {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NativeFileIdWire")
            .field("redacted", &true)
            .finish()
    }
}

#[derive(Debug, Error)]
pub enum NativeWireError {
    #[error("native path wire is invalid")]
    Path(#[from] NativePathKeyError),
    #[error("native file identity wire is invalid")]
    FileId(#[from] NativeFileIdKeyError),
    #[error("native path wire must encode an absolute path")]
    RelativePath,
}

impl NativePathWire {
    /// Encodes an exact native absolute path for the local worker process.
    ///
    /// # Errors
    ///
    /// Returns an error for a malformed, relative, traversing, or unrepresentable native path.
    pub fn from_absolute_path(path: &Path) -> Result<Self, NativeWireError> {
        let key = NativePathKey::from_absolute_path(path)?;
        Ok(Self {
            blob: key.as_blob().into(),
        })
    }

    /// Strictly accepts the canonical bounded `IVPK` wire representation.
    ///
    /// # Errors
    ///
    /// Returns an error without embedding path data when its version, platform, kind, or payload
    /// is invalid.
    pub fn try_from_blob(blob: impl Into<Box<[u8]>>) -> Result<Self, NativeWireError> {
        let key = NativePathKey::from_blob(blob)?;
        if key.kind() != NativePathKind::Absolute {
            return Err(NativeWireError::RelativePath);
        }
        Ok(Self {
            blob: key.as_blob().into(),
        })
    }

    /// Decodes the native path only in the worker process and only on its matching platform.
    ///
    /// # Errors
    ///
    /// Returns an error when the encoded platform does not match this worker.
    pub fn to_path_buf(&self) -> Result<PathBuf, NativeWireError> {
        Ok(NativePathKey::from_blob(self.blob.clone())?.to_path_buf()?)
    }
}

impl NativeFileIdWire {
    #[must_use]
    pub fn from_key(key: &NativeFileIdKey) -> Self {
        Self {
            blob: key.as_blob().into(),
        }
    }

    /// Strictly accepts a canonical bounded `IVFI` BLOB.
    ///
    /// # Errors
    ///
    /// Returns a path-free error for malformed wire data.
    pub fn try_from_blob(blob: impl Into<Box<[u8]>>) -> Result<Self, NativeWireError> {
        let blob = blob.into();
        NativeFileIdKey::try_from_blob(&blob)?;
        Ok(Self { blob })
    }

    /// Returns the validated identity key for worker-side revalidation.
    ///
    /// # Errors
    ///
    /// Returns an error when the wire data has been corrupted after deserialization.
    pub fn to_key(&self) -> Result<NativeFileIdKey, NativeWireError> {
        Ok(NativeFileIdKey::try_from_blob(&self.blob)?)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NativeWireEnvelope {
    version: u8,
    #[serde(deserialize_with = "deserialize_bounded_blob")]
    blob: Vec<u8>,
}

fn deserialize_bounded_blob<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct BoundedBlob;
    impl<'de> serde::de::Visitor<'de> for BoundedBlob {
        type Value = Vec<u8>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a bounded native wire byte sequence")
        }

        fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            let mut blob = Vec::new();
            while let Some(byte) = sequence.next_element::<u8>()? {
                if blob.len() == MAX_NATIVE_WIRE_BLOB_LEN {
                    return Err(serde::de::Error::custom("native wire exceeds its maximum size"));
                }
                blob.push(byte);
            }
            Ok(blob)
        }

        fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            if bytes.len() > MAX_NATIVE_WIRE_BLOB_LEN {
                return Err(E::custom("native wire exceeds its maximum size"));
            }
            Ok(bytes.to_vec())
        }
    }
    deserializer.deserialize_seq(BoundedBlob)
}

impl Serialize for NativePathWire {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        NativeWireEnvelope {
            version: NATIVE_WIRE_VERSION,
            blob: self.blob.to_vec(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for NativePathWire {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let envelope = NativeWireEnvelope::deserialize(deserializer)?;
        if envelope.version != NATIVE_WIRE_VERSION {
            return Err(serde::de::Error::custom("unsupported native path wire version"));
        }
        Self::try_from_blob(envelope.blob).map_err(|_| serde::de::Error::custom("invalid native path wire"))
    }
}

impl Serialize for NativeFileIdWire {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        NativeWireEnvelope {
            version: NATIVE_WIRE_VERSION,
            blob: self.blob.to_vec(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for NativeFileIdWire {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let envelope = NativeWireEnvelope::deserialize(deserializer)?;
        if envelope.version != NATIVE_WIRE_VERSION {
            return Err(serde::de::Error::custom(
                "unsupported native file identity wire version",
            ));
        }
        Self::try_from_blob(envelope.blob)
            .map_err(|_| serde::de::Error::custom("invalid native file identity wire"))
    }
}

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
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum MediaJobKind {
    ScanMetadata,
    /// Complete oriented sRGB image for native clipboard and export operations.
    DecodeImage,
    DecodeEditedImage {
        recipe: PhotoEditRecipe,
    },
    DecodeAnimation {
        max_edge: u16,
    },
    DecodePreview {
        max_edge: u16,
    },
    BuildLod {
        edge: u16,
    },
    ExtractEmbeddedPreview {
        max_edge: u16,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaSource {
    native_path: NativePathWire,
    expected_file_id: Option<NativeFileIdWire>,
    pub expected_byte_size: Option<u64>,
    pub expected_modified_at_ms: Option<i64>,
}

impl MediaSource {
    /// Creates a worker source from a trusted local native path. This is intentionally Rust-only:
    /// frontend calls must never serialize a path to the worker transport.
    ///
    /// # Errors
    ///
    /// Returns an error when the path cannot be represented as a strict absolute native wire.
    pub fn from_absolute_path(
        path: &Path,
        expected_file_id: Option<&NativeFileIdKey>,
        expected_byte_size: Option<u64>,
        expected_modified_at_ms: Option<i64>,
    ) -> Result<Self, NativeWireError> {
        Ok(Self {
            native_path: NativePathWire::from_absolute_path(path)?,
            expected_file_id: expected_file_id.map(NativeFileIdWire::from_key),
            expected_byte_size,
            expected_modified_at_ms,
        })
    }

    #[must_use]
    pub const fn native_path(&self) -> &NativePathWire {
        &self.native_path
    }

    #[must_use]
    pub const fn expected_file_id(&self) -> Option<&NativeFileIdWire> {
        self.expected_file_id.as_ref()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct MediaJobKey {
    pub asset_id: Uuid,
    pub geometry_revision: u64,
    pub kind: MediaJobKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
    BinaryChannel,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BufferLease {
    pub lease_id: Uuid,
    pub byte_len: u64,
    #[serde(skip)]
    pub mapping_name: String,
    pub transport: LeaseTransport,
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

/// Exact GPU geometry bits and fixed-point color settings. No source or output paths.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhotoEditRecipe {
    pub quarter_turns: u8,
    pub straighten_bits: u32,
    pub crop_bits: [u32; 4],
    /// milli EV, contrast and saturation (1,000 is neutral).
    pub color: [i16; 3],
    pub frame: Option<u16>,
}

/// Contiguous, composited animation frames held in one native file lease.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnimationBufferDescriptor {
    pub width: u32,
    pub height: u32,
    pub stride_bytes: u32,
    pub frame_durations_us: Vec<u64>,
    /// None loops forever; a positive value is the total number of plays.
    pub play_count: Option<std::num::NonZeroU32>,
    pub content_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum MediaJobResult {
    Animation {
        metadata: ImageMetadata,
        animation: Box<AnimationBufferDescriptor>,
        lease: BufferLease,
    },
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorkerFailureCode {
    QueueFull,
    SourceMissing,
    SourceDenied,
    SourceChanged,
    SourceIdentityUnavailable,
    SourceNotRegular,
    SourceLimitExceeded,
    UnsupportedFormat,
    DecodeFailed,
    Io,
    InvalidRequest,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorkerProtocolErrorCode {
    InvalidCommand,
    FrameTooLarge,
    InputIo,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkerCapabilities {
    pub protocol_version: u32,
    pub capabilities: Vec<String>,
    pub max_parallel_decodes: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum WorkerCommand {
    ConfigureTransport {
        protocol_version: u32,
        configuration: lease_transport::TransportConfiguration,
    },
    GrantLease {
        grant: lease_transport::LeaseGrant,
    },
    Submit {
        job: MediaJob,
    },
    Cancel {
        job_id: Uuid,
    },
    ReleaseLease {
        lease_id: Uuid,
    },
    Ping {
        nonce: u64,
    },
    MeasureClock {
        nonce: u64,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum WorkerEvent {
    TransportReady {
        protocol_version: u32,
        transport: LeaseTransport,
    },
    LeaseRequested {
        job_id: Uuid,
    },
    LeaseAbandoned {
        lease_id: Uuid,
        transferred: bool,
    },
    /// Private evidence metadata; never projected to the chrome.
    ClockSample {
        nonce: u64,
        received_us: u64,
        sent_us: u64,
    },
    LeaseMeasured {
        job_id: Uuid,
        lease_id: Uuid,
        started_us: u64,
        optimized: bool,
    },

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
        code: WorkerFailureCode,
    },
    LeaseReleased {
        lease_id: Uuid,
    },
    Pong {
        nonce: u64,
    },
    ProtocolError {
        code: WorkerProtocolErrorCode,
    },
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::{Path, PathBuf};

    use super::{
        BoundedLine, BufferLease, ColorSpace, ImageBufferDescriptor, ImageMetadata, JobPriority,
        LeaseTransport, MediaJob, MediaJobKind, MediaJobResult, MediaSource, NativePathWire, PixelFormat,
        WorkerCommand, WorkerEvent, WorkerFailureCode, WorkerProtocolErrorCode, read_bounded_line,
    };
    use uuid::Uuid;

    #[test]
    fn public_lease_json_is_exactly_the_typescript_fixture() -> Result<(), Box<dyn std::error::Error>> {
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/public-buffer-leases.json"))?;
        let actual = [LeaseTransport::File, LeaseTransport::BinaryChannel]
            .into_iter()
            .map(|transport| {
                serde_json::to_value(BufferLease {
                    lease_id: Uuid::parse_str("00000000-0000-4000-8000-000000000001")?,
                    byte_len: 16,
                    mapping_name: "/private/never-public.rgba".to_owned(),
                    transport,
                })
                .map_err(Box::<dyn std::error::Error>::from)
            })
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(serde_json::Value::Array(actual), expected);
        Ok(())
    }

    fn test_absolute_path() -> PathBuf {
        #[cfg(windows)]
        {
            PathBuf::from(r"C:\infinite-viewer-fixture\photo.jpg")
        }
        #[cfg(not(windows))]
        {
            PathBuf::from("/library/photo.jpg")
        }
    }

    #[test]
    fn focus_jobs_sort_above_background_jobs() {
        assert!(JobPriority::Focus > JobPriority::Visible);
        assert!(JobPriority::Visible > JobPriority::Cache);
        assert!(JobPriority::Cache > JobPriority::Metadata);
    }

    #[test]
    fn bounded_reader_drains_oversized_frames_without_growing_unbounded() -> std::io::Result<()> {
        let mut reader = Cursor::new(b"123456789\nok\n".as_slice());
        let mut buffer = Vec::new();
        assert_eq!(
            read_bounded_line(&mut reader, &mut buffer, 4)?,
            BoundedLine::TooLarge
        );
        assert!(buffer.len() <= 5);
        assert_eq!(read_bounded_line(&mut reader, &mut buffer, 4)?, BoundedLine::Line);
        assert_eq!(buffer, b"ok");
        assert_eq!(
            read_bounded_line(&mut reader, &mut buffer, 4)?,
            BoundedLine::EndOfInput
        );
        Ok(())
    }

    #[test]
    fn commands_round_trip_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let source_path = test_absolute_path();
        let command = WorkerCommand::Submit {
            job: MediaJob {
                id: Uuid::new_v4(),
                asset_id: Uuid::new_v4(),
                priority: JobPriority::Visible,
                geometry_revision: 0,
                source: MediaSource::from_absolute_path(&source_path, None, Some(42), Some(123))?,
                kind: MediaJobKind::DecodePreview { max_edge: 320 },
            },
        };
        let encoded = serde_json::to_string(&command)?;
        let decoded: WorkerCommand = serde_json::from_str(&encoded)?;
        assert_eq!(decoded, command);
        assert!(!encoded.contains(&source_path.display().to_string()));
        assert!(encoded.contains("nativePath"));
        Ok(())
    }

    #[test]
    fn native_path_wire_rejects_relative_or_malformed_json() -> Result<(), Box<dyn std::error::Error>> {
        assert!(NativePathWire::from_absolute_path(Path::new("relative.png")).is_err());
        let source = MediaSource::from_absolute_path(&test_absolute_path(), None, None, None)?;
        let mut encoded = serde_json::to_value(source)?;
        encoded["nativePath"]["blob"] = serde_json::json!([1, 2, 3]);
        let malformed = serde_json::from_value::<MediaSource>(encoded);
        assert!(malformed.is_err());
        Ok(())
    }

    #[test]
    fn worker_failures_expose_only_stable_codes() -> Result<(), Box<dyn std::error::Error>> {
        let failed = serde_json::to_value(WorkerEvent::JobFailed {
            job_id: Uuid::nil(),
            retryable: false,
            code: WorkerFailureCode::SourceIdentityUnavailable,
        })?;
        assert_eq!(failed["code"], "sourceIdentityUnavailable");
        assert!(failed.get("message").is_none());

        let protocol = serde_json::to_value(WorkerEvent::ProtocolError {
            code: WorkerProtocolErrorCode::InvalidCommand,
        })?;
        assert_eq!(protocol["code"], "invalidCommand");
        assert!(protocol.get("message").is_none());
        Ok(())
    }

    #[test]
    fn worker_events_expose_camel_case_job_asset_and_lease_ids() -> Result<(), Box<dyn std::error::Error>> {
        let job_id = Uuid::nil();
        let asset_id = Uuid::from_u128(1);
        let lease_id = Uuid::from_u128(2);
        let finished = serde_json::to_value(WorkerEvent::JobFinished {
            job_id,
            asset_id,
            result: MediaJobResult::Preview {
                metadata: ImageMetadata {
                    media_type: "image/png".to_owned(),
                    source_width: 1,
                    source_height: 1,
                    display_width: 1,
                    display_height: 1,
                    orientation: 1,
                    byte_size: 1,
                    modified_at_ms: None,
                },
                image: ImageBufferDescriptor {
                    width: 1,
                    height: 1,
                    stride_bytes: 4,
                    pixel_format: PixelFormat::Rgba8Unorm,
                    color_space: ColorSpace::Srgb,
                    content_hash: "blake3:test".to_owned(),
                },
                lease: BufferLease {
                    lease_id,
                    byte_len: 4,
                    mapping_name: String::new(),
                    transport: LeaseTransport::File,
                },
            },
        })?;
        assert_eq!(finished["type"], "jobFinished");
        assert_eq!(finished["jobId"], job_id.to_string());
        assert_eq!(finished["assetId"], asset_id.to_string());
        assert_eq!(finished["result"]["lease"]["leaseId"], lease_id.to_string());
        assert!(finished.get("job_id").is_none());
        assert!(finished.get("asset_id").is_none());

        let released = serde_json::to_value(WorkerEvent::LeaseReleased { lease_id })?;
        assert_eq!(released["leaseId"], lease_id.to_string());
        assert!(released.get("lease_id").is_none());

        let decoded = serde_json::from_value::<WorkerEvent>(serde_json::json!({
            "type": "jobStarted",
            "jobId": job_id,
            "assetId": asset_id
        }))?;
        assert_eq!(decoded, WorkerEvent::JobStarted { job_id, asset_id });
        Ok(())
    }
}
