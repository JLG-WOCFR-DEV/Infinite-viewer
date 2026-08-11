//! Strict binary protocol for the private file-type detection sidecar.
//!
//! Frames use a little-endian `u32` length prefix followed by a fixed-layout payload. Native paths
//! and file identities remain opaque validated blobs and are never rendered or logged.

#![deny(missing_docs)]

use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use atlas_native_file_id::{MAX_NATIVE_FILE_ID_BLOB_LEN, NativeFileIdKey};
use atlas_native_path_key::{MAX_PAYLOAD_LEN, NativePathKey, NativePathKind};
use thiserror::Error;
use uuid::Uuid;

const MAGIC: [u8; 4] = *b"IVFT";
/// Current private sidecar protocol version.
pub const PROTOCOL_VERSION: u16 = 1;
/// Maximum payload accepted after the four-byte frame prefix.
pub const MAX_FRAME_BYTES: usize = 160 * 1024;
/// Maximum ASCII bytes in one output text field.
pub const MAX_TEXT_BYTES: usize = 255;
/// Maximum alternative extensions in one response.
pub const MAX_EXTENSIONS: usize = 16;
/// Maximum ASCII bytes in one extension.
pub const MAX_EXTENSION_BYTES: usize = 32;
/// Denominator and maximum of an exact confidence score.
pub const MAX_SCORE_PARTS: u32 = 1_000_000;
const MAX_NATIVE_PATH_BLOB_LEN: usize = MAX_PAYLOAD_LEN + 12;
const KIND_DETECT: u8 = 1;
const KIND_SHUTDOWN: u8 = 2;
const KIND_DETECTED: u8 = 0x81;
const KIND_FAILED: u8 = 0x82;
const KIND_SHUTDOWN_ACK: u8 = 0x83;

/// Validated absolute `IVPK` capability carried only between native processes.
#[derive(Clone, Eq, PartialEq)]
pub struct NativePathWire {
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

impl NativePathWire {
    /// Encodes a current-platform absolute path.
    ///
    /// # Errors
    ///
    /// Returns a redacted contract error for a malformed or non-absolute path.
    pub fn from_absolute_path(path: &Path) -> Result<Self, ProtocolError> {
        Self::try_from_blob(NativePathKey::from_absolute_path(path)?.as_blob())
    }

    /// Strictly validates an opaque canonical `IVPK` blob.
    ///
    /// # Errors
    ///
    /// Returns a redacted contract error for malformed, oversized, or relative input.
    pub fn try_from_blob(blob: impl AsRef<[u8]>) -> Result<Self, ProtocolError> {
        let blob = blob.as_ref();
        if blob.len() > MAX_NATIVE_PATH_BLOB_LEN {
            return Err(ProtocolError::InvalidNativeWire);
        }
        let key = NativePathKey::from_blob(Box::<[u8]>::from(blob))?;
        if key.kind() != NativePathKind::Absolute {
            return Err(ProtocolError::InvalidNativeWire);
        }
        Ok(Self {
            blob: key.as_blob().into(),
        })
    }

    /// Decodes the capability only on its matching native platform.
    ///
    /// # Errors
    ///
    /// Returns a redacted contract error on a platform mismatch or corrupted input.
    pub fn to_path_buf(&self) -> Result<PathBuf, ProtocolError> {
        Ok(NativePathKey::from_blob(self.blob.clone())?.to_path_buf()?)
    }
}

/// Exact expected source evidence carried with a detection request.
#[derive(Clone, Eq, PartialEq)]
pub struct SourceFingerprintWire {
    file_id: NativeFileIdKey,
    byte_size: u64,
    modified_seconds: i64,
    modified_nanoseconds: u32,
}

impl fmt::Debug for SourceFingerprintWire {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceFingerprintWire")
            .field("redacted", &true)
            .finish()
    }
}

impl SourceFingerprintWire {
    /// Creates exact file identity, size, and modification-time evidence.
    ///
    /// # Errors
    ///
    /// Returns an error when nanoseconds are outside their native range.
    pub fn new(
        file_id: NativeFileIdKey,
        byte_size: u64,
        modified_seconds: i64,
        modified_nanoseconds: u32,
    ) -> Result<Self, ProtocolError> {
        if modified_nanoseconds >= 1_000_000_000 {
            return Err(ProtocolError::InvalidNativeWire);
        }
        Ok(Self {
            file_id,
            byte_size,
            modified_seconds,
            modified_nanoseconds,
        })
    }

