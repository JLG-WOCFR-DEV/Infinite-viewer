//! Deferred, bounded scheduling and source-fenced caching for optional file-type detection.
//!
//! This crate is deliberately downstream of scanning and catalogue reconciliation. Callers submit
//! an already validated native request without awaiting inference on the scan loop. Native paths
//! remain inside the request and detector; neither scheduler results nor diagnostics expose them.

#![deny(missing_docs)]

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use atlas_file_type_core::{
    DetectedFileType, DetectionCancellation, DetectorDescriptor, FileTypeContractError,
    FileTypeDetectionOutcome, FileTypeDetectionRequest, FileTypeDetectionRunner,
    FileTypeDetectionRunnerConfig, FileTypeDetector,
};
use atlas_native_file_id::NativeFileIdKey;
use thiserror::Error;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use uuid::Uuid;

/// Hard upper bound for successful advisory results retained in memory.
pub const MAX_DETECTION_CACHE_ENTRIES: usize = 100_000;

/// Validated deferred scheduling, detection, and cache limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeferredFileTypeSchedulerConfig {
    runner: FileTypeDetectionRunnerConfig,
    maximum_admitted: usize,
    maximum_cache_entries: usize,
}

impl DeferredFileTypeSchedulerConfig {
    /// Creates one bounded policy for post-scan detection.
    ///
    /// `maximum_queue` counts calls waiting behind `maximum_concurrency`; both are enforced before
    /// a Tokio task is spawned. The same limits are passed to the core runner as a second fence.
    ///
    /// # Errors
    ///
    /// Returns a redacted configuration error for an invalid runner policy or a zero/excessive
    /// cache capacity.
    pub fn new(
        timeout: Duration,
        maximum_concurrency: usize,
        maximum_queue: usize,
        maximum_cache_entries: usize,
    ) -> Result<Self, DeferredSchedulerConfigError> {
        let runner = FileTypeDetectionRunnerConfig::new(timeout, maximum_concurrency, maximum_queue)
            .map_err(|_error| DeferredSchedulerConfigError::RunnerPolicy)?;
        if maximum_cache_entries == 0 || maximum_cache_entries > MAX_DETECTION_CACHE_ENTRIES {
            return Err(DeferredSchedulerConfigError::CacheCapacity);
        }
        let maximum_admitted = maximum_concurrency
            .checked_add(maximum_queue)
            .ok_or(DeferredSchedulerConfigError::RunnerPolicy)?;
        Ok(Self {
            runner,
            maximum_admitted,
            maximum_cache_entries,
        })
    }

    #[must_use]
    /// Returns the maximum number of retained successful detections.
    pub const fn maximum_cache_entries(self) -> usize {
        self.maximum_cache_entries
    }
}

/// Redacted validation failures for scheduler limits.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum DeferredSchedulerConfigError {
    /// The core timeout, concurrency, or queue policy is outside its hard bounds.
    #[error("deferred file type runner policy is invalid")]
    RunnerPolicy,
    /// The in-memory cache capacity is zero or above its hard bound.
    #[error("deferred file type cache capacity is invalid")]
    CacheCapacity,
}

impl From<FileTypeContractError> for DeferredSchedulerConfigError {
    fn from(_error: FileTypeContractError) -> Self {
        Self::RunnerPolicy
    }
}

/// Immediate, redacted refusal to admit a deferred detection.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum DeferredScheduleError {
    /// All bounded running and waiting slots are occupied.
    #[error("deferred file type queue is full")]
    QueueFull,
    /// The detector identity changed after the caller captured its catalogue snapshot.
    #[error("deferred file type detector changed")]
    DetectorChanged,
    /// No Tokio runtime is available or internal state is unavailable.
    #[error("deferred file type scheduler is unavailable")]
    Unavailable,
}

/// Redacted failure to receive a result from an unexpectedly terminated scheduler task.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
#[error("deferred file type result is unavailable")]
pub struct DeferredReceiveError;

/// Whether a result was computed or served from the exact source-fenced cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetectionOrigin {
    /// The detector was invoked for this request.
    Computed,
    /// An exact source, fingerprint, and detector descriptor match was found.
    Cache,
}

/// Path-free result of one deferred detection request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeferredDetectionResult {
    source_id: Uuid,
    origin: DetectionOrigin,
    outcome: FileTypeDetectionOutcome,
}

impl DeferredDetectionResult {
    #[must_use]
    /// Returns the stable catalogue location identifier supplied by the request.
    pub const fn source_id(&self) -> Uuid {
        self.source_id
    }

    #[must_use]
    /// Reports whether inference ran or the exact in-memory cache answered.
    pub const fn origin(&self) -> DetectionOrigin {
        self.origin
    }

    #[must_use]
    /// Returns the fail-closed core detection outcome.
    pub const fn outcome(&self) -> &FileTypeDetectionOutcome {
        &self.outcome
    }

    #[must_use]
    /// Consumes the wrapper and returns the fail-closed core detection outcome.
    pub fn into_outcome(self) -> FileTypeDetectionOutcome {
        self.outcome
    }
}

/// Observation handle for one admitted background detection.
///
/// Dropping a ticket detaches observation and does not cancel useful post-scan work. Call
/// [`Self::cancel`] explicitly when the source or owning scan is no longer relevant.
pub struct DeferredDetectionTicket {
    request_id: Uuid,
    source_id: Uuid,
    cancellation: Option<DetectionCancellation>,
    receiver: oneshot::Receiver<DeferredDetectionResult>,
}

