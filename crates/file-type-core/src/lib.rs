//! Bounded contracts for optional, local file-type detection.
//!
//! Native paths remain Rust-only capabilities. A detection is advisory: it cannot mutate a rename
//! plan, plan hash, journal, catalogue, or decoder choice. Timeout, cancellation, saturation and
//! detector failures return an explicit absence of detection.

#![deny(missing_docs)]

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::future::{self, Future};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use atlas_native_file_id::NativeFileIdKey;
use atlas_native_path_key::{NativePathKey, NativePathKind};
use thiserror::Error;
use tokio::sync::{Semaphore, watch};
use tokio::time::Instant;
use uuid::Uuid;

/// Hard upper bound for the total queue and detector deadline.
pub const MAX_DETECTION_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum ASCII byte length of a detector identifier.
pub const MAX_DETECTOR_ID_BYTES: usize = 64;
/// Maximum ASCII byte length of adapter and model versions.
pub const MAX_VERSION_BYTES: usize = 128;
/// Maximum ASCII byte length of an adapter mode.
pub const MAX_MODE_BYTES: usize = 64;
/// Maximum ASCII byte length of a detected label.
pub const MAX_LABEL_BYTES: usize = 128;
/// Maximum ASCII byte length of a detected MIME type.
pub const MAX_MIME_TYPE_BYTES: usize = 255;
/// Maximum ASCII byte length of a detected type group.
pub const MAX_GROUP_BYTES: usize = 64;
/// Maximum ASCII byte length of one extension without a leading dot.
pub const MAX_EXTENSION_BYTES: usize = 32;
/// Maximum extension alternatives returned by one candidate.
pub const MAX_DETECTED_EXTENSIONS: usize = 16;
/// Denominator and inclusive maximum of a confidence score.
pub const MAX_CONFIDENCE_PARTS: u32 = 1_000_000;
/// Hard upper bound for concurrent detector calls.
pub const MAX_DETECTION_CONCURRENCY: usize = 64;
/// Hard upper bound for admitted calls waiting for a detector permit.
pub const MAX_DETECTION_QUEUE: usize = 1_024;

/// Immutable native identity fence copied into every successful result.
///
/// This type deliberately has no `Debug` or Serde implementation.
#[derive(Clone, Eq, PartialEq)]
pub struct FileTypeSourceFingerprint {
    file_id: NativeFileIdKey,
    byte_size: u64,
    modified_seconds: i64,
    modified_nanoseconds: u32,
}

impl FileTypeSourceFingerprint {
    /// Creates exact source evidence captured before detection.
    ///
    /// # Errors
    ///
    /// Returns [`FileTypeContractError::Source`] when nanoseconds exceed their native range.
    pub fn new(
        file_id: NativeFileIdKey,
        byte_size: u64,
        modified_seconds: i64,
        modified_nanoseconds: u32,
    ) -> Result<Self, FileTypeContractError> {
        if modified_nanoseconds >= 1_000_000_000 {
            return Err(FileTypeContractError::Source);
        }
        Ok(Self {
            file_id,
            byte_size,
            modified_seconds,
            modified_nanoseconds,
        })
    }

    #[must_use]
    /// Returns the captured platform file identity.
    pub const fn file_id(&self) -> &NativeFileIdKey {
        &self.file_id
    }

    #[must_use]
    /// Returns the captured byte size.
    pub const fn byte_size(&self) -> u64 {
        self.byte_size
    }

    #[must_use]
    /// Returns the whole seconds of the captured modification time.
    pub const fn modified_seconds(&self) -> i64 {
        self.modified_seconds
    }

    #[must_use]
    /// Returns the subsecond nanoseconds of the captured modification time.
    pub const fn modified_nanoseconds(&self) -> u32 {
        self.modified_nanoseconds
    }
}

/// One native detection request. The path is never formatted, serialized, or returned.
#[derive(Clone, Eq, PartialEq)]
pub struct FileTypeDetectionRequest {
    request_id: Uuid,
    source_id: Uuid,
    source_path: NativePathKey,
    source_fingerprint: FileTypeSourceFingerprint,
    claimed_extension: Option<String>,
}

impl fmt::Debug for FileTypeDetectionRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileTypeDetectionRequest")
            .field("request_id", &self.request_id)
            .field("source_id", &self.source_id)
            .field("source_path", &"[redacted]")
            .field("source_fingerprint", &"[redacted]")
            .field("has_claimed_extension", &self.claimed_extension.is_some())
            .finish()
    }
}

impl FileTypeDetectionRequest {
    /// Creates a root-independent request from an exact native source capability.
    ///
    /// # Errors
    ///
    /// Returns an error for nil identifiers, a non-absolute path, or an invalid claimed extension.
    pub fn new(
        request_id: Uuid,
        source_id: Uuid,
        source_path: NativePathKey,
        source_fingerprint: FileTypeSourceFingerprint,
        claimed_extension: Option<impl Into<String>>,
    ) -> Result<Self, FileTypeContractError> {
        if request_id.is_nil() || source_id.is_nil() || source_path.kind() != NativePathKind::Absolute {
            return Err(FileTypeContractError::Source);
        }
        let claimed_extension = claimed_extension.map(Into::into);
        if claimed_extension
            .as_deref()
            .is_some_and(|extension| !valid_extension(extension))
        {
            return Err(FileTypeContractError::Extension);
        }
        Ok(Self {
            request_id,
            source_id,
            source_path,
            source_fingerprint,
            claimed_extension,
        })
    }

    #[must_use]
    /// Returns the caller-assigned request identifier.
    pub const fn request_id(&self) -> Uuid {
        self.request_id
    }

    #[must_use]
    /// Returns the stable catalogue location identifier.
    pub const fn source_id(&self) -> Uuid {
        self.source_id
    }

    /// Returns the native capability only to a Rust detector adapter.
    #[must_use]
    pub const fn source_path(&self) -> &NativePathKey {
        &self.source_path
    }