    /// Returns the expected native file identity.
    #[must_use]
    pub const fn file_id(&self) -> &NativeFileIdKey {
        &self.file_id
    }

    /// Returns the expected file size.
    #[must_use]
    pub const fn byte_size(&self) -> u64 {
        self.byte_size
    }

    /// Returns whole seconds of the expected modification time.
    #[must_use]
    pub const fn modified_seconds(&self) -> i64 {
        self.modified_seconds
    }

    /// Returns subsecond nanoseconds of the expected modification time.
    #[must_use]
    pub const fn modified_nanoseconds(&self) -> u32 {
        self.modified_nanoseconds
    }
}

/// One source-fenced request to the private worker.
#[derive(Clone, Eq, PartialEq)]
pub struct DetectRequest {
    request_id: Uuid,
    source_id: Uuid,
    native_path: NativePathWire,
    fingerprint: SourceFingerprintWire,
}

impl fmt::Debug for DetectRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DetectRequest")
            .field("request_id", &self.request_id)
            .field("source_id", &self.source_id)
            .field("native_path", &"[redacted]")
            .field("fingerprint", &"[redacted]")
            .finish()
    }
}

impl DetectRequest {
    /// Creates one request with non-nil correlation identifiers.
    ///
    /// # Errors
    ///
    /// Returns an error for nil request or source identifiers.
    pub fn new(
        request_id: Uuid,
        source_id: Uuid,
        native_path: NativePathWire,
        fingerprint: SourceFingerprintWire,
    ) -> Result<Self, ProtocolError> {
        if request_id.is_nil() || source_id.is_nil() {
            return Err(ProtocolError::Malformed);
        }
        Ok(Self {
            request_id,
            source_id,
            native_path,
            fingerprint,
        })
    }

    /// Returns the request correlation UUID.
    #[must_use]
    pub const fn request_id(&self) -> Uuid {
        self.request_id
    }

    /// Returns the catalogue location UUID.
    #[must_use]
    pub const fn source_id(&self) -> Uuid {
        self.source_id
    }

    /// Returns the opaque native path capability.
    #[must_use]
    pub const fn native_path(&self) -> &NativePathWire {
        &self.native_path
    }

    /// Returns expected source evidence.
    #[must_use]
    pub const fn fingerprint(&self) -> &SourceFingerprintWire {
        &self.fingerprint
    }
}

/// Host-to-worker command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkerCommand {
    /// Detect one source.
    Detect(DetectRequest),
    /// Request an orderly worker exit.
    Shutdown,
}

/// Adapter-owned trust decision after Magika's processed output policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetectionDecisionWire {
    /// The processed output is trusted for extension comparison.
    Trusted,
    /// The processed output is a generic fallback and remains advisory only.
    GenericFallback,
}

/// Stable detector and model identity returned with every result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DetectorDescriptorWire {
    detector_id: String,
    adapter_version: String,
    model_version: String,
    mode: String,
}

impl DetectorDescriptorWire {
    /// Creates a bounded ASCII-only descriptor.
    ///
    /// # Errors
    ///
    /// Returns an error for empty, control-containing, non-ASCII, or oversized fields.
    pub fn new(
        detector_id: impl Into<String>,
        adapter_version: impl Into<String>,
        model_version: impl Into<String>,
        mode: impl Into<String>,
    ) -> Result<Self, ProtocolError> {
        let value = Self {
            detector_id: detector_id.into(),
            adapter_version: adapter_version.into(),
            model_version: model_version.into(),
            mode: mode.into(),
        };
        for field in [
            &value.detector_id,
            &value.adapter_version,
            &value.model_version,
            &value.mode,
        ] {
            validate_text(field, MAX_TEXT_BYTES)?;
        }
        Ok(value)
    }

    /// Returns the detector identifier.
    #[must_use]
    pub fn detector_id(&self) -> &str {
        &self.detector_id
    }

    /// Returns the adapter version.
    #[must_use]
    pub fn adapter_version(&self) -> &str {
        &self.adapter_version
    }

    /// Returns the model version.
    #[must_use]
    pub fn model_version(&self) -> &str {
        &self.model_version
    }