/// Cloneable, path-free cancellation handle for one admitted detection.
///
/// The handle remains usable after the ticket is consumed by [`DeferredDetectionTicket::receive`],
/// allowing an outer coordinator to cancel and then await deterministic task cleanup.
#[derive(Clone, Debug)]
pub struct DeferredDetectionCancellation {
    cancellation: Option<DetectionCancellation>,
}

impl DeferredDetectionCancellation {
    #[must_use]
    /// Requests cooperative cancellation, returning `false` for cache hits or repeated calls.
    pub fn cancel(&self) -> bool {
        self.cancellation
            .as_ref()
            .is_some_and(DetectionCancellation::cancel)
    }
}

impl fmt::Debug for DeferredDetectionTicket {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeferredDetectionTicket")
            .field("request_id", &self.request_id)
            .field("source_id", &self.source_id)
            .field("cancellable", &self.cancellation.is_some())
            .finish_non_exhaustive()
    }
}

impl DeferredDetectionTicket {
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

    #[must_use]
    /// Returns a cancellation handle that outlives consumption of this ticket.
    pub fn cancellation_handle(&self) -> DeferredDetectionCancellation {
        DeferredDetectionCancellation {
            cancellation: self.cancellation.clone(),
        }
    }

    #[must_use]
    /// Requests cooperative cancellation of an admitted detector call.
    ///
    /// A cache hit is already complete and therefore returns `false`.
    pub fn cancel(&self) -> bool {
        self.cancellation
            .as_ref()
            .is_some_and(DetectionCancellation::cancel)
    }

    /// Waits for the path-free detection outcome.
    ///
    /// # Errors
    ///
    /// Returns a redacted error only if the internal task terminated without publishing an
    /// outcome. Detector failures remain ordinary [`FileTypeDetectionOutcome`] values.
    pub async fn receive(self) -> Result<DeferredDetectionResult, DeferredReceiveError> {
        self.receiver.await.map_err(|_error| DeferredReceiveError)
    }
}

/// Cloneable post-scan scheduler with bounded admission and an exact in-memory cache.
#[derive(Clone)]
pub struct DeferredFileTypeScheduler {
    detector: Arc<dyn FileTypeDetector>,
    runner: FileTypeDetectionRunner,
    admission: Arc<AdmissionCounter>,
    cache: Arc<Mutex<DetectionCache>>,
}

impl fmt::Debug for DeferredFileTypeScheduler {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeferredFileTypeScheduler")
            .field("maximum_admitted", &self.admission.maximum)
            .field("maximum_cache_entries", &self.cache_capacity())
            .finish_non_exhaustive()
    }
}

impl DeferredFileTypeScheduler {
    #[must_use]
    /// Creates a scheduler around one local detector adapter.
    pub fn new(detector: Arc<dyn FileTypeDetector>, config: DeferredFileTypeSchedulerConfig) -> Self {
        Self {
            detector,
            runner: FileTypeDetectionRunner::new(config.runner),
            admission: Arc::new(AdmissionCounter::new(config.maximum_admitted)),
            cache: Arc::new(Mutex::new(DetectionCache::new(config.maximum_cache_entries))),
        }
    }

    #[must_use]
    /// Returns the path-free detector identity used to query the durable catalogue cache.
    pub fn detector_descriptor(&self) -> DetectorDescriptor {
        self.detector.descriptor()
    }

    /// Admits a request without awaiting queue space or inference.
    ///
    /// Exact cache hits complete immediately and do not consume an admission slot. Cache misses
    /// spawn at most `maximum_concurrency + maximum_queue` tasks; the core runner separately
    /// enforces detector concurrency and the total queue-plus-inference deadline.
    ///
    /// # Errors
    ///
    /// Returns [`DeferredScheduleError::QueueFull`] immediately at capacity, or `Unavailable` if
    /// no runtime/internal state is available. No native path is included in either error.
    pub fn try_schedule(
        &self,
        request: FileTypeDetectionRequest,
    ) -> Result<DeferredDetectionTicket, DeferredScheduleError> {
        let descriptor = self.detector.descriptor();
        self.try_schedule_with_descriptor(request, descriptor)
    }

    /// Admits only when the detector still matches a caller-captured descriptor.
    ///
    /// # Errors
    ///
    /// Returns [`DeferredScheduleError::DetectorChanged`] before admission when the model changed,
    /// plus the same bounded errors as [`Self::try_schedule`].
    pub fn try_schedule_expected(
        &self,
        request: FileTypeDetectionRequest,
        expected_descriptor: &DetectorDescriptor,
    ) -> Result<DeferredDetectionTicket, DeferredScheduleError> {
        let descriptor = self.detector.descriptor();
        if descriptor != *expected_descriptor {
            return Err(DeferredScheduleError::DetectorChanged);
        }
        self.try_schedule_with_descriptor(request, descriptor)
    }

    fn try_schedule_with_descriptor(
        &self,
        request: FileTypeDetectionRequest,
        descriptor: DetectorDescriptor,
    ) -> Result<DeferredDetectionTicket, DeferredScheduleError> {
        let cache_key = CacheKey::from_request(&request);
        if let Some(detected) = self.lookup_cached(request.source_id(), &cache_key, &descriptor)? {
            return Ok(completed_ticket(
                request.request_id(),
                request.source_id(),
                detected,
            ));
        }

        let admission = self
            .admission
            .try_acquire()
            .ok_or(DeferredScheduleError::QueueFull)?;
        let runtime = Handle::try_current().map_err(|_error| DeferredScheduleError::Unavailable)?;
        let fence = self.prepare_submission(request.source_id(), &cache_key, &descriptor)?;
        let request_id = request.request_id();
        let source_id = request.source_id();
        let cancellation = DetectionCancellation::default();
        let task_cancellation = cancellation.clone();
        let (sender, receiver) = oneshot::channel();
        let detector = Arc::clone(&self.detector);
        let runner = self.runner.clone();
        let cache = Arc::clone(&self.cache);
        runtime.spawn(async move {
            let _admission = admission;
            let outcome = runner
                .detect(detector.as_ref(), &request, &task_cancellation)
                .await;
            let outcome = finish_detection(&cache, &fence, &descriptor, outcome);
            let _ = sender.send(DeferredDetectionResult {
                source_id,
                origin: DetectionOrigin::Computed,
                outcome,
            });
        });
        Ok(DeferredDetectionTicket {
            request_id,
            source_id,
            cancellation: Some(cancellation),
            receiver,
        })
    }