    #[must_use]
    /// Returns the source evidence captured before detection.
    pub const fn source_fingerprint(&self) -> &FileTypeSourceFingerprint {
        &self.source_fingerprint
    }

    #[must_use]
    /// Returns the normalized claimed extension, without a leading dot.
    pub fn claimed_extension(&self) -> Option<&str> {
        self.claimed_extension.as_deref()
    }
}

/// Exact confidence in millionths of the closed interval `[0, 1]`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ConfidenceScore(u32);

impl ConfidenceScore {
    /// Creates an exact score in millionths of the closed interval `[0, 1]`.
    ///
    /// # Errors
    ///
    /// Returns [`FileTypeContractError::Score`] above one million.
    pub const fn from_parts(value: u32) -> Result<Self, FileTypeContractError> {
        if value > MAX_CONFIDENCE_PARTS {
            return Err(FileTypeContractError::Score);
        }
        Ok(Self(value))
    }

    #[must_use]
    /// Returns the exact integer score.
    pub const fn parts(self) -> u32 {
        self.0
    }

    #[must_use]
    /// Returns the score as a convenience floating-point value.
    pub fn as_unit_interval(self) -> f64 {
        f64::from(self.0) / f64::from(MAX_CONFIDENCE_PARTS)
    }
}

/// Stable identity and operating mode of one detector adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DetectorDescriptor {
    detector_id: String,
    adapter_version: String,
    model_version: String,
    mode: String,
}

impl DetectorDescriptor {
    /// Creates a stable, ASCII-only detector descriptor.
    ///
    /// # Errors
    ///
    /// Returns [`FileTypeContractError::Output`] for empty, control-containing, non-ASCII,
    /// or oversized fields.
    pub fn new(
        detector_id: impl Into<String>,
        adapter_version: impl Into<String>,
        model_version: impl Into<String>,
        mode: impl Into<String>,
    ) -> Result<Self, FileTypeContractError> {
        let detector_id = detector_id.into();
        let adapter_version = adapter_version.into();
        let model_version = model_version.into();
        let mode = mode.into();
        validate_ascii_text(&detector_id, MAX_DETECTOR_ID_BYTES)?;
        validate_ascii_text(&adapter_version, MAX_VERSION_BYTES)?;
        validate_ascii_text(&model_version, MAX_VERSION_BYTES)?;
        validate_ascii_text(&mode, MAX_MODE_BYTES)?;
        Ok(Self {
            detector_id,
            adapter_version,
            model_version,
            mode,
        })
    }

    #[must_use]
    /// Returns the stable detector family identifier.
    pub fn detector_id(&self) -> &str {
        &self.detector_id
    }

    #[must_use]
    /// Returns the adapter contract version.
    pub fn adapter_version(&self) -> &str {
        &self.adapter_version
    }

    #[must_use]
    /// Returns the local model version.
    pub fn model_version(&self) -> &str {
        &self.model_version
    }

    #[must_use]
    /// Returns the adapter inference mode.
    pub fn mode(&self) -> &str {
        &self.mode
    }
}

/// Bounded candidate returned by a detector adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileTypeCandidate {
    label: String,
    mime_type: String,
    group: String,
    score: ConfidenceScore,
    decision: DetectionDecision,
    extensions: Vec<String>,
}

/// Trust decision made by the detector adapter using its own model and mode policy.
///
/// The score remains informative and cannot promote a fallback result to trusted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetectionDecision {
    /// The adapter's type-specific policy considers this candidate authoritative enough to compare.
    Trusted,
    /// The adapter only produced a generic best-effort classification.
    GenericFallback,
}

impl FileTypeCandidate {
    /// Creates one bounded ASCII-only detector candidate.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed text, MIME, extensions, or more than 16 extensions.
    pub fn new(
        label: impl Into<String>,
        mime_type: impl Into<String>,
        group: impl Into<String>,
        score: ConfidenceScore,
        decision: DetectionDecision,
        extensions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, FileTypeContractError> {
        let label = label.into();
        let mime_type = mime_type.into();
        let group = group.into();
        validate_ascii_text(&label, MAX_LABEL_BYTES)?;
        validate_mime_type(&mime_type)?;
        validate_ascii_text(&group, MAX_GROUP_BYTES)?;
        let extensions: Vec<String> = extensions.into_iter().map(Into::into).collect();
        if extensions.len() > MAX_DETECTED_EXTENSIONS
            || extensions.iter().any(|extension| !valid_extension(extension))
        {
            return Err(FileTypeContractError::Extension);
        }
        Ok(Self {
            label,
            mime_type,
            group,
            score,
            decision,
            extensions,
        })
    }
}

/// Comparison between the claimed extension and trusted detector extensions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtensionAssessment {
    /// The claimed extension is one of the trusted alternatives.
    Match,
    /// A trusted result contradicts the claimed extension.
    Mismatch,
    /// No safe comparison can be made.
    Inconclusive,
}

/// One successful, source-fenced advisory detection.
///
/// `Debug` is intentionally manual so native evidence cannot enter logs.
#[derive(Clone, Eq, PartialEq)]
pub struct DetectedFileType {
    /// Bounded detector label.
    pub label: String,
    /// Bounded MIME type.
    pub mime_type: String,
    /// Bounded broad type group.
    pub group: String,
    /// Informative detector confidence; never a trust policy by itself.
    pub score: ConfidenceScore,
    /// Trust policy selected explicitly by the detector adapter.
    pub decision: DetectionDecision,
    /// Exact detector, adapter, model, and mode identity.
    pub descriptor: DetectorDescriptor,
    /// Advisory comparison with the claimed extension.
    pub extension_assessment: ExtensionAssessment,
    source_id: Uuid,
    source_fingerprint: FileTypeSourceFingerprint,
}

impl fmt::Debug for DetectedFileType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DetectedFileType")
            .field("label", &self.label)
            .field("mime_type", &self.mime_type)
            .field("group", &self.group)
            .field("score", &self.score)
            .field("decision", &self.decision)
            .field("descriptor", &self.descriptor)
            .field("extension_assessment", &self.extension_assessment)
            .field("source_id", &self.source_id)
            .field("source_fingerprint", &"[redacted]")
            .finish()
    }
}