    /// Returns the prediction mode.
    #[must_use]
    pub fn mode(&self) -> &str {
        &self.mode
    }
}

/// Bounded processed detector output.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DetectionPayload {
    label: String,
    mime_type: String,
    group: String,
    score_parts: u32,
    decision: DetectionDecisionWire,
    extensions: Vec<String>,
    descriptor: DetectorDescriptorWire,
}

impl DetectionPayload {
    /// Creates validated output without applying a score-derived trust threshold.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed text, extensions, MIME, or score.
    #[allow(
        clippy::too_many_arguments,
        reason = "the fixed protocol fields are intentionally explicit"
    )]
    pub fn new(
        label: impl Into<String>,
        mime_type: impl Into<String>,
        group: impl Into<String>,
        score_parts: u32,
        decision: DetectionDecisionWire,
        extensions: impl IntoIterator<Item = impl Into<String>>,
        descriptor: DetectorDescriptorWire,
    ) -> Result<Self, ProtocolError> {
        let label = label.into();
        let mime_type = mime_type.into();
        let group = group.into();
        validate_text(&label, MAX_TEXT_BYTES)?;
        validate_text(&mime_type, MAX_TEXT_BYTES)?;
        validate_text(&group, MAX_TEXT_BYTES)?;
        if !valid_mime(&mime_type) || score_parts > MAX_SCORE_PARTS {
            return Err(ProtocolError::InvalidOutput);
        }
        let extensions: Vec<String> = extensions.into_iter().map(Into::into).collect();
        if extensions.len() > MAX_EXTENSIONS || extensions.iter().any(|value| !valid_extension(value)) {
            return Err(ProtocolError::InvalidOutput);
        }
        Ok(Self {
            label,
            mime_type,
            group,
            score_parts,
            decision,
            extensions,
            descriptor,
        })
    }

    /// Returns the processed label.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Returns the processed MIME type.
    #[must_use]
    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    /// Returns the processed broad group.
    #[must_use]
    pub fn group(&self) -> &str {
        &self.group
    }

    /// Returns confidence millionths.
    #[must_use]
    pub const fn score_parts(&self) -> u32 {
        self.score_parts
    }

    /// Returns the adapter-owned trust decision.
    #[must_use]
    pub const fn decision(&self) -> DetectionDecisionWire {
        self.decision
    }

    /// Returns bounded extension alternatives.
    #[must_use]
    pub fn extensions(&self) -> &[String] {
        &self.extensions
    }

    /// Returns exact detector identity.
    #[must_use]
    pub const fn descriptor(&self) -> &DetectorDescriptorWire {
        &self.descriptor
    }
}

/// Redacted worker failure code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkerFailureCode {
    /// Optional detector or native runtime unavailable.
    Unavailable,
    /// Unsupported source or platform capability.
    Unsupported,
    /// Source evidence changed or did not match.
    SourceChanged,
    /// A bounded resource limit was reached.
    ResourceLimit,
    /// Internal inference or protocol-independent failure.
    Internal,
    /// Detector output violated its bounded contract.
    InvalidOutput,
}

/// Worker-to-host response.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkerResponse {
    /// Successful processed output correlated by request UUID.
    Detected {
        /// Request correlation UUID.
        request_id: Uuid,
        /// Bounded detector output.
        payload: DetectionPayload,
    },
    /// Redacted failure correlated by request UUID.
    Failed {
        /// Request correlation UUID.
        request_id: Uuid,
        /// Normalized failure category.
        code: WorkerFailureCode,
    },
    /// Orderly shutdown acknowledgement.
    ShutdownAck,
}