    /// Invalidates one source and fences every older in-flight result from re-entering the cache.
    ///
    /// Returns whether a completed cached result was removed.
    ///
    /// # Errors
    ///
    /// Returns a redacted unavailable error if internal cache state cannot be accessed.
    pub fn invalidate_source(&self, source_id: Uuid) -> Result<bool, DeferredScheduleError> {
        self.cache
            .lock()
            .map_err(|_error| DeferredScheduleError::Unavailable)
            .map(|mut cache| cache.invalidate_source(source_id))
    }

    /// Invalidates all cached and in-flight submissions, for example after a model replacement.
    ///
    /// # Errors
    ///
    /// Returns a redacted unavailable error if internal cache state cannot be accessed.
    pub fn invalidate_all(&self) -> Result<usize, DeferredScheduleError> {
        self.cache
            .lock()
            .map_err(|_error| DeferredScheduleError::Unavailable)
            .map(|mut cache| cache.invalidate_all())
    }

    /// Returns the number of retained successful results without exposing their evidence.
    ///
    /// # Errors
    ///
    /// Returns a redacted unavailable error if internal cache state cannot be accessed.
    pub fn cache_len(&self) -> Result<usize, DeferredScheduleError> {
        self.cache
            .lock()
            .map_err(|_error| DeferredScheduleError::Unavailable)
            .map(|cache| cache.records.len())
    }

    fn cache_capacity(&self) -> usize {
        self.cache.lock().map_or(0, |cache| cache.maximum_entries)
    }

    fn lookup_cached(
        &self,
        source_id: Uuid,
        cache_key: &CacheKey,
        descriptor: &DetectorDescriptor,
    ) -> Result<Option<DetectedFileType>, DeferredScheduleError> {
        self.cache
            .lock()
            .map_err(|_error| DeferredScheduleError::Unavailable)
            .map(|cache| cache.lookup(source_id, cache_key, descriptor))
    }

    fn prepare_submission(
        &self,
        source_id: Uuid,
        cache_key: &CacheKey,
        descriptor: &DetectorDescriptor,
    ) -> Result<CacheFence, DeferredScheduleError> {
        self.cache
            .lock()
            .map_err(|_error| DeferredScheduleError::Unavailable)
            .map(|mut cache| cache.prepare(source_id, cache_key.clone(), descriptor.clone()))
    }
}

fn completed_ticket(
    request_id: Uuid,
    source_id: Uuid,
    detected: DetectedFileType,
) -> DeferredDetectionTicket {
    let (sender, receiver) = oneshot::channel();
    let _ = sender.send(DeferredDetectionResult {
        source_id,
        origin: DetectionOrigin::Cache,
        outcome: FileTypeDetectionOutcome::Detected(Box::new(detected)),
    });
    DeferredDetectionTicket {
        request_id,
        source_id,
        cancellation: None,
        receiver,
    }
}

fn finish_detection(
    cache: &Mutex<DetectionCache>,
    fence: &CacheFence,
    expected_descriptor: &DetectorDescriptor,
    outcome: FileTypeDetectionOutcome,
) -> FileTypeDetectionOutcome {
    let Ok(mut cache) = cache.lock() else {
        return FileTypeDetectionOutcome::NotDetected(atlas_file_type_core::DetectionFailure::Internal);
    };
    if let Some(failure) = cache.stale_failure(fence) {
        return FileTypeDetectionOutcome::NotDetected(failure);
    }
    match &outcome {
        FileTypeDetectionOutcome::Detected(detected)
            if detected.descriptor == *expected_descriptor
                && detected.source_id() == fence.source_id
                && fence.cache_key.matches_detected_source(detected) =>
        {
            cache.insert_if_current(fence, detected.as_ref().clone());
            outcome
        }
        FileTypeDetectionOutcome::Detected(_) => {
            cache.finish_without_result(fence);
            FileTypeDetectionOutcome::NotDetected(atlas_file_type_core::DetectionFailure::InvalidOutput)
        }
        FileTypeDetectionOutcome::NotDetected(_) => {
            cache.finish_without_result(fence);
            outcome
        }
    }
}

struct AdmissionCounter {
    admitted: AtomicUsize,
    maximum: usize,
}

impl AdmissionCounter {
    const fn new(maximum: usize) -> Self {
        Self {
            admitted: AtomicUsize::new(0),
            maximum,
        }
    }

    fn try_acquire(self: &Arc<Self>) -> Option<AdmissionPermit> {
        self.admitted
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                (current < self.maximum).then_some(current + 1)
            })
            .ok()?;
        Some(AdmissionPermit {
            admission: Arc::clone(self),
        })
    }
}

struct AdmissionPermit {
    admission: Arc<AdmissionCounter>,
}

impl Drop for AdmissionPermit {
    fn drop(&mut self) {
        self.admission.admitted.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Eq, PartialEq)]