impl DetectedFileType {
    #[must_use]
    /// Returns the stable catalogue location identifier.
    pub const fn source_id(&self) -> Uuid {
        self.source_id
    }

    #[must_use]
    /// Returns the exact source evidence copied from the request.
    pub const fn source_fingerprint(&self) -> &FileTypeSourceFingerprint {
        &self.source_fingerprint
    }
}

/// Redacted, normalized failures a detector adapter may return.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetectorErrorKind {
    /// The caller cancelled while the adapter was active.
    Cancelled,
    /// The adapter's own bounded process deadline elapsed.
    TimedOut,
    /// The optional detector or its model is not available locally.
    Unavailable,
    /// The detector does not support this input or mode.
    Unsupported,
    /// The native source no longer matches the request fingerprint.
    SourceChanged,
    /// A bounded detector resource was exhausted.
    ResourceLimit,
    /// The detector failed without safe, user-actionable details.
    Internal,
    /// The adapter rejected malformed detector output.
    InvalidOutput,
}

/// Redacted detector error containing no native path or raw engine message.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
#[error("file type detector failed: {kind:?}")]
pub struct DetectorError {
    /// Normalized failure category.
    pub kind: DetectorErrorKind,
}

impl DetectorError {
    #[must_use]
    /// Creates a redacted detector error.
    pub const fn new(kind: DetectorErrorKind) -> Self {
        Self { kind }
    }
}

/// Explicit reason why an optional detection produced no result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetectionFailure {
    /// The caller cancelled before a result was available.
    Cancelled,
    /// The total queue and inference deadline elapsed.
    TimedOut,
    /// The bounded runner admission queue was full.
    QueueFull,
    /// The optional detector was unavailable.
    DetectorUnavailable,
    /// The detector does not support this source or mode.
    Unsupported,
    /// Source identity changed while detection was in progress.
    SourceChanged,
    /// A detector resource limit was reached.
    ResourceLimit,
    /// The detector failed internally without exposing native details.
    Internal,
    /// The adapter returned output outside the bounded contract.
    InvalidOutput,
    /// Descriptor identity changed during the call.
    ModelChanged,
}

/// Fail-closed result of one bounded advisory detection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FileTypeDetectionOutcome {
    /// A source-fenced advisory result.
    Detected(Box<DetectedFileType>),
    /// Explicit fail-closed absence of detection.
    NotDetected(DetectionFailure),
}

/// Cloneable cancellation signal shared by callers and the runner.
#[derive(Clone, Debug)]
pub struct DetectionCancellation {
    sender: Arc<watch::Sender<bool>>,
}

impl Default for DetectionCancellation {
    fn default() -> Self {
        let (sender, _) = watch::channel(false);
        Self {
            sender: Arc::new(sender),
        }
    }
}

impl DetectionCancellation {
    /// Cancels current and future calls using this token.
    #[must_use]
    pub fn cancel(&self) -> bool {
        self.sender.send_if_modified(|cancelled| {
            if *cancelled {
                false
            } else {
                *cancelled = true;
                true
            }
        })
    }

    #[must_use]
    /// Reports whether cancellation has already been requested.
    pub fn is_cancelled(&self) -> bool {
        *self.sender.borrow()
    }

    async fn cancelled(&self) {
        let mut receiver = self.sender.subscribe();
        while !*receiver.borrow_and_update() {
            if receiver.changed().await.is_err() {
                return;
            }
        }
    }
}

/// Per-call deadline and cooperative cancellation passed to detector adapters.
///
/// An adapter must never run blocking inference on the async executor. Embedded engines must use
/// a dedicated bounded pool and observe this control; sidecars must propagate cancellation or be
/// terminated. Dropping the adapter future alone is not considered cancellation of blocking work.
#[derive(Clone, Debug)]
pub struct DetectionControl {
    deadline: Instant,
    cancellation: DetectionCancellation,
}

impl DetectionControl {
    fn new(deadline: Instant) -> Self {
        Self {
            deadline,
            cancellation: DetectionCancellation::default(),
        }
    }

    #[must_use]
    /// Returns the absolute monotonic deadline shared with the runner.
    pub const fn deadline(&self) -> Instant {
        self.deadline
    }

    #[must_use]
    /// Reports whether the runner requested cooperative cancellation.
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Waits until the runner requests cooperative cancellation.
    pub async fn cancelled(&self) {
        self.cancellation.cancelled().await;
    }

    fn cancel(&self) {
        let _ = self.cancellation.cancel();
    }
}

/// Object-safe boxed future returned by a detector adapter.
pub type FileTypeDetectionFuture<'a> =
    Pin<Box<dyn Future<Output = Result<FileTypeCandidate, DetectorError>> + Send + 'a>>;

/// Optional local detector adapter independent of Tauri and rename persistence.
pub trait FileTypeDetector: Send + Sync {
    /// Returns the exact adapter and model identity for the next call.
    fn descriptor(&self) -> DetectorDescriptor;
    /// Detects one native source without mutating application state.
    ///
    /// Implementations must not perform blocking inference on the async executor and must stop
    /// dedicated work when `control` is cancelled or its deadline is reached.
    fn detect<'a>(
        &'a self,
        request: &'a FileTypeDetectionRequest,
        control: DetectionControl,
    ) -> FileTypeDetectionFuture<'a>;
}

/// Validated timeout, concurrency, and queue limits for the runner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileTypeDetectionRunnerConfig {
    timeout: Duration,
    maximum_concurrency: usize,
    maximum_queue: usize,
}