/// Strict protocol or bounded transport failure.
#[derive(Debug, Error)]
pub enum ProtocolError {
    /// Underlying private pipe I/O failed.
    #[error("file type worker transport I/O failed")]
    Io(#[from] io::Error),
    /// The declared frame length exceeds the hard bound.
    #[error("file type worker frame is too large")]
    FrameTooLarge,
    /// A frame is truncated, has trailing bytes, or violates fixed layout.
    #[error("file type worker frame is malformed")]
    Malformed,
    /// Magic or protocol version is unsupported.
    #[error("file type worker protocol version is unsupported")]
    UnsupportedVersion,
    /// Native path or file identity wire data is invalid.
    #[error("file type worker native capability is invalid")]
    InvalidNativeWire,
    /// Detector output violates bounded protocol rules.
    #[error("file type worker output is invalid")]
    InvalidOutput,
}

impl From<atlas_native_path_key::NativePathKeyError> for ProtocolError {
    fn from(_: atlas_native_path_key::NativePathKeyError) -> Self {
        Self::InvalidNativeWire
    }
}

impl From<atlas_native_file_id::NativeFileIdKeyError> for ProtocolError {
    fn from(_: atlas_native_file_id::NativeFileIdKeyError) -> Self {
        Self::InvalidNativeWire
    }
}

/// Encodes one host command payload without its length prefix.
///
/// # Errors
///
/// Returns an error if the encoded payload exceeds the hard frame bound.
pub fn encode_command(command: &WorkerCommand) -> Result<Vec<u8>, ProtocolError> {
    let mut output = header(match command {
        WorkerCommand::Detect(_) => KIND_DETECT,
        WorkerCommand::Shutdown => KIND_SHUTDOWN,
    });
    if let WorkerCommand::Detect(request) = command {
        output.extend_from_slice(request.request_id.as_bytes());
        output.extend_from_slice(request.source_id.as_bytes());
        put_bytes(&mut output, &request.native_path.blob)?;
        put_bytes(&mut output, request.fingerprint.file_id.as_blob())?;
        output.extend_from_slice(&request.fingerprint.byte_size.to_le_bytes());
        output.extend_from_slice(&request.fingerprint.modified_seconds.to_le_bytes());
        output.extend_from_slice(&request.fingerprint.modified_nanoseconds.to_le_bytes());
    }
    validate_frame_len(output.len())?;
    Ok(output)
}

/// Strictly decodes one host command payload.
///
/// # Errors
///
/// Returns an error for unknown versions/kinds, malformed native capabilities, or trailing bytes.
pub fn decode_command(payload: &[u8]) -> Result<WorkerCommand, ProtocolError> {
    validate_frame_len(payload.len())?;
    let mut decoder = Decoder::new(payload);
    let kind = decoder.header()?;
    let command = match kind {
        KIND_DETECT => {
            let request_id = decoder.uuid()?;
            let source_id = decoder.uuid()?;
            let native_path = NativePathWire::try_from_blob(decoder.bytes(MAX_NATIVE_PATH_BLOB_LEN)?)?;
            let file_id = NativeFileIdKey::try_from_blob(decoder.bytes(MAX_NATIVE_FILE_ID_BLOB_LEN)?)?;
            let fingerprint =
                SourceFingerprintWire::new(file_id, decoder.u64()?, decoder.i64()?, decoder.u32()?)?;
            WorkerCommand::Detect(DetectRequest::new(
                request_id,
                source_id,
                native_path,
                fingerprint,
            )?)
        }
        KIND_SHUTDOWN => WorkerCommand::Shutdown,
        _ => return Err(ProtocolError::Malformed),
    };
    decoder.finish()?;
    Ok(command)
}

/// Encodes one worker response payload without its length prefix.
///
/// # Errors
///
/// Returns an error if the payload exceeds the hard frame bound.
pub fn encode_response(response: &WorkerResponse) -> Result<Vec<u8>, ProtocolError> {
    let kind = match response {
        WorkerResponse::Detected { .. } => KIND_DETECTED,
        WorkerResponse::Failed { .. } => KIND_FAILED,
        WorkerResponse::ShutdownAck => KIND_SHUTDOWN_ACK,
    };
    let mut output = header(kind);
    match response {
        WorkerResponse::Detected { request_id, payload } => {
            output.extend_from_slice(request_id.as_bytes());
            put_text(&mut output, &payload.label)?;
            put_text(&mut output, &payload.mime_type)?;
            put_text(&mut output, &payload.group)?;
            output.extend_from_slice(&payload.score_parts.to_le_bytes());
            output.push(match payload.decision {
                DetectionDecisionWire::Trusted => 1,
                DetectionDecisionWire::GenericFallback => 2,
            });
            output.push(u8::try_from(payload.extensions.len()).map_err(|_| ProtocolError::InvalidOutput)?);
            for extension in &payload.extensions {
                put_text(&mut output, extension)?;
            }
            put_text(&mut output, &payload.descriptor.detector_id)?;
            put_text(&mut output, &payload.descriptor.adapter_version)?;
            put_text(&mut output, &payload.descriptor.model_version)?;
            put_text(&mut output, &payload.descriptor.mode)?;
        }
        WorkerResponse::Failed { request_id, code } => {
            output.extend_from_slice(request_id.as_bytes());
            output.push(failure_to_byte(*code));
        }
        WorkerResponse::ShutdownAck => {}
    }
    validate_frame_len(output.len())?;
    Ok(output)
}

/// Strictly decodes one worker response payload.
///
/// # Errors
///
/// Returns an error for unknown versions/codes, malformed output, or trailing bytes.
pub fn decode_response(payload: &[u8]) -> Result<WorkerResponse, ProtocolError> {
    validate_frame_len(payload.len())?;
    let mut decoder = Decoder::new(payload);
    let kind = decoder.header()?;
    let response = match kind {
        KIND_DETECTED => {
            let request_id = decoder.uuid()?;
            let label = decoder.text(MAX_TEXT_BYTES)?;
            let mime_type = decoder.text(MAX_TEXT_BYTES)?;
            let group = decoder.text(MAX_TEXT_BYTES)?;
            let score_parts = decoder.u32()?;
            let decision = match decoder.u8()? {
                1 => DetectionDecisionWire::Trusted,
                2 => DetectionDecisionWire::GenericFallback,
                _ => return Err(ProtocolError::Malformed),
            };
            let extension_count = usize::from(decoder.u8()?);
            if extension_count > MAX_EXTENSIONS {
                return Err(ProtocolError::InvalidOutput);
            }
            let mut extensions = Vec::with_capacity(extension_count);
            for _ in 0..extension_count {
                extensions.push(decoder.text(MAX_EXTENSION_BYTES)?);
            }
            let descriptor = DetectorDescriptorWire::new(
                decoder.text(MAX_TEXT_BYTES)?,
                decoder.text(MAX_TEXT_BYTES)?,
                decoder.text(MAX_TEXT_BYTES)?,
                decoder.text(MAX_TEXT_BYTES)?,
            )?;
            WorkerResponse::Detected {
                request_id,
                payload: DetectionPayload::new(
                    label,
                    mime_type,
                    group,
                    score_parts,
                    decision,
                    extensions,
                    descriptor,
                )?,
            }
        }
        KIND_FAILED => WorkerResponse::Failed {
            request_id: decoder.uuid()?,
            code: byte_to_failure(decoder.u8()?)?,
        },
        KIND_SHUTDOWN_ACK => WorkerResponse::ShutdownAck,
        _ => return Err(ProtocolError::Malformed),
    };
    decoder.finish()?;
    Ok(response)
}

/// Reads one bounded length-prefixed payload without allocating from an unchecked length.
///
/// # Errors
///
/// Returns an error for truncated, oversized, or failed pipe input.
pub fn read_frame(reader: &mut impl Read) -> Result<Option<Vec<u8>>, ProtocolError> {
    let mut prefix = [0_u8; 4];
    let mut first = [0_u8; 1];
    loop {
        match reader.read(&mut first) {
            Ok(0) => return Ok(None),
            Ok(1) => break,
            Ok(_) => unreachable!("one-byte buffer cannot read more than one byte"),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(ProtocolError::Io(error)),
        }
    }
    prefix[0] = first[0];
    reader.read_exact(&mut prefix[1..]).map_err(map_truncated)?;
    let length = usize::try_from(u32::from_le_bytes(prefix)).map_err(|_| ProtocolError::FrameTooLarge)?;
    validate_frame_len(length)?;
    let mut payload = vec![0_u8; length];
    reader.read_exact(&mut payload).map_err(map_truncated)?;
    Ok(Some(payload))
}

/// Writes one bounded payload with a little-endian length prefix and flushes it.
///
/// # Errors
///
/// Returns an error for oversized output or failed pipe I/O.
pub fn write_frame(writer: &mut impl Write, payload: &[u8]) -> Result<(), ProtocolError> {
    validate_frame_len(payload.len())?;
    let length = u32::try_from(payload.len()).map_err(|_| ProtocolError::FrameTooLarge)?;
    writer.write_all(&length.to_le_bytes())?;
    writer.write_all(payload)?;
    writer.flush()?;
    Ok(())
}

fn header(kind: u8) -> Vec<u8> {
    let mut output = Vec::with_capacity(64);
    output.extend_from_slice(&MAGIC);
    output.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    output.push(kind);
    output
}

const fn validate_frame_len(length: usize) -> Result<(), ProtocolError> {
    if length < 7 {
        return Err(ProtocolError::Malformed);
    }
    if length > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge);
    }
    Ok(())
}