struct CacheKey {
    file_id: NativeFileIdKey,
    byte_size: u64,
    modified_seconds: i64,
    modified_nanoseconds: u32,
    claimed_extension: Option<String>,
}

impl CacheKey {
    fn from_request(request: &FileTypeDetectionRequest) -> Self {
        let source = request.source_fingerprint();
        Self {
            file_id: source.file_id().clone(),
            byte_size: source.byte_size(),
            modified_seconds: source.modified_seconds(),
            modified_nanoseconds: source.modified_nanoseconds(),
            claimed_extension: request.claimed_extension().map(ToOwned::to_owned),
        }
    }

    fn matches_detected_source(&self, detected: &DetectedFileType) -> bool {
        let source = detected.source_fingerprint();
        self.file_id == *source.file_id()
            && self.byte_size == source.byte_size()
            && self.modified_seconds == source.modified_seconds()
            && self.modified_nanoseconds == source.modified_nanoseconds()
    }
}

struct CacheFence {
    source_id: Uuid,
    cache_key: CacheKey,
    descriptor: DetectorDescriptor,
    epoch: u64,
    submission_token: u64,
}

struct DesiredDetection {
    cache_key: CacheKey,
    descriptor: DetectorDescriptor,
    submission_token: u64,
}

struct CacheRecord {
    cache_key: CacheKey,
    descriptor: DetectorDescriptor,
    detected: DetectedFileType,
    queue_token: u64,
}

struct DetectionCache {
    maximum_entries: usize,
    epoch: u64,
    next_submission_token: u64,
    desired: HashMap<Uuid, DesiredDetection>,
    records: HashMap<Uuid, CacheRecord>,
    insertion_order: VecDeque<(Uuid, u64)>,
    next_queue_token: u64,
}

impl DetectionCache {
    fn new(maximum_entries: usize) -> Self {
        Self {
            maximum_entries,
            epoch: 0,
            next_submission_token: 0,
            desired: HashMap::new(),
            records: HashMap::new(),
            insertion_order: VecDeque::new(),
            next_queue_token: 0,
        }
    }

    fn lookup(
        &self,
        source_id: Uuid,
        cache_key: &CacheKey,
        descriptor: &DetectorDescriptor,
    ) -> Option<DetectedFileType> {
        self.records.get(&source_id).and_then(|record| {
            (record.cache_key == *cache_key && record.descriptor == *descriptor)
                .then(|| record.detected.clone())
        })
    }

    fn prepare(
        &mut self,
        source_id: Uuid,
        cache_key: CacheKey,
        descriptor: DetectorDescriptor,
    ) -> CacheFence {
        self.remove_record(source_id);
        let submission_token = self.next_submission_token();
        self.desired.insert(
            source_id,
            DesiredDetection {
                cache_key: cache_key.clone(),
                descriptor: descriptor.clone(),
                submission_token,
            },
        );
        CacheFence {
            source_id,
            cache_key,
            descriptor,
            epoch: self.epoch,
            submission_token,
        }
    }

    fn insert_if_current(&mut self, fence: &CacheFence, detected: DetectedFileType) {
        if !self.fence_is_current(fence) {
            return;
        }
        self.next_queue_token = self.next_queue_token.wrapping_add(1);
        let queue_token = self.next_queue_token;
        self.records.insert(
            fence.source_id,
            CacheRecord {
                cache_key: fence.cache_key.clone(),
                descriptor: fence.descriptor.clone(),
                detected,
                queue_token,
            },
        );
        self.insertion_order.push_back((fence.source_id, queue_token));
        while self.records.len() > self.maximum_entries {
            if let Some((evicted, token)) = self.insertion_order.pop_front()
                && self
                    .records
                    .get(&evicted)
                    .is_some_and(|record| record.queue_token == token)
            {
                self.records.remove(&evicted);
                self.desired.remove(&evicted);
            }
        }
        self.compact_stale_queue();
    }

    fn finish_without_result(&mut self, fence: &CacheFence) {
        if self.fence_is_current(fence) && !self.records.contains_key(&fence.source_id) {
            self.desired.remove(&fence.source_id);
        }
    }

    fn invalidate_source(&mut self, source_id: Uuid) -> bool {
        let removed = self.remove_record(source_id);
        self.desired.remove(&source_id);
        removed
    }

    fn invalidate_all(&mut self) -> usize {
        let removed = self.records.len();
        self.epoch = self.epoch.wrapping_add(1);
        self.desired.clear();
        self.records.clear();
        self.insertion_order.clear();
        removed
    }

    fn fence_is_current(&self, fence: &CacheFence) -> bool {
        self.epoch == fence.epoch
            && self.desired.get(&fence.source_id).is_some_and(|desired| {
                desired.submission_token == fence.submission_token
                    && desired.cache_key == fence.cache_key
                    && desired.descriptor == fence.descriptor
            })
    }

    fn stale_failure(&self, fence: &CacheFence) -> Option<atlas_file_type_core::DetectionFailure> {
        if self.epoch != fence.epoch {
            Some(atlas_file_type_core::DetectionFailure::ModelChanged)
        } else if self.fence_is_current(fence) {
            None
        } else {
            Some(atlas_file_type_core::DetectionFailure::SourceChanged)
        }
    }

    fn next_submission_token(&mut self) -> u64 {
        self.next_submission_token = self.next_submission_token.wrapping_add(1);
        if self.next_submission_token == 0 {
            self.epoch = self.epoch.wrapping_add(1);
            self.next_submission_token = 1;
            self.desired.clear();
        }
        self.next_submission_token
    }

    fn remove_record(&mut self, source_id: Uuid) -> bool {
        self.records.remove(&source_id).is_some()
    }