impl FileTypeDetectionRunnerConfig {
    /// Creates bounded runner policy shared by embedded and future sidecar adapters.
    ///
    /// # Errors
    ///
    /// Returns an error for zero/excessive timeout or concurrency, or an excessive wait queue.
    pub const fn new(
        timeout: Duration,
        maximum_concurrency: usize,
        maximum_queue: usize,
    ) -> Result<Self, FileTypeContractError> {
        if timeout.is_zero() || timeout.as_nanos() > MAX_DETECTION_TIMEOUT.as_nanos() {
            return Err(FileTypeContractError::Timeout);
        }
        if maximum_concurrency == 0 || maximum_concurrency > MAX_DETECTION_CONCURRENCY {
            return Err(FileTypeContractError::Concurrency);
        }
        if maximum_queue > MAX_DETECTION_QUEUE {
            return Err(FileTypeContractError::Queue);
        }
        Ok(Self {
            timeout,
            maximum_concurrency,
            maximum_queue,
        })
    }
}

struct FileTypeDetectionRunnerInner {
    semaphore: Semaphore,
    admitted: AtomicUsize,
    maximum_admitted: usize,
}

/// Bounded executor for optional detector adapters.
#[derive(Clone)]
pub struct FileTypeDetectionRunner {
    config: FileTypeDetectionRunnerConfig,
    inner: Arc<FileTypeDetectionRunnerInner>,
}

impl FileTypeDetectionRunner {
    #[must_use]
    /// Creates a runner with validated limits.
    pub fn new(config: FileTypeDetectionRunnerConfig) -> Self {
        Self {
            config,
            inner: Arc::new(FileTypeDetectionRunnerInner {
                semaphore: Semaphore::new(config.maximum_concurrency),
                admitted: AtomicUsize::new(0),
                maximum_admitted: config.maximum_concurrency.saturating_add(config.maximum_queue),
            }),
        }
    }

    /// Runs one advisory detection inside the total queue + inference deadline.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "the semaphore permit intentionally spans adapter inference"
    )]
    pub async fn detect(
        &self,
        detector: &dyn FileTypeDetector,
        request: &FileTypeDetectionRequest,
        cancellation: &DetectionCancellation,
    ) -> FileTypeDetectionOutcome {
        if cancellation.is_cancelled() {
            return FileTypeDetectionOutcome::NotDetected(DetectionFailure::Cancelled);
        }
        let Some(_admission) = AdmissionGuard::try_enter(&self.inner) else {
            return FileTypeDetectionOutcome::NotDetected(DetectionFailure::QueueFull);
        };
        let deadline = Instant::now() + self.config.timeout;
        let permit = tokio::select! {
            biased;
            () = cancellation.cancelled() => return FileTypeDetectionOutcome::NotDetected(DetectionFailure::Cancelled),
            result = tokio::time::timeout_at(deadline, self.inner.semaphore.acquire()) => result,
        };
        let _permit = match permit {
            Err(_) => return FileTypeDetectionOutcome::NotDetected(DetectionFailure::TimedOut),
            Ok(Err(_)) => {
                return FileTypeDetectionOutcome::NotDetected(DetectionFailure::DetectorUnavailable);
            }
            Ok(Ok(permit)) => permit,
        };
        let descriptor = detector.descriptor();
        let control = DetectionControl::new(deadline);
        let detection_future = detector.detect(request, control.clone());
        tokio::pin!(detection_future);
        let detection = tokio::select! {
            biased;
            () = cancellation.cancelled() => {
                control.cancel();
                return FileTypeDetectionOutcome::NotDetected(DetectionFailure::Cancelled);
            },
            () = tokio::time::sleep_until(deadline) => {
                control.cancel();
                return FileTypeDetectionOutcome::NotDetected(DetectionFailure::TimedOut);
            },
            result = &mut detection_future => result,
        };
        let candidate = match detection {
            Err(error) => {
                let failure = match error.kind {
                    DetectorErrorKind::Cancelled => DetectionFailure::Cancelled,
                    DetectorErrorKind::TimedOut => DetectionFailure::TimedOut,
                    DetectorErrorKind::Unavailable => DetectionFailure::DetectorUnavailable,
                    DetectorErrorKind::Unsupported => DetectionFailure::Unsupported,
                    DetectorErrorKind::SourceChanged => DetectionFailure::SourceChanged,
                    DetectorErrorKind::ResourceLimit => DetectionFailure::ResourceLimit,
                    DetectorErrorKind::Internal => DetectionFailure::Internal,
                    DetectorErrorKind::InvalidOutput => DetectionFailure::InvalidOutput,
                };
                return FileTypeDetectionOutcome::NotDetected(failure);
            }
            Ok(candidate) => candidate,
        };
        if detector.descriptor() != descriptor {
            return FileTypeDetectionOutcome::NotDetected(DetectionFailure::ModelChanged);
        }
        let extension_assessment = assess_extension(
            request.claimed_extension(),
            &candidate.extensions,
            candidate.decision,
        );
        FileTypeDetectionOutcome::Detected(Box::new(DetectedFileType {
            label: candidate.label,
            mime_type: candidate.mime_type,
            group: candidate.group,
            score: candidate.score,
            decision: candidate.decision,
            descriptor,
            extension_assessment,
            source_id: request.source_id,
            source_fingerprint: request.source_fingerprint.clone(),
        }))
    }
}

struct AdmissionGuard<'a> {
    admitted: &'a AtomicUsize,
}

impl<'a> AdmissionGuard<'a> {
    fn try_enter(inner: &'a FileTypeDetectionRunnerInner) -> Option<Self> {
        inner
            .admitted
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                (current < inner.maximum_admitted).then_some(current + 1)
            })
            .ok()?;
        Some(Self {
            admitted: &inner.admitted,
        })
    }
}

impl Drop for AdmissionGuard<'_> {
    fn drop(&mut self) {
        self.admitted.fetch_sub(1, Ordering::AcqRel);
    }
}

fn assess_extension(
    claimed_extension: Option<&str>,
    detected_extensions: &[String],
    decision: DetectionDecision,
) -> ExtensionAssessment {
    if decision != DetectionDecision::Trusted || detected_extensions.is_empty() {
        return ExtensionAssessment::Inconclusive;
    }
    let Some(claimed_extension) = claimed_extension else {
        return ExtensionAssessment::Inconclusive;
    };
    if detected_extensions
        .iter()
        .any(|extension| extension.eq_ignore_ascii_case(claimed_extension))
    {
        ExtensionAssessment::Match
    } else {
        ExtensionAssessment::Mismatch
    }
}