fn put_bytes(output: &mut Vec<u8>, value: &[u8]) -> Result<(), ProtocolError> {
    let length = u32::try_from(value.len()).map_err(|_| ProtocolError::FrameTooLarge)?;
    output.extend_from_slice(&length.to_le_bytes());
    output.extend_from_slice(value);
    Ok(())
}

fn put_text(output: &mut Vec<u8>, value: &str) -> Result<(), ProtocolError> {
    validate_text(value, MAX_TEXT_BYTES)?;
    let length = u16::try_from(value.len()).map_err(|_| ProtocolError::InvalidOutput)?;
    output.extend_from_slice(&length.to_le_bytes());
    output.extend_from_slice(value.as_bytes());
    Ok(())
}

fn validate_text(value: &str, maximum: usize) -> Result<(), ProtocolError> {
    if value.is_empty()
        || value.len() > maximum
        || !value.is_ascii()
        || value.bytes().any(|byte| byte.is_ascii_control())
    {
        return Err(ProtocolError::InvalidOutput);
    }
    Ok(())
}

fn valid_mime(value: &str) -> bool {
    let mut parts = value.split('/');
    parts.next().is_some_and(|part| !part.is_empty())
        && parts.next().is_some_and(|part| !part.is_empty())
        && parts.next().is_none()
        && !value.bytes().any(|byte| byte.is_ascii_whitespace())
}