    fn compact_stale_queue(&mut self) {
        if self.insertion_order.len() <= self.maximum_entries.saturating_mul(2) {
            return;
        }
        self.insertion_order.retain(|(source_id, token)| {
            self.records
                .get(source_id)
                .is_some_and(|record| record.queue_token == *token)
        });
    }
}

#[cfg(test)]
mod tests {
    use std::future;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use atlas_file_type_core::{
        ConfidenceScore, DetectionControl, DetectionDecision, DetectionFailure, DetectorError,
        DetectorErrorKind, FakeDetectionResponse, FakeFileTypeDetector, FileTypeCandidate,
        FileTypeDetectionFuture, FileTypeSourceFingerprint,
    };
    use atlas_native_file_id::NativeFileIdParts;
    use atlas_native_path_key::NativePathKey;
    use tokio::sync::Notify;

    use super::*;

    fn source_path() -> NativePathKey {
        #[cfg(unix)]
        let path = Path::new("/private/secret/source.bin");
        #[cfg(windows)]
        let path = Path::new(r"C:\private\secret\source.bin");
        NativePathKey::from_absolute_path(path)
            .unwrap_or_else(|error| unreachable!("test source path must be valid: {error}"))
    }

    fn file_id(inode: u8) -> NativeFileIdKey {
        #[cfg(unix)]
        let parts = NativeFileIdParts::Unix {
            device: 1,
            inode: u64::from(inode),
        };
        #[cfg(windows)]
        let parts = NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: [inode; 16],
        };
        NativeFileIdKey::from_parts(parts)
            .unwrap_or_else(|error| unreachable!("test file ID must be valid: {error}"))
    }

    fn fingerprint(inode: u8, size: u64, nanoseconds: u32) -> FileTypeSourceFingerprint {
        FileTypeSourceFingerprint::new(file_id(inode), size, 10, nanoseconds)
            .unwrap_or_else(|error| unreachable!("test fingerprint must be valid: {error}"))
    }

    fn request(
        request_id: Uuid,
        source_id: Uuid,
        fingerprint: FileTypeSourceFingerprint,
    ) -> FileTypeDetectionRequest {
        request_with_extension(request_id, source_id, fingerprint, "png")
    }

    fn request_with_extension(
        request_id: Uuid,
        source_id: Uuid,
        fingerprint: FileTypeSourceFingerprint,
        extension: &str,
    ) -> FileTypeDetectionRequest {
        FileTypeDetectionRequest::new(request_id, source_id, source_path(), fingerprint, Some(extension))
            .unwrap_or_else(|error| unreachable!("test request must be valid: {error}"))
    }

    fn descriptor(model: &str) -> DetectorDescriptor {
        DetectorDescriptor::new("fake", "adapter-1", model, "highConfidence")
            .unwrap_or_else(|error| unreachable!("test descriptor must be valid: {error}"))
    }

    fn candidate() -> FileTypeCandidate {
        FileTypeCandidate::new(
            "png",
            "image/png",
            "image",
            ConfidenceScore::from_parts(900_000)
                .unwrap_or_else(|error| unreachable!("test score must be valid: {error}")),
            DetectionDecision::Trusted,
            ["png"],
        )
        .unwrap_or_else(|error| unreachable!("test candidate must be valid: {error}"))
    }

    fn config(concurrency: usize, queue: usize, cache: usize) -> DeferredFileTypeSchedulerConfig {
        DeferredFileTypeSchedulerConfig::new(Duration::from_millis(500), concurrency, queue, cache)
            .unwrap_or_else(|error| unreachable!("test config must be valid: {error}"))
    }

    #[tokio::test]
    async fn exact_fingerprint_and_descriptor_hit_cache_without_detector_call() {
        let request_id = Uuid::new_v4();
        let source_id = Uuid::new_v4();
        let detector = Arc::new(FakeFileTypeDetector::scripted(
            descriptor("model-1"),
            [(request_id, FakeDetectionResponse::detected(candidate()))],
        ));
        let scheduler = DeferredFileTypeScheduler::new(detector.clone(), config(1, 1, 4));
        let source_request = request(request_id, source_id, fingerprint(2, 123, 20));

        let first = scheduler
            .try_schedule(source_request.clone())
            .unwrap_or_else(|error| unreachable!("first request must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("first result must arrive: {error}"));
        let second = scheduler
            .try_schedule(source_request)
            .unwrap_or_else(|error| unreachable!("cache lookup must succeed: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("cached result must arrive: {error}"));

        assert_eq!(first.origin(), DetectionOrigin::Computed);
        assert_eq!(second.origin(), DetectionOrigin::Cache);
        assert_eq!(detector.calls().unwrap_or_default(), vec![request_id]);
    }

    #[tokio::test]
    async fn changed_claimed_extension_recomputes_assessment() {
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let source_id = Uuid::new_v4();
        let source = fingerprint(2, 123, 20);
        let detector = Arc::new(FakeFileTypeDetector::scripted(
            descriptor("model-1"),
            [
                (first_id, FakeDetectionResponse::detected(candidate())),
                (second_id, FakeDetectionResponse::detected(candidate())),
            ],
        ));
        let scheduler = DeferredFileTypeScheduler::new(detector.clone(), config(1, 1, 4));

        let matching = scheduler
            .try_schedule(request_with_extension(first_id, source_id, source.clone(), "png"))
            .unwrap_or_else(|error| unreachable!("matching request must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("matching result must arrive: {error}"));
        let mismatching = scheduler
            .try_schedule(request_with_extension(second_id, source_id, source, "jpg"))
            .unwrap_or_else(|error| unreachable!("renamed request must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("renamed result must arrive: {error}"));

        let FileTypeDetectionOutcome::Detected(matching) = matching.outcome() else {
            unreachable!("matching request must be detected")
        };
        let FileTypeDetectionOutcome::Detected(mismatching) = mismatching.outcome() else {
            unreachable!("mismatching request must be detected")
        };
        assert_eq!(
            matching.extension_assessment,
            atlas_file_type_core::ExtensionAssessment::Match
        );
        assert_eq!(
            mismatching.extension_assessment,
            atlas_file_type_core::ExtensionAssessment::Mismatch
        );
        assert_eq!(detector.calls().unwrap_or_default(), vec![first_id, second_id]);
    }

    #[tokio::test]
    async fn changed_file_identity_size_or_mtime_invalidates_previous_result() {
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let source_id = Uuid::new_v4();
        let detector = Arc::new(FakeFileTypeDetector::scripted(
            descriptor("model-1"),
            [
                (first_id, FakeDetectionResponse::detected(candidate())),
                (second_id, FakeDetectionResponse::detected(candidate())),
            ],
        ));
        let scheduler = DeferredFileTypeScheduler::new(detector.clone(), config(1, 1, 4));

        let first = scheduler
            .try_schedule(request(first_id, source_id, fingerprint(2, 123, 20)))
            .unwrap_or_else(|error| unreachable!("first request must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("first result must arrive: {error}"));
        let second = scheduler
            .try_schedule(request(second_id, source_id, fingerprint(3, 124, 21)))
            .unwrap_or_else(|error| unreachable!("changed request must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("changed result must arrive: {error}"));

        assert_eq!(first.origin(), DetectionOrigin::Computed);
        assert_eq!(second.origin(), DetectionOrigin::Computed);
        assert_eq!(detector.calls().unwrap_or_default(), vec![first_id, second_id]);
        assert_eq!(scheduler.cache_len(), Ok(1));
    }

    struct VersionedDetector {
        version: AtomicUsize,
        calls: AtomicUsize,
    }

    impl VersionedDetector {
        fn set_version(&self, version: usize) {
            self.version.store(version, Ordering::Release);
        }
    }

    impl FileTypeDetector for VersionedDetector {
        fn descriptor(&self) -> DetectorDescriptor {
            descriptor(&format!("model-{}", self.version.load(Ordering::Acquire)))
        }

        fn detect<'a>(
            &'a self,
            _request: &'a FileTypeDetectionRequest,
            _control: DetectionControl,
        ) -> FileTypeDetectionFuture<'a> {
            self.calls.fetch_add(1, Ordering::AcqRel);
            Box::pin(future::ready(Ok(candidate())))
        }
    }

    #[tokio::test]
    async fn detector_descriptor_change_invalidates_cache() {
        let detector = Arc::new(VersionedDetector {
            version: AtomicUsize::new(1),
            calls: AtomicUsize::new(0),
        });
        let scheduler = DeferredFileTypeScheduler::new(detector.clone(), config(1, 1, 4));
        let source_id = Uuid::new_v4();
        let source = fingerprint(2, 123, 20);

        scheduler
            .try_schedule(request(Uuid::new_v4(), source_id, source.clone()))
            .unwrap_or_else(|error| unreachable!("first request must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("first result must arrive: {error}"));
        detector.set_version(2);
        let changed = scheduler
            .try_schedule(request(Uuid::new_v4(), source_id, source))
            .unwrap_or_else(|error| unreachable!("changed model must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("changed result must arrive: {error}"));

        assert_eq!(changed.origin(), DetectionOrigin::Computed);
        assert_eq!(detector.calls.load(Ordering::Acquire), 2);
        let FileTypeDetectionOutcome::Detected(detected) = changed.outcome() else {
            unreachable!("versioned detector must succeed")
        };
        assert_eq!(detected.descriptor.model_version(), "model-2");
    }

    #[tokio::test]
    async fn expected_descriptor_rejects_model_change_before_admission() {
        let detector = Arc::new(VersionedDetector {
            version: AtomicUsize::new(2),
            calls: AtomicUsize::new(0),
        });
        let scheduler = DeferredFileTypeScheduler::new(detector.clone(), config(1, 0, 4));
        let result = scheduler.try_schedule_expected(
            request(Uuid::new_v4(), Uuid::new_v4(), fingerprint(2, 123, 20)),
            &descriptor("model-1"),
        );
        assert!(matches!(result, Err(DeferredScheduleError::DetectorChanged)));
        assert_eq!(detector.calls.load(Ordering::Acquire), 0);
    }

    struct PendingDetector;

    impl FileTypeDetector for PendingDetector {
        fn descriptor(&self) -> DetectorDescriptor {
            descriptor("model-1")
        }

        fn detect<'a>(
            &'a self,
            _request: &'a FileTypeDetectionRequest,
            control: DetectionControl,
        ) -> FileTypeDetectionFuture<'a> {
            Box::pin(async move {
                control.cancelled().await;
                Err(DetectorError::new(DetectorErrorKind::Cancelled))
            })
        }
    }

    #[tokio::test]
    async fn admission_is_bounded_and_cancel_releases_every_slot() {
        let scheduler = DeferredFileTypeScheduler::new(Arc::new(PendingDetector), config(1, 1, 4));
        let first = scheduler
            .try_schedule(request(Uuid::new_v4(), Uuid::new_v4(), fingerprint(2, 123, 20)))
            .unwrap_or_else(|error| unreachable!("first request must be admitted: {error}"));
        let second = scheduler
            .try_schedule(request(Uuid::new_v4(), Uuid::new_v4(), fingerprint(3, 123, 20)))
            .unwrap_or_else(|error| unreachable!("queued request must be admitted: {error}"));
        let rejected =
            scheduler.try_schedule(request(Uuid::new_v4(), Uuid::new_v4(), fingerprint(4, 123, 20)));
        assert!(matches!(rejected, Err(DeferredScheduleError::QueueFull)));

        assert!(first.cancel());
        assert!(second.cancel());
        for ticket in [first, second] {
            let result = ticket
                .receive()
                .await
                .unwrap_or_else(|error| unreachable!("cancelled result must arrive: {error}"));
            assert_eq!(
                result.outcome(),
                &FileTypeDetectionOutcome::NotDetected(DetectionFailure::Cancelled)
            );
        }

        let replacement =
            scheduler.try_schedule(request(Uuid::new_v4(), Uuid::new_v4(), fingerprint(5, 123, 20)));
        assert!(replacement.is_ok());
        if let Ok(ticket) = replacement {
            assert!(ticket.cancel());
            let _ = ticket.receive().await;
        }
    }

    #[tokio::test]
    async fn failed_detection_is_not_cached() {
        let request_id = Uuid::new_v4();
        let source_id = Uuid::new_v4();
        let detector = Arc::new(FakeFileTypeDetector::scripted(
            descriptor("model-1"),
            [
                (
                    request_id,
                    FakeDetectionResponse::failed(DetectorErrorKind::Unavailable),
                ),
                (request_id, FakeDetectionResponse::detected(candidate())),
            ],
        ));
        let scheduler = DeferredFileTypeScheduler::new(detector.clone(), config(1, 1, 4));
        let source_request = request(request_id, source_id, fingerprint(2, 123, 20));

        let failed = scheduler
            .try_schedule(source_request.clone())
            .unwrap_or_else(|error| unreachable!("first request must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("failure must arrive: {error}"));
        let retried = scheduler
            .try_schedule(source_request)
            .unwrap_or_else(|error| unreachable!("retry must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("retry result must arrive: {error}"));

        assert_eq!(
            failed.outcome(),
            &FileTypeDetectionOutcome::NotDetected(DetectionFailure::DetectorUnavailable)
        );
        assert_eq!(retried.origin(), DetectionOrigin::Computed);
        assert_eq!(detector.calls().unwrap_or_default(), vec![request_id, request_id]);
    }

    struct GatedDetector {
        started: Arc<Notify>,
        release: Arc<Notify>,
        calls: AtomicUsize,
    }

    impl FileTypeDetector for GatedDetector {
        fn descriptor(&self) -> DetectorDescriptor {
            descriptor("model-1")
        }

        fn detect<'a>(
            &'a self,
            _request: &'a FileTypeDetectionRequest,
            _control: DetectionControl,
        ) -> FileTypeDetectionFuture<'a> {
            let call = self.calls.fetch_add(1, Ordering::AcqRel);
            Box::pin(async move {
                if call == 0 {
                    self.started.notify_one();
                    self.release.notified().await;
                }
                Ok(candidate())
            })
        }
    }

    #[tokio::test]
    async fn invalidation_fence_discards_late_result() {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let detector = Arc::new(GatedDetector {
            started: Arc::clone(&started),
            release: Arc::clone(&release),
            calls: AtomicUsize::new(0),
        });
        let scheduler = DeferredFileTypeScheduler::new(detector.clone(), config(2, 1, 4));
        let source_id = Uuid::new_v4();
        let old = scheduler
            .try_schedule(request(Uuid::new_v4(), source_id, fingerprint(2, 123, 20)))
            .unwrap_or_else(|error| unreachable!("old request must be admitted: {error}"));
        started.notified().await;
        assert_eq!(scheduler.invalidate_source(source_id), Ok(false));
        let fresh_request = request(Uuid::new_v4(), source_id, fingerprint(3, 124, 21));
        let fresh = scheduler
            .try_schedule(fresh_request.clone())
            .unwrap_or_else(|error| unreachable!("fresh request must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("fresh result must arrive: {error}"));
        assert_eq!(fresh.origin(), DetectionOrigin::Computed);
        release.notify_one();
        let stale = old
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("stale result must be normalized: {error}"));
        assert_eq!(
            stale.outcome(),
            &FileTypeDetectionOutcome::NotDetected(DetectionFailure::SourceChanged)
        );

        let cached = scheduler
            .try_schedule(fresh_request)
            .unwrap_or_else(|error| unreachable!("fresh cache lookup must succeed: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("fresh cache result must arrive: {error}"));
        assert_eq!(cached.origin(), DetectionOrigin::Cache);
        assert_eq!(detector.calls.load(Ordering::Acquire), 2);
    }

    #[tokio::test]
    async fn global_invalidation_normalizes_an_in_flight_result() {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let detector = Arc::new(GatedDetector {
            started: Arc::clone(&started),
            release: Arc::clone(&release),
            calls: AtomicUsize::new(0),
        });
        let scheduler = DeferredFileTypeScheduler::new(detector, config(1, 1, 4));
        let ticket = scheduler
            .try_schedule(request(Uuid::new_v4(), Uuid::new_v4(), fingerprint(2, 123, 20)))
            .unwrap_or_else(|error| unreachable!("request must be admitted: {error}"));
        started.notified().await;

        assert_eq!(scheduler.invalidate_all(), Ok(0));
        release.notify_one();
        let result = ticket
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("stale result must arrive: {error}"));
        assert_eq!(
            result.outcome(),
            &FileTypeDetectionOutcome::NotDetected(DetectionFailure::ModelChanged)
        );
        assert_eq!(scheduler.cache_len(), Ok(0));
    }

    #[tokio::test]
    async fn newest_submission_for_one_source_wins_independently_of_completion_order() {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let detector = Arc::new(GatedDetector {
            started: Arc::clone(&started),
            release: Arc::clone(&release),
            calls: AtomicUsize::new(0),
        });
        let scheduler = DeferredFileTypeScheduler::new(detector.clone(), config(2, 1, 4));
        let source_id = Uuid::new_v4();
        let source = fingerprint(2, 123, 20);
        let old = scheduler
            .try_schedule(request(Uuid::new_v4(), source_id, source.clone()))
            .unwrap_or_else(|error| unreachable!("old request must be admitted: {error}"));
        started.notified().await;

        let newest_request = request(Uuid::new_v4(), source_id, source);
        let newest = scheduler
            .try_schedule(newest_request.clone())
            .unwrap_or_else(|error| unreachable!("newest request must be admitted: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("newest result must arrive: {error}"));
        assert_eq!(newest.origin(), DetectionOrigin::Computed);

        release.notify_one();
        let stale = old
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("old result must arrive: {error}"));
        assert_eq!(
            stale.outcome(),
            &FileTypeDetectionOutcome::NotDetected(DetectionFailure::SourceChanged)
        );

        let cached = scheduler
            .try_schedule(newest_request)
            .unwrap_or_else(|error| unreachable!("newest cache lookup must succeed: {error}"))
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("cached result must arrive: {error}"));
        assert_eq!(cached.origin(), DetectionOrigin::Cache);
        assert_eq!(detector.calls.load(Ordering::Acquire), 2);
    }

    #[tokio::test]
    async fn cache_is_capacity_bounded_and_explicitly_invalidated() {
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let first_source = Uuid::new_v4();
        let second_source = Uuid::new_v4();
        let detector = Arc::new(FakeFileTypeDetector::scripted(
            descriptor("model-1"),
            [
                (first_id, FakeDetectionResponse::detected(candidate())),
                (second_id, FakeDetectionResponse::detected(candidate())),
            ],
        ));
        let scheduler = DeferredFileTypeScheduler::new(detector, config(1, 1, 1));
        for source_request in [
            request(first_id, first_source, fingerprint(2, 123, 20)),
            request(second_id, second_source, fingerprint(3, 123, 20)),
        ] {
            scheduler
                .try_schedule(source_request)
                .unwrap_or_else(|error| unreachable!("request must be admitted: {error}"))
                .receive()
                .await
                .unwrap_or_else(|error| unreachable!("result must arrive: {error}"));
        }
        assert_eq!(scheduler.cache_len(), Ok(1));
        assert_eq!(scheduler.invalidate_source(second_source), Ok(true));
        assert_eq!(scheduler.cache_len(), Ok(0));
        assert_eq!(scheduler.invalidate_all(), Ok(0));
    }

    #[tokio::test]
    async fn ten_thousand_replacements_keep_fifo_metadata_bounded() {
        const ITERATIONS: usize = 10_000;
        const CACHE_CAPACITY: usize = 64;
        let detector = Arc::new(VersionedDetector {
            version: AtomicUsize::new(1),
            calls: AtomicUsize::new(0),
        });
        let scheduler = DeferredFileTypeScheduler::new(detector.clone(), config(1, 1, CACHE_CAPACITY));
        let source_id = Uuid::new_v4();
        for iteration in 0..ITERATIONS {
            let byte_size = u64::try_from(iteration)
                .unwrap_or_else(|error| unreachable!("test iteration must fit u64: {error}"));
            scheduler
                .try_schedule(request(Uuid::new_v4(), source_id, fingerprint(2, byte_size, 20)))
                .unwrap_or_else(|error| unreachable!("replacement must be admitted: {error}"))
                .receive()
                .await
                .unwrap_or_else(|error| unreachable!("replacement result must arrive: {error}"));
        }

        assert_eq!(detector.calls.load(Ordering::Acquire), ITERATIONS);
        let cache = scheduler
            .cache
            .lock()
            .unwrap_or_else(|error| unreachable!("test cache lock must be available: {error}"));
        assert_eq!(cache.records.len(), 1);
        assert!(cache.insertion_order.len() <= CACHE_CAPACITY.saturating_mul(2));
        drop(cache);
    }

    #[test]
    fn distinct_source_invalidations_leave_no_tombstones() {
        const ITERATIONS: usize = 10_000;
        const CACHE_CAPACITY: usize = 64;
        let mut cache = DetectionCache::new(CACHE_CAPACITY);

        for _ in 0..ITERATIONS {
            assert!(!cache.invalidate_source(Uuid::new_v4()));
        }

        assert!(cache.records.is_empty());
        assert!(cache.desired.is_empty());
        assert!(cache.insertion_order.is_empty());
        assert_eq!(cache.next_submission_token, 0);
    }

    #[tokio::test]
    async fn diagnostics_and_results_do_not_expose_native_path() {
        let request_id = Uuid::new_v4();
        let source_id = Uuid::new_v4();
        let detector = Arc::new(FakeFileTypeDetector::scripted(
            descriptor("model-1"),
            [(request_id, FakeDetectionResponse::detected(candidate()))],
        ));
        let scheduler = DeferredFileTypeScheduler::new(detector, config(1, 0, 4));
        let ticket = scheduler
            .try_schedule(request(request_id, source_id, fingerprint(2, 123, 20)))
            .unwrap_or_else(|error| unreachable!("request must be admitted: {error}"));
        assert!(!format!("{scheduler:?}{ticket:?}").contains("secret"));
        let result = ticket
            .receive()
            .await
            .unwrap_or_else(|error| unreachable!("result must arrive: {error}"));
        assert!(!format!("{result:?}").contains("secret"));
    }
}