/// One deterministic fake response for a request identifier.
#[derive(Debug)]
pub struct FakeDetectionResponse {
    delay: Duration,
    action: FakeDetectionAction,
}

#[derive(Debug)]
enum FakeDetectionAction {
    Return(Result<FileTypeCandidate, DetectorError>),
    Pending,
}

impl FakeDetectionResponse {
    #[must_use]
    /// Returns the supplied candidate.
    pub const fn detected(candidate: FileTypeCandidate) -> Self {
        Self {
            delay: Duration::ZERO,
            action: FakeDetectionAction::Return(Ok(candidate)),
        }
    }

    #[must_use]
    /// Returns one normalized detector failure.
    pub const fn failed(kind: DetectorErrorKind) -> Self {
        Self {
            delay: Duration::ZERO,
            action: FakeDetectionAction::Return(Err(DetectorError::new(kind))),
        }
    }

    #[must_use]
    /// Never completes, allowing deterministic timeout and cancellation tests.
    pub const fn pending() -> Self {
        Self {
            delay: Duration::ZERO,
            action: FakeDetectionAction::Pending,
        }
    }

    #[must_use]
    /// Delays this response using Tokio time.
    pub const fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

/// Deterministic detector fake scripted by request UUID.
pub struct FakeFileTypeDetector {
    descriptor: DetectorDescriptor,
    scripts: Mutex<HashMap<Uuid, VecDeque<FakeDetectionResponse>>>,
    calls: Mutex<Vec<Uuid>>,
}

impl FakeFileTypeDetector {
    #[must_use]
    /// Builds ordered response queues per request identifier.
    pub fn scripted(
        descriptor: DetectorDescriptor,
        responses: impl IntoIterator<Item = (Uuid, FakeDetectionResponse)>,
    ) -> Self {
        let mut scripts: HashMap<Uuid, VecDeque<FakeDetectionResponse>> = HashMap::new();
        for (request_id, response) in responses {
            scripts.entry(request_id).or_default().push_back(response);
        }
        Self {
            descriptor,
            scripts: Mutex::new(scripts),
            calls: Mutex::new(Vec::new()),
        }
    }

    /// Returns exact fake invocation order without native source data.
    ///
    /// # Errors
    ///
    /// Returns a redacted unavailable error if a test poisoned the fake lock.
    pub fn calls(&self) -> Result<Vec<Uuid>, DetectorError> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .map_err(|_| DetectorError::new(DetectorErrorKind::Unavailable))
    }
}

impl FileTypeDetector for FakeFileTypeDetector {
    fn descriptor(&self) -> DetectorDescriptor {
        self.descriptor.clone()
    }

    fn detect<'a>(
        &'a self,
        request: &'a FileTypeDetectionRequest,
        _control: DetectionControl,
    ) -> FileTypeDetectionFuture<'a> {
        Box::pin(async move {
            self.calls
                .lock()
                .map_err(|_| DetectorError::new(DetectorErrorKind::Unavailable))?
                .push(request.request_id());
            let response = self
                .scripts
                .lock()
                .map_err(|_| DetectorError::new(DetectorErrorKind::Unavailable))?
                .get_mut(&request.request_id())
                .and_then(VecDeque::pop_front)
                .ok_or_else(|| DetectorError::new(DetectorErrorKind::Unavailable))?;
            if !response.delay.is_zero() {
                tokio::time::sleep(response.delay).await;
            }
            match response.action {
                FakeDetectionAction::Return(result) => result,
                FakeDetectionAction::Pending => future::pending().await,
            }
        })
    }
}

/// Validation errors for public file-type detection contracts.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum FileTypeContractError {
    /// The native source identity or request identifier is invalid.
    #[error("file type source is invalid")]
    Source,
    /// A claimed or detected extension is invalid.
    #[error("file type extension is invalid")]
    Extension,
    /// Detector output text or structure is invalid.
    #[error("file type detector output is invalid")]
    Output,
    /// A confidence score is outside the closed interval.
    #[error("file type confidence score is invalid")]
    Score,
    /// The timeout is zero or above the hard limit.
    #[error("file type detection timeout is invalid")]
    Timeout,
    /// The concurrency is zero or above the hard limit.
    #[error("file type detection concurrency is invalid")]
    Concurrency,
    /// The wait queue is above the hard limit.
    #[error("file type detection queue is invalid")]
    Queue,
}

fn validate_ascii_text(value: &str, maximum_bytes: usize) -> Result<(), FileTypeContractError> {
    if value.is_empty()
        || value.len() > maximum_bytes
        || !value.is_ascii()
        || value.chars().any(char::is_control)
    {
        return Err(FileTypeContractError::Output);
    }
    Ok(())
}