fn valid_extension(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_EXTENSION_BYTES
        && value.is_ascii()
        && value.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'_'))
        })
}

const fn failure_to_byte(code: WorkerFailureCode) -> u8 {
    match code {
        WorkerFailureCode::Unavailable => 1,
        WorkerFailureCode::Unsupported => 2,
        WorkerFailureCode::SourceChanged => 3,
        WorkerFailureCode::ResourceLimit => 4,
        WorkerFailureCode::Internal => 5,
        WorkerFailureCode::InvalidOutput => 6,
    }
}

const fn byte_to_failure(value: u8) -> Result<WorkerFailureCode, ProtocolError> {
    match value {
        1 => Ok(WorkerFailureCode::Unavailable),
        2 => Ok(WorkerFailureCode::Unsupported),
        3 => Ok(WorkerFailureCode::SourceChanged),
        4 => Ok(WorkerFailureCode::ResourceLimit),
        5 => Ok(WorkerFailureCode::Internal),
        6 => Ok(WorkerFailureCode::InvalidOutput),
        _ => Err(ProtocolError::Malformed),
    }
}

fn map_truncated(error: io::Error) -> ProtocolError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        ProtocolError::Malformed
    } else {
        ProtocolError::Io(error)
    }
}

struct Decoder<'a> {
    payload: &'a [u8],
    offset: usize,
}

impl<'a> Decoder<'a> {
    const fn new(payload: &'a [u8]) -> Self {
        Self { payload, offset: 0 }
    }