fn validate_mime_type(value: &str) -> Result<(), FileTypeContractError> {
    validate_ascii_text(value, MAX_MIME_TYPE_BYTES)?;
    let mut components = value.split('/');
    let type_name = components.next().unwrap_or_default();
    let subtype = components.next().unwrap_or_default();
    if type_name.is_empty()
        || subtype.is_empty()
        || components.next().is_some()
        || value.bytes().any(|byte| byte.is_ascii_whitespace())
    {
        return Err(FileTypeContractError::Output);
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};

    use super::*;

    fn source_path() -> NativePathKey {
        #[cfg(unix)]
        let path = Path::new("/private/fake/image.bin");
        #[cfg(windows)]
        let path = Path::new(r"C:\private\fake\image.bin");
        NativePathKey::from_absolute_path(path)
            .unwrap_or_else(|error| unreachable!("test source path must be valid: {error}"))
    }

    fn file_id() -> NativeFileIdKey {
        #[cfg(unix)]
        let parts = NativeFileIdParts::Unix { device: 1, inode: 2 };
        #[cfg(windows)]
        let parts = NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: [2; 16],
        };
        NativeFileIdKey::from_parts(parts)
            .unwrap_or_else(|error| unreachable!("test file ID must be valid: {error}"))
    }

    fn fingerprint() -> FileTypeSourceFingerprint {
        FileTypeSourceFingerprint::new(file_id(), 123, 10, 20)
            .unwrap_or_else(|error| unreachable!("test fingerprint must be valid: {error}"))
    }

    fn request(request_id: Uuid, extension: Option<&str>) -> FileTypeDetectionRequest {
        FileTypeDetectionRequest::new(
            request_id,
            Uuid::new_v4(),
            source_path(),
            fingerprint(),
            extension,
        )
        .unwrap_or_else(|error| unreachable!("test request must be valid: {error}"))
    }

    fn descriptor() -> DetectorDescriptor {
        DetectorDescriptor::new("fake", "adapter-1", "model-1", "highConfidence")
            .unwrap_or_else(|error| unreachable!("test descriptor must be valid: {error}"))
    }

    fn score(value: u32) -> ConfidenceScore {
        ConfidenceScore::from_parts(value)
            .unwrap_or_else(|error| unreachable!("test score must be valid: {error}"))
    }

    fn candidate(value: u32, decision: DetectionDecision) -> FileTypeCandidate {
        FileTypeCandidate::new("png", "image/png", "image", score(value), decision, ["png"])
            .unwrap_or_else(|error| unreachable!("test candidate must be valid: {error}"))
    }

    fn config(concurrency: usize, queue: usize) -> FileTypeDetectionRunnerConfig {
        FileTypeDetectionRunnerConfig::new(Duration::from_millis(500), concurrency, queue)
            .unwrap_or_else(|error| unreachable!("test config must be valid: {error}"))
    }

    struct ControlledActivityGuard {
        active: Arc<AtomicUsize>,
        cancellation_observed: Arc<AtomicBool>,
        control: DetectionControl,
    }

    impl Drop for ControlledActivityGuard {
        fn drop(&mut self) {
            self.cancellation_observed
                .store(self.control.is_cancelled(), Ordering::Release);
            self.active.fetch_sub(1, Ordering::AcqRel);
        }
    }

    struct ControlledPendingDetector {
        active: Arc<AtomicUsize>,
        cancellation_observed: Arc<AtomicBool>,
    }

    impl FileTypeDetector for ControlledPendingDetector {
        fn descriptor(&self) -> DetectorDescriptor {
            descriptor()
        }

        fn detect<'a>(
            &'a self,
            _request: &'a FileTypeDetectionRequest,
            control: DetectionControl,
        ) -> FileTypeDetectionFuture<'a> {
            Box::pin(async move {
                self.active.fetch_add(1, Ordering::AcqRel);
                let _activity = ControlledActivityGuard {
                    active: Arc::clone(&self.active),
                    cancellation_observed: Arc::clone(&self.cancellation_observed),
                    control,
                };
                future::pending().await
            })
        }
    }

    #[test]
    fn contracts_are_ascii_bounded_and_path_debug_is_redacted() {
        assert!(ConfidenceScore::from_parts(1_000_000).is_ok());
        assert!(ConfidenceScore::from_parts(1_000_001).is_err());
        assert!(DetectorDescriptor::new("détecteur", "1", "1", "mode").is_err());
        assert!(
            FileTypeCandidate::new(
                "png",
                "image",
                "image",
                score(1),
                DetectionDecision::Trusted,
                ["png"]
            )
            .is_err()
        );
        assert!(FileTypeDetectionRunnerConfig::new(Duration::ZERO, 1, 0).is_err());
        assert!(FileTypeDetectionRunnerConfig::new(Duration::from_secs(1), 0, 0).is_err());
        let request = request(Uuid::new_v4(), Some("png"));
        let debug = format!("{request:?}");
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("/private/fake"));
    }

    #[test]
    fn compound_extensions_are_canonical_and_bounded() {
        for extension in ["tar.gz", "tar.bz2", "jpeg"] {
            assert!(valid_extension(extension));
        }
        for extension in [".gz", "gz.", "tar..gz", "tar/gz"] {
            assert!(!valid_extension(extension));
        }
        assert!(
            FileTypeCandidate::new(
                "gzip",
                "application/gzip",
                "archive",
                score(990_000),
                DetectionDecision::Trusted,
                ["gz", "tar.gz"],
            )
            .is_ok()
        );
    }

    #[tokio::test]
    async fn fake_returns_versioned_scored_and_source_fenced_detection() {
        let request_id = Uuid::new_v4();
        let request = request(request_id, Some("PNG"));
        let detector = FakeFileTypeDetector::scripted(
            descriptor(),
            [(
                request_id,
                FakeDetectionResponse::detected(candidate(975_000, DetectionDecision::Trusted)),
            )],
        );
        let outcome = FileTypeDetectionRunner::new(config(1, 0))
            .detect(&detector, &request, &DetectionCancellation::default())
            .await;
        let FileTypeDetectionOutcome::Detected(detected) = outcome else {
            unreachable!("scripted detection must succeed")
        };
        assert_eq!(detected.score.parts(), 975_000);
        assert_eq!(detected.decision, DetectionDecision::Trusted);
        assert_eq!(detected.descriptor.model_version(), "model-1");
        assert_eq!(detected.extension_assessment, ExtensionAssessment::Match);
        assert_eq!(detected.source_id(), request.source_id());
        assert!(detected.source_fingerprint() == request.source_fingerprint());
        assert_eq!(
            detector
                .calls()
                .unwrap_or_else(|error| unreachable!("fake calls must be readable: {error}")),
            vec![request_id]
        );
    }

    #[tokio::test]
    async fn generic_fallback_is_inconclusive_even_at_maximum_score() {
        let request_id = Uuid::new_v4();
        let request = request(request_id, Some("jpg"));
        let detector = FakeFileTypeDetector::scripted(
            descriptor(),
            [(
                request_id,
                FakeDetectionResponse::detected(candidate(
                    MAX_CONFIDENCE_PARTS,
                    DetectionDecision::GenericFallback,
                )),
            )],
        );
        let outcome = FileTypeDetectionRunner::new(config(1, 0))
            .detect(&detector, &request, &DetectionCancellation::default())
            .await;
        assert!(matches!(
            outcome,
            FileTypeDetectionOutcome::Detected(detected)
                if detected.extension_assessment == ExtensionAssessment::Inconclusive
        ));
    }

    #[tokio::test]
    async fn trusted_extension_difference_is_a_mismatch_regardless_of_score() {
        let request_id = Uuid::new_v4();
        let detector = FakeFileTypeDetector::scripted(
            descriptor(),
            [(
                request_id,
                FakeDetectionResponse::detected(candidate(1, DetectionDecision::Trusted)),
            )],
        );
        let outcome = FileTypeDetectionRunner::new(config(1, 0))
            .detect(
                &detector,
                &request(request_id, Some("jpg")),
                &DetectionCancellation::default(),
            )
            .await;
        assert!(matches!(
            outcome,
            FileTypeDetectionOutcome::Detected(detected)
                if detected.extension_assessment == ExtensionAssessment::Mismatch
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn timeout_is_deterministic_and_returns_no_candidate() {
        let request_id = Uuid::new_v4();
        let detector = FakeFileTypeDetector::scripted(
            descriptor(),
            [(
                request_id,
                FakeDetectionResponse::detected(candidate(950_000, DetectionDecision::Trusted))
                    .after(Duration::from_secs(2)),
            )],
        );
        let outcome = FileTypeDetectionRunner::new(config(1, 0))
            .detect(
                &detector,
                &request(request_id, None),
                &DetectionCancellation::default(),
            )
            .await;
        assert_eq!(
            outcome,
            FileTypeDetectionOutcome::NotDetected(DetectionFailure::TimedOut)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn timeout_cancels_adapter_control_and_releases_capacity() {
        let active = Arc::new(AtomicUsize::new(0));
        let cancellation_observed = Arc::new(AtomicBool::new(false));
        let detector = ControlledPendingDetector {
            active: Arc::clone(&active),
            cancellation_observed: Arc::clone(&cancellation_observed),
        };
        let runner = FileTypeDetectionRunner::new(config(1, 0));
        let outcome = runner
            .detect(
                &detector,
                &request(Uuid::new_v4(), None),
                &DetectionCancellation::default(),
            )
            .await;
        assert_eq!(
            outcome,
            FileTypeDetectionOutcome::NotDetected(DetectionFailure::TimedOut)
        );
        assert_eq!(active.load(Ordering::Acquire), 0);
        assert!(cancellation_observed.load(Ordering::Acquire));

        let request_id = Uuid::new_v4();
        let succeeding = FakeFileTypeDetector::scripted(
            descriptor(),
            [(
                request_id,
                FakeDetectionResponse::detected(candidate(900_000, DetectionDecision::Trusted)),
            )],
        );
        assert!(matches!(
            runner
                .detect(
                    &succeeding,
                    &request(request_id, None),
                    &DetectionCancellation::default(),
                )
                .await,
            FileTypeDetectionOutcome::Detected(_)
        ));
    }

    #[tokio::test]
    async fn pre_cancellation_wins_without_calling_the_detector() {
        let request_id = Uuid::new_v4();
        let detector =
            FakeFileTypeDetector::scripted(descriptor(), [(request_id, FakeDetectionResponse::pending())]);
        let cancellation = DetectionCancellation::default();
        assert!(cancellation.cancel());
        let outcome = FileTypeDetectionRunner::new(config(1, 0))
            .detect(&detector, &request(request_id, None), &cancellation)
            .await;
        assert_eq!(
            outcome,
            FileTypeDetectionOutcome::NotDetected(DetectionFailure::Cancelled)
        );
        assert_eq!(
            detector
                .calls()
                .unwrap_or_else(|error| unreachable!("fake calls must be readable: {error}")),
            Vec::<Uuid>::new()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn mid_flight_cancellation_drops_the_adapter_future_and_suppresses_late_results() {
        struct LateResultDetector {
            candidate: FileTypeCandidate,
            completed: Arc<AtomicBool>,
        }

        impl FileTypeDetector for LateResultDetector {
            fn descriptor(&self) -> DetectorDescriptor {
                descriptor()
            }

            fn detect<'a>(
                &'a self,
                _request: &'a FileTypeDetectionRequest,
                _control: DetectionControl,
            ) -> FileTypeDetectionFuture<'a> {
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    self.completed.store(true, Ordering::Release);
                    Ok(self.candidate.clone())
                })
            }
        }

        let completed = Arc::new(AtomicBool::new(false));
        let detector = Arc::new(LateResultDetector {
            candidate: candidate(950_000, DetectionDecision::Trusted),
            completed: Arc::clone(&completed),
        });
        let cancellation = DetectionCancellation::default();
        let runner = FileTypeDetectionRunner::new(config(1, 0));
        let request = request(Uuid::new_v4(), Some("png"));
        let task_detector = Arc::clone(&detector);
        let task_cancellation = cancellation.clone();
        let task = tokio::spawn(async move {
            runner
                .detect(task_detector.as_ref(), &request, &task_cancellation)
                .await
        });
        tokio::task::yield_now().await;
        assert!(cancellation.cancel());
        assert_eq!(
            task.await
                .unwrap_or_else(|error| unreachable!("detection task must join: {error}")),
            FileTypeDetectionOutcome::NotDetected(DetectionFailure::Cancelled)
        );
        tokio::time::advance(Duration::from_secs(2)).await;
        tokio::task::yield_now().await;
        assert!(!completed.load(Ordering::Acquire));
    }

    #[tokio::test]
    async fn descriptor_change_during_inference_fails_closed() {
        struct ChangingDescriptorDetector {
            descriptor_calls: AtomicUsize,
            candidate: FileTypeCandidate,
        }

        impl FileTypeDetector for ChangingDescriptorDetector {
            fn descriptor(&self) -> DetectorDescriptor {
                let version = if self.descriptor_calls.fetch_add(1, Ordering::AcqRel) == 0 {
                    "model-1"
                } else {
                    "model-2"
                };
                DetectorDescriptor::new("changing", "adapter-1", version, "mode")
                    .unwrap_or_else(|error| unreachable!("test descriptor must be valid: {error}"))
            }

            fn detect<'a>(
                &'a self,
                _request: &'a FileTypeDetectionRequest,
                _control: DetectionControl,
            ) -> FileTypeDetectionFuture<'a> {
                Box::pin(future::ready(Ok(self.candidate.clone())))
            }
        }

        let detector = ChangingDescriptorDetector {
            descriptor_calls: AtomicUsize::new(0),
            candidate: candidate(950_000, DetectionDecision::Trusted),
        };
        assert_eq!(
            FileTypeDetectionRunner::new(config(1, 0))
                .detect(
                    &detector,
                    &request(Uuid::new_v4(), Some("png")),
                    &DetectionCancellation::default(),
                )
                .await,
            FileTypeDetectionOutcome::NotDetected(DetectionFailure::ModelChanged)
        );
    }

    #[tokio::test]
    async fn concurrency_and_queue_are_bounded_fail_closed() {
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let detector = Arc::new(FakeFileTypeDetector::scripted(
            descriptor(),
            [
                (first_id, FakeDetectionResponse::pending()),
                (
                    second_id,
                    FakeDetectionResponse::detected(candidate(950_000, DetectionDecision::Trusted)),
                ),
            ],
        ));
        let runner = FileTypeDetectionRunner::new(config(1, 0));
        let first_runner = runner.clone();
        let first_detector = Arc::clone(&detector);
        let first = tokio::spawn(async move {
            first_runner
                .detect(
                    first_detector.as_ref(),
                    &request(first_id, None),
                    &DetectionCancellation::default(),
                )
                .await
        });
        tokio::task::yield_now().await;
        let second = runner
            .detect(
                detector.as_ref(),
                &request(second_id, None),
                &DetectionCancellation::default(),
            )
            .await;
        assert_eq!(
            second,
            FileTypeDetectionOutcome::NotDetected(DetectionFailure::QueueFull)
        );
        first.abort();
        let _ = first.await;
    }

    #[tokio::test(start_paused = true)]
    async fn one_queued_detection_waits_for_the_permit_then_succeeds() {
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let detector = Arc::new(FakeFileTypeDetector::scripted(
            descriptor(),
            [
                (
                    first_id,
                    FakeDetectionResponse::detected(candidate(950_000, DetectionDecision::Trusted))
                        .after(Duration::from_millis(100)),
                ),
                (
                    second_id,
                    FakeDetectionResponse::detected(candidate(950_000, DetectionDecision::Trusted)),
                ),
            ],
        ));
        let runner = FileTypeDetectionRunner::new(config(1, 1));
        let first_runner = runner.clone();
        let first_detector = Arc::clone(&detector);
        let first = tokio::spawn(async move {
            first_runner
                .detect(
                    first_detector.as_ref(),
                    &request(first_id, Some("png")),
                    &DetectionCancellation::default(),
                )
                .await
        });
        tokio::task::yield_now().await;
        let second_runner = runner.clone();
        let second_detector = Arc::clone(&detector);
        let second = tokio::spawn(async move {
            second_runner
                .detect(
                    second_detector.as_ref(),
                    &request(second_id, Some("png")),
                    &DetectionCancellation::default(),
                )
                .await
        });
        tokio::task::yield_now().await;
        assert_eq!(
            detector
                .calls()
                .unwrap_or_else(|error| unreachable!("fake calls must be readable: {error}")),
            vec![first_id]
        );
        tokio::time::advance(Duration::from_millis(100)).await;
        let first = first
            .await
            .unwrap_or_else(|error| unreachable!("first detection must join: {error}"));
        let second = second
            .await
            .unwrap_or_else(|error| unreachable!("second detection must join: {error}"));
        assert!(matches!(first, FileTypeDetectionOutcome::Detected(_)));
        assert!(matches!(second, FileTypeDetectionOutcome::Detected(_)));
        assert_eq!(
            detector
                .calls()
                .unwrap_or_else(|error| unreachable!("fake calls must be readable: {error}")),
            vec![first_id, second_id]
        );
    }

    #[tokio::test]
    async fn detector_failures_and_missing_scripts_fail_closed() {
        let cases = [
            (
                Uuid::new_v4(),
                DetectorErrorKind::Unsupported,
                DetectionFailure::Unsupported,
            ),
            (
                Uuid::new_v4(),
                DetectorErrorKind::SourceChanged,
                DetectionFailure::SourceChanged,
            ),
            (
                Uuid::new_v4(),
                DetectorErrorKind::ResourceLimit,
                DetectionFailure::ResourceLimit,
            ),
            (
                Uuid::new_v4(),
                DetectorErrorKind::Internal,
                DetectionFailure::Internal,
            ),
            (
                Uuid::new_v4(),
                DetectorErrorKind::InvalidOutput,
                DetectionFailure::InvalidOutput,
            ),
        ];
        let missing_id = Uuid::new_v4();
        let detector = FakeFileTypeDetector::scripted(
            descriptor(),
            cases
                .iter()
                .map(|(request_id, kind, _)| (*request_id, FakeDetectionResponse::failed(*kind))),
        );
        let runner = FileTypeDetectionRunner::new(config(1, 0));
        for (request_id, _, expected) in cases {
            assert_eq!(
                runner
                    .detect(
                        &detector,
                        &request(request_id, None),
                        &DetectionCancellation::default(),
                    )
                    .await,
                FileTypeDetectionOutcome::NotDetected(expected)
            );
        }
        assert_eq!(
            runner
                .detect(
                    &detector,
                    &request(missing_id, None),
                    &DetectionCancellation::default(),
                )
                .await,
            FileTypeDetectionOutcome::NotDetected(DetectionFailure::DetectorUnavailable)
        );
    }
}