    fn header(&mut self) -> Result<u8, ProtocolError> {
        if self.take(4)? != MAGIC {
            return Err(ProtocolError::UnsupportedVersion);
        }
        if self.u16()? != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion);
        }
        self.u8()
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], ProtocolError> {
        let end = self.offset.checked_add(length).ok_or(ProtocolError::Malformed)?;
        let value = self
            .payload
            .get(self.offset..end)
            .ok_or(ProtocolError::Malformed)?;
        self.offset = end;
        Ok(value)
    }

    fn u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, ProtocolError> {
        let bytes: [u8; 2] = self.take(2)?.try_into().map_err(|_| ProtocolError::Malformed)?;
        Ok(u16::from_le_bytes(bytes))
    }

    fn u32(&mut self) -> Result<u32, ProtocolError> {
        let bytes: [u8; 4] = self.take(4)?.try_into().map_err(|_| ProtocolError::Malformed)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn u64(&mut self) -> Result<u64, ProtocolError> {
        let bytes: [u8; 8] = self.take(8)?.try_into().map_err(|_| ProtocolError::Malformed)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn i64(&mut self) -> Result<i64, ProtocolError> {
        let bytes: [u8; 8] = self.take(8)?.try_into().map_err(|_| ProtocolError::Malformed)?;
        Ok(i64::from_le_bytes(bytes))
    }

    fn uuid(&mut self) -> Result<Uuid, ProtocolError> {
        let bytes: [u8; 16] = self.take(16)?.try_into().map_err(|_| ProtocolError::Malformed)?;
        let value = Uuid::from_bytes(bytes);
        if value.is_nil() {
            return Err(ProtocolError::Malformed);
        }
        Ok(value)
    }

    fn bytes(&mut self, maximum: usize) -> Result<&'a [u8], ProtocolError> {
        let length = usize::try_from(self.u32()?).map_err(|_| ProtocolError::Malformed)?;
        if length > maximum {
            return Err(ProtocolError::InvalidNativeWire);
        }
        self.take(length)
    }

    fn text(&mut self, maximum: usize) -> Result<String, ProtocolError> {
        let length = usize::from(self.u16()?);
        if length > maximum {
            return Err(ProtocolError::InvalidOutput);
        }
        let value = std::str::from_utf8(self.take(length)?).map_err(|_| ProtocolError::InvalidOutput)?;
        validate_text(value, maximum)?;
        Ok(value.to_owned())
    }

    const fn finish(self) -> Result<(), ProtocolError> {
        if self.offset == self.payload.len() {
            Ok(())
        } else {
            Err(ProtocolError::Malformed)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::Path;

    use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};

    use super::*;

    fn file_id() -> NativeFileIdKey {
        #[cfg(unix)]
        let parts = NativeFileIdParts::Unix { device: 1, inode: 2 };
        #[cfg(windows)]
        let parts = NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: [2; 16],
        };
        NativeFileIdKey::from_parts(parts)
            .unwrap_or_else(|error| unreachable!("test identity must be valid: {error}"))
    }

    fn request() -> DetectRequest {
        #[cfg(unix)]
        let path = Path::new("/private/secret/image.bin");
        #[cfg(windows)]
        let path = Path::new(r"C:\private\secret\image.bin");
        DetectRequest::new(
            Uuid::new_v4(),
            Uuid::new_v4(),
            NativePathWire::from_absolute_path(path)
                .unwrap_or_else(|error| unreachable!("test path must be valid: {error}")),
            SourceFingerprintWire::new(file_id(), 42, 10, 20)
                .unwrap_or_else(|error| unreachable!("test fingerprint must be valid: {error}")),
        )
        .unwrap_or_else(|error| unreachable!("test request must be valid: {error}"))
    }

    fn payload(decision: DetectionDecisionWire) -> DetectionPayload {
        DetectionPayload::new(
            "png",
            "image/png",
            "image",
            999_000,
            decision,
            ["png"],
            DetectorDescriptorWire::new("magika", "1", "standard_v3_3", "high-confidence")
                .unwrap_or_else(|error| unreachable!("test descriptor must be valid: {error}")),
        )
        .unwrap_or_else(|error| unreachable!("test output must be valid: {error}"))
    }

    #[test]
    fn command_and_response_round_trip_without_rendering_native_data() {
        let request = request();
        let command = WorkerCommand::Detect(request.clone());
        let encoded =
            encode_command(&command).unwrap_or_else(|error| unreachable!("command must encode: {error}"));
        assert_eq!(
            decode_command(&encoded).unwrap_or_else(|error| unreachable!("command must decode: {error}")),
            command
        );
        let response = WorkerResponse::Detected {
            request_id: request.request_id(),
            payload: payload(DetectionDecisionWire::GenericFallback),
        };
        let encoded =
            encode_response(&response).unwrap_or_else(|error| unreachable!("response must encode: {error}"));
        assert_eq!(
            decode_response(&encoded).unwrap_or_else(|error| unreachable!("response must decode: {error}")),
            response
        );
        let debug = format!("{request:?}");
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("private"));
    }

    #[test]
    fn framed_transport_rejects_oversize_before_payload_allocation_and_truncation() {
        let mut oversize = Cursor::new(
            u32::try_from(MAX_FRAME_BYTES + 1)
                .unwrap_or_else(|_| unreachable!("frame bound fits u32"))
                .to_le_bytes(),
        );
        assert!(matches!(
            read_frame(&mut oversize),
            Err(ProtocolError::FrameTooLarge)
        ));
        let mut truncated = Cursor::new([9_u8, 0, 0, 0, 1, 2]);
        assert!(matches!(
            read_frame(&mut truncated),
            Err(ProtocolError::Malformed)
        ));
    }

    #[test]
    fn fixed_layout_rejects_unknown_version_kind_and_trailing_bytes() {
        let mut command = encode_command(&WorkerCommand::Shutdown)
            .unwrap_or_else(|error| unreachable!("shutdown must encode: {error}"));
        command[4] = 2;
        assert!(matches!(
            decode_command(&command),
            Err(ProtocolError::UnsupportedVersion)
        ));
        let mut command = encode_command(&WorkerCommand::Shutdown)
            .unwrap_or_else(|error| unreachable!("shutdown must encode: {error}"));
        command[6] = 99;
        assert!(matches!(decode_command(&command), Err(ProtocolError::Malformed)));
        let mut command = encode_command(&WorkerCommand::Shutdown)
            .unwrap_or_else(|error| unreachable!("shutdown must encode: {error}"));
        command.push(0);
        assert!(matches!(decode_command(&command), Err(ProtocolError::Malformed)));
    }

    #[test]
    fn output_bounds_and_unknown_failure_codes_fail_closed() {
        assert!(
            DetectionPayload::new(
                "png",
                "image/png",
                "image",
                MAX_SCORE_PARTS + 1,
                DetectionDecisionWire::Trusted,
                ["png"],
                DetectorDescriptorWire::new("magika", "1", "model", "mode")
                    .unwrap_or_else(|error| unreachable!("descriptor must be valid: {error}")),
            )
            .is_err()
        );
        let request_id = Uuid::new_v4();
        let mut encoded = encode_response(&WorkerResponse::Failed {
            request_id,
            code: WorkerFailureCode::Internal,
        })
        .unwrap_or_else(|error| unreachable!("failure must encode: {error}"));
        let last = encoded
            .last_mut()
            .unwrap_or_else(|| unreachable!("encoded failure has a code"));
        *last = 99;
        assert!(matches!(decode_response(&encoded), Err(ProtocolError::Malformed)));
    }

    #[test]
    fn compound_extensions_round_trip_but_noncanonical_dots_fail_closed() {
        let request_id = Uuid::new_v4();
        let response = WorkerResponse::Detected {
            request_id,
            payload: DetectionPayload::new(
                "gzip",
                "application/gzip",
                "archive",
                990_000,
                DetectionDecisionWire::Trusted,
                ["gz", "tar.gz", "tar.bz2"],
                DetectorDescriptorWire::new("magika", "1", "model", "mode")
                    .unwrap_or_else(|error| unreachable!("descriptor must be valid: {error}")),
            )
            .unwrap_or_else(|error| unreachable!("compound extensions must be valid: {error}")),
        };
        let encoded = encode_response(&response)
            .unwrap_or_else(|error| unreachable!("compound response must encode: {error}"));
        assert_eq!(
            decode_response(&encoded)
                .unwrap_or_else(|error| unreachable!("compound response must decode: {error}")),
            response
        );
        for extension in [".gz", "gz.", "tar..gz"] {
            assert!(
                DetectionPayload::new(
                    "gzip",
                    "application/gzip",
                    "archive",
                    990_000,
                    DetectionDecisionWire::Trusted,
                    [extension],
                    DetectorDescriptorWire::new("magika", "1", "model", "mode")
                        .unwrap_or_else(|error| unreachable!("descriptor must be valid: {error}")),
                )
                .is_err()
            );
        }
    }

    #[test]
    fn length_prefix_round_trips_one_payload_and_eof() {
        let payload = encode_command(&WorkerCommand::Shutdown)
            .unwrap_or_else(|error| unreachable!("shutdown must encode: {error}"));
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &payload).unwrap_or_else(|error| unreachable!("frame must write: {error}"));
        let mut reader = Cursor::new(bytes);
        assert_eq!(
            read_frame(&mut reader).unwrap_or_else(|error| unreachable!("frame must read: {error}")),
            Some(payload)
        );
        assert_eq!(
            read_frame(&mut reader).unwrap_or_else(|error| unreachable!("EOF must read: {error}")),
            None
        );
    }
}
