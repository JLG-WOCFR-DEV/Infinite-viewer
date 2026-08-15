//! Root-scoped orchestration between durable catalogue misses and deferred file-type detection.
//!
//! The coordinator is a leaf runtime component: it does not own a detector process, scan files,
//! or expose native paths. Each catalogue operation runs on the blocking pool and releases its
//! store lock before inference is awaited.

#![deny(missing_docs)]

use std::fmt;
use std::sync::{Arc, Mutex};

use atlas_catalog_store::{
    CatalogError, CatalogStore, FileTypeDetectionCandidate, FileTypeDetectionCandidatePage,
    FileTypeDetectionPublishStatus,
};
use atlas_file_type_core::{
    DetectedFileType, DetectionFailure, DetectorDescriptor, FileTypeDetectionOutcome,
    FileTypeDetectionRequest,
};
use atlas_file_type_scheduler::{
    DeferredDetectionCancellation, DeferredFileTypeScheduler, DeferredReceiveError, DeferredScheduleError,
};
use thiserror::Error;
use tokio::sync::{Mutex as AsyncMutex, watch};
use uuid::Uuid;

const CANDIDATE_PAGE_SIZE: usize = 128;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum StopReason {
    #[default]
    Running,
    Cancelled,
    Shutdown,
}

/// Cloneable external control for one or more coordinator runs.
#[derive(Clone, Debug)]
pub struct FileTypeCoordinationControl {
    sender: watch::Sender<StopReason>,
}

impl Default for FileTypeCoordinationControl {
    fn default() -> Self {
        let (sender, _receiver) = watch::channel(StopReason::Running);
        Self { sender }
    }
}

impl FileTypeCoordinationControl {
    #[must_use]
    /// Cancels current and future work using this control.
    pub fn cancel(&self) -> bool {
        self.stop(StopReason::Cancelled)
    }

    #[must_use]
    /// Requests shutdown of current and future work using this control.
    pub fn shutdown(&self) -> bool {
        self.stop(StopReason::Shutdown)
    }

    #[must_use]
    /// Reports whether this control already requests a stop.
    pub fn is_stopped(&self) -> bool {
        *self.sender.borrow() != StopReason::Running
    }

    fn stop(&self, reason: StopReason) -> bool {
        self.sender.send_if_modified(|current| {
            if *current == StopReason::Running {
                *current = reason;
                true
            } else {
                false
            }
        })
    }
}

/// Path-free terminal summary for one post-scan coordination run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileTypeCoordinationOutcome {
    /// Every miss in the captured generation was attempted.
    Completed {
        /// Number of tickets admitted to the deferred scheduler.
        scheduled: usize,
        /// Number of successful results durably published.
        published: usize,
        /// Number of normalized detector failures left retryable.
        failed: usize,
        /// Successful results rejected by a still-current local source fence.
        stale: usize,
    },
    /// External cancellation stopped the run and cancelled its current ticket.
    Cancelled,
    /// External shutdown stopped the run and cancelled its current ticket.
    Shutdown,
    /// A newer scan or detector model superseded the captured run snapshot.
    Superseded,
}

/// Redacted coordinator infrastructure failure.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum FileTypeCoordinationError {
    /// Catalogue evidence could not be queried or decoded safely.
    #[error("file type catalogue coordination failed")]
    Catalog,
    /// A bounded scheduler ticket could not be admitted.
    #[error("file type scheduler is unavailable")]
    Scheduler,
    /// An admitted scheduler task ended without a normalized result.
    #[error("file type scheduler result is unavailable")]
    Receive,
    /// A catalogue candidate could not form a source-fenced detector request.
    #[error("file type candidate evidence is invalid")]
    Candidate,
}

/// Exclusive bridge from one dedicated catalogue connection to a bounded scheduler.
#[derive(Clone)]
pub struct FileTypeCoordinator {
    catalog: Arc<Mutex<CatalogStore>>,
    scheduler: DeferredFileTypeScheduler,
    run_lock: Arc<AsyncMutex<()>>,
    #[cfg(test)]
    final_fence_hook: Option<FinalFenceHook>,
}

#[cfg(test)]
#[derive(Clone)]
struct FinalFenceHook {
    reached: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

struct CancelOnDrop {
    cancellation: DeferredDetectionCancellation,
    armed: bool,
}

impl CancelOnDrop {
    const fn new(cancellation: DeferredDetectionCancellation) -> Self {
        Self {
            cancellation,
            armed: true,
        }
    }

    fn cancel(&self) {
        let _ = self.cancellation.cancel();
    }

    const fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.armed {
            self.cancel();
        }
    }
}

impl fmt::Debug for FileTypeCoordinator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileTypeCoordinator")
            .field("catalog", &"[private]")
            .field("scheduler", &self.scheduler)
            .finish_non_exhaustive()
    }
}

impl FileTypeCoordinator {
    #[must_use]
    /// Creates a coordinator without starting the detector or background work.
    ///
    /// The scheduler is owned exclusively by this coordinator. Callers must not retain a clone
    /// and submit unrelated tickets: bounded admission failure is terminal and redacted for the
    /// current run rather than retried or reordered.
    pub fn new(catalog: CatalogStore, scheduler: DeferredFileTypeScheduler) -> Self {
        Self {
            catalog: Arc::new(Mutex::new(catalog)),
            scheduler,
            run_lock: Arc::new(AsyncMutex::new(())),
            #[cfg(test)]
            final_fence_hook: None,
        }
    }

    #[cfg(test)]
    fn with_final_fence_hook(
        mut self,
        reached: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    ) -> Self {
        self.final_fence_hook = Some(FinalFenceHook { reached, release });
        self
    }

    /// Processes one root's misses for an authoritative completed scan generation.
    ///
    /// Runs are exclusive per coordinator and sequential within each page. No catalogue mutex or
    /// transaction remains held while a scheduler ticket is awaited.
    ///
    /// # Errors
    ///
    /// Returns only redacted catalogue, scheduler, receive, or candidate failures. Detector
    /// failures are counted in a completed outcome and remain absent from the durable cache.
    pub async fn run(
        &self,
        root_id: Uuid,
        generation: Uuid,
        control: &FileTypeCoordinationControl,
    ) -> Result<FileTypeCoordinationOutcome, FileTypeCoordinationError> {
        let mut stop_receiver = control.sender.subscribe();
        let initial_stop = *stop_receiver.borrow();
        if let Some(outcome) = stopped_outcome(initial_stop) {
            return Ok(outcome);
        }
        let run_lock = self.run_lock.lock();
        tokio::pin!(run_lock);
        let _run_guard = tokio::select! {
            biased;
            reason = wait_for_stop(&mut stop_receiver) => {
                return Ok(stopped_outcome(reason).unwrap_or(FileTypeCoordinationOutcome::Shutdown));
            }
            guard = &mut run_lock => guard,
        };
        let descriptor = self.scheduler.detector_descriptor();
        let mut cursor = None;
        let mut scheduled = 0_usize;
        let mut published = 0_usize;
        let mut failed = 0_usize;
        let mut stale = 0_usize;

        loop {
            let page = match self
                .list_page(root_id, descriptor.clone(), generation, cursor)
                .await
            {
                Ok(page) => page,
                Err(CatalogError::FileTypeScanGenerationStale { .. }) => {
                    return Ok(FileTypeCoordinationOutcome::Superseded);
                }
                Err(_error) => return Err(FileTypeCoordinationError::Catalog),
            };
            let next_cursor = page.next_after_location_id;
            for candidate in page.candidates {
                let stop = *stop_receiver.borrow();
                if let Some(outcome) = stopped_outcome(stop) {
                    return Ok(outcome);
                }
                let request = request_from_candidate(&candidate)?;
                let ticket = match self.scheduler.try_schedule_expected(request, &descriptor) {
                    Ok(ticket) => ticket,
                    Err(DeferredScheduleError::DetectorChanged) => {
                        return Ok(FileTypeCoordinationOutcome::Superseded);
                    }
                    Err(error) => return Err(map_schedule_error(error)),
                };
                scheduled = scheduled.saturating_add(1);
                let mut cancel_on_drop = CancelOnDrop::new(ticket.cancellation_handle());
                let mut reception = Box::pin(ticket.receive());
                let received = tokio::select! {
                    biased;
                    reason = wait_for_stop(&mut stop_receiver) => {
                        cancel_on_drop.cancel();
                        let _ = reception.await;
                        cancel_on_drop.disarm();
                        return Ok(stopped_outcome(reason)
                            .unwrap_or(FileTypeCoordinationOutcome::Shutdown));
                    }
                    result = &mut reception => result.map_err(map_receive_error)?,
                };
                cancel_on_drop.disarm();
                let stop = *stop_receiver.borrow();
                if let Some(outcome) = stopped_outcome(stop) {
                    return Ok(outcome);
                }
                match received.into_outcome() {
                    FileTypeDetectionOutcome::Detected(detected) => {
                        match self
                            .publish(root_id, generation, candidate, descriptor.clone(), detected)
                            .await?
                        {
                            FileTypeDetectionPublishStatus::Stored => {
                                published = published.saturating_add(1);
                            }
                            FileTypeDetectionPublishStatus::Stale => {
                                if !self.generation_is_current(root_id, generation).await? {
                                    return Ok(FileTypeCoordinationOutcome::Superseded);
                                }
                                stale = stale.saturating_add(1);
                            }
                        }
                    }
                    FileTypeDetectionOutcome::NotDetected(DetectionFailure::ModelChanged) => {
                        return Ok(FileTypeCoordinationOutcome::Superseded);
                    }
                    FileTypeDetectionOutcome::NotDetected(_failure) => {
                        if self.scheduler.detector_descriptor() != descriptor {
                            return Ok(FileTypeCoordinationOutcome::Superseded);
                        }
                        failed = failed.saturating_add(1);
                    }
                }
            }
            let Some(next_cursor) = next_cursor else {
                #[cfg(test)]
                if let Some(hook) = &self.final_fence_hook {
                    hook.reached.notify_one();
                    hook.release.notified().await;
                }
                tokio::task::yield_now().await;
                let stop = *stop_receiver.borrow();
                if let Some(outcome) = stopped_outcome(stop) {
                    return Ok(outcome);
                }
                if self.scheduler.detector_descriptor() != descriptor
                    || !self.generation_is_current(root_id, generation).await?
                {
                    return Ok(FileTypeCoordinationOutcome::Superseded);
                }
                return Ok(FileTypeCoordinationOutcome::Completed {
                    scheduled,
                    published,
                    failed,
                    stale,
                });
            };
            cursor = Some(next_cursor);
        }
    }

    async fn list_page(
        &self,
        root_id: Uuid,
        descriptor: DetectorDescriptor,
        generation: Uuid,
        cursor: Option<Uuid>,
    ) -> Result<FileTypeDetectionCandidatePage, CatalogError> {
        let catalog = Arc::clone(&self.catalog);
        tokio::task::spawn_blocking(move || {
            let guard = catalog
                .lock()
                .map_err(|_error| CatalogError::MalformedFileTypeDetection)?;
            guard.list_file_type_candidates(root_id, &descriptor, generation, cursor, CANDIDATE_PAGE_SIZE)
        })
        .await
        .map_err(|_error| CatalogError::MalformedFileTypeDetection)?
    }

    async fn publish(
        &self,
        root_id: Uuid,
        generation: Uuid,
        candidate: FileTypeDetectionCandidate,
        descriptor: DetectorDescriptor,
        detected: Box<DetectedFileType>,
    ) -> Result<FileTypeDetectionPublishStatus, FileTypeCoordinationError> {
        let catalog = Arc::clone(&self.catalog);
        tokio::task::spawn_blocking(move || {
            let mut guard = catalog
                .lock()
                .map_err(|_error| FileTypeCoordinationError::Catalog)?;
            guard
                .publish_file_type_detection(
                    root_id,
                    generation,
                    candidate.relative_path_key(),
                    candidate.claimed_extension(),
                    candidate.fingerprint(),
                    &descriptor,
                    &detected,
                )
                .map_err(|_error| FileTypeCoordinationError::Catalog)
        })
        .await
        .map_err(|_error| FileTypeCoordinationError::Catalog)?
    }

    async fn generation_is_current(
        &self,
        root_id: Uuid,
        generation: Uuid,
    ) -> Result<bool, FileTypeCoordinationError> {
        let catalog = Arc::clone(&self.catalog);
        tokio::task::spawn_blocking(move || {
            let guard = catalog
                .lock()
                .map_err(|_error| FileTypeCoordinationError::Catalog)?;
            guard
                .file_type_generation_is_current(root_id, generation)
                .map_err(|_error| FileTypeCoordinationError::Catalog)
        })
        .await
        .map_err(|_error| FileTypeCoordinationError::Catalog)?
    }
}

fn request_from_candidate(
    candidate: &FileTypeDetectionCandidate,
) -> Result<FileTypeDetectionRequest, FileTypeCoordinationError> {
    FileTypeDetectionRequest::new(
        Uuid::new_v4(),
        candidate.location_id(),
        candidate.absolute_path().clone(),
        candidate.fingerprint().clone(),
        candidate.claimed_extension().map(ToOwned::to_owned),
    )
    .map_err(|_error| FileTypeCoordinationError::Candidate)
}

async fn wait_for_stop(receiver: &mut watch::Receiver<StopReason>) -> StopReason {
    loop {
        let reason = *receiver.borrow_and_update();
        if reason != StopReason::Running {
            return reason;
        }
        if receiver.changed().await.is_err() {
            return StopReason::Shutdown;
        }
    }
}

const fn stopped_outcome(reason: StopReason) -> Option<FileTypeCoordinationOutcome> {
    match reason {
        StopReason::Running => None,
        StopReason::Cancelled => Some(FileTypeCoordinationOutcome::Cancelled),
        StopReason::Shutdown => Some(FileTypeCoordinationOutcome::Shutdown),
    }
}

const fn map_schedule_error(_error: DeferredScheduleError) -> FileTypeCoordinationError {
    FileTypeCoordinationError::Scheduler
}

const fn map_receive_error(_error: DeferredReceiveError) -> FileTypeCoordinationError {
    FileTypeCoordinationError::Receive
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use atlas_catalog_store::CatalogStoreConfig;
    use atlas_file_type_core::{
        ConfidenceScore, DetectionControl, DetectionDecision, DetectorError, DetectorErrorKind,
        FileTypeCandidate, FileTypeDetectionFuture, FileTypeDetector,
    };
    use atlas_file_type_scheduler::DeferredFileTypeSchedulerConfig;
    use atlas_library_scanner::{ScanCompletion, ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};
    use tokio::sync::Notify;

    use super::*;

    enum DetectorAction {
        Success,
        Failure,
        Gated {
            started: Arc<Notify>,
            release: Arc<Notify>,
        },
        WaitForCancellation {
            started: Arc<Notify>,
            observed: Arc<AtomicBool>,
        },
    }

    struct QueueDetector {
        descriptor: Mutex<DetectorDescriptor>,
        actions: Mutex<VecDeque<DetectorAction>>,
        calls: AtomicUsize,
    }

    struct CancellationObservation {
        control: DetectionControl,
        observed: Arc<AtomicBool>,
    }

    impl Drop for CancellationObservation {
        fn drop(&mut self) {
            self.observed
                .store(self.control.is_cancelled(), Ordering::Release);
        }
    }

    impl QueueDetector {
        fn new(
            actions: impl IntoIterator<Item = DetectorAction>,
        ) -> Result<Self, Box<dyn std::error::Error>> {
            Ok(Self {
                descriptor: Mutex::new(DetectorDescriptor::new("fake", "1", "model-a", "fast")?),
                actions: Mutex::new(actions.into_iter().collect()),
                calls: AtomicUsize::new(0),
            })
        }

        fn set_model(&self, model: &str) -> Result<(), Box<dyn std::error::Error>> {
            let mut descriptor = self
                .descriptor
                .lock()
                .map_err(|_error| "descriptor lock poisoned")?;
            *descriptor = DetectorDescriptor::new("fake", "1", model, "fast")?;
            drop(descriptor);
            Ok(())
        }
    }

    impl FileTypeDetector for QueueDetector {
        fn descriptor(&self) -> DetectorDescriptor {
            self.descriptor
                .lock()
                .map_or_else(|_error| fallback_descriptor(), |descriptor| descriptor.clone())
        }

        fn detect<'a>(
            &'a self,
            _request: &'a FileTypeDetectionRequest,
            control: DetectionControl,
        ) -> FileTypeDetectionFuture<'a> {
            self.calls.fetch_add(1, Ordering::AcqRel);
            let action = self
                .actions
                .lock()
                .ok()
                .and_then(|mut actions| actions.pop_front());
            Box::pin(async move {
                match action {
                    Some(DetectorAction::Success) => Ok(candidate()),
                    Some(DetectorAction::Failure) | None => {
                        Err(DetectorError::new(DetectorErrorKind::Unavailable))
                    }
                    Some(DetectorAction::Gated { started, release }) => {
                        started.notify_one();
                        release.notified().await;
                        Ok(candidate())
                    }
                    Some(DetectorAction::WaitForCancellation { started, observed }) => {
                        let observation = CancellationObservation {
                            control: control.clone(),
                            observed,
                        };
                        started.notify_one();
                        control.cancelled().await;
                        drop(observation);
                        Err(DetectorError::new(DetectorErrorKind::Cancelled))
                    }
                }
            })
        }
    }

    fn fallback_descriptor() -> DetectorDescriptor {
        DetectorDescriptor::new("fake", "1", "unavailable", "fast")
            .unwrap_or_else(|error| unreachable!("static descriptor: {error}"))
    }

    fn candidate() -> FileTypeCandidate {
        FileTypeCandidate::new(
            "png",
            "image/png",
            "image",
            ConfidenceScore::from_parts(990_000)
                .unwrap_or_else(|error| unreachable!("static score: {error}")),
            DetectionDecision::Trusted,
            ["png"],
        )
        .unwrap_or_else(|error| unreachable!("static candidate: {error}"))
    }

    fn scheduler(
        detector: Arc<QueueDetector>,
    ) -> Result<DeferredFileTypeScheduler, Box<dyn std::error::Error>> {
        let config = DeferredFileTypeSchedulerConfig::new(Duration::from_secs(2), 1, 0, 128)?;
        Ok(DeferredFileTypeScheduler::new(detector, config))
    }

    fn scan(
        store: &mut CatalogStore,
        root: &Path,
        _clock: i64,
    ) -> Result<ScanCompletion, Box<dyn std::error::Error>> {
        let mut session = ScanSession::start(root, ScanOptions::default())?;
        store.begin_scan(&session.progress(), 10_000)?;
        while let Some(batch) = session.next_batch(128) {
            store.apply_scan_batch(&batch, 10_000)?;
        }
        let completion = session.finish()?;
        store.complete_scan(&completion)?;
        Ok(completion)
    }

    fn image_root(count: usize, hardlink: bool) -> Result<tempfile::TempDir, Box<dyn std::error::Error>> {
        #[cfg(not(unix))]
        let _ = hardlink;
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("image-0.png");
        ImageBuffer::from_pixel(3, 2, Rgba([1_u8, 2, 3, 255])).save_with_format(&first, ImageFormat::Png)?;
        for index in 1..count {
            std::fs::copy(&first, directory.path().join(format!("image-{index}.png")))?;
        }
        #[cfg(unix)]
        if hardlink {
            std::fs::hard_link(&first, directory.path().join("hardlink.png"))?;
        }
        Ok(directory)
    }

    #[tokio::test]
    async fn cold_run_publishes_and_warm_run_has_zero_detector_calls()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = image_root(2, false)?;
        let mut catalog = CatalogStore::open_in_memory(true)?;
        let completion = scan(&mut catalog, directory.path(), 10)?;
        let detector = Arc::new(QueueDetector::new([
            DetectorAction::Success,
            DetectorAction::Success,
        ])?);
        let coordinator = FileTypeCoordinator::new(catalog, scheduler(Arc::clone(&detector))?);
        let control = FileTypeCoordinationControl::default();
        assert_eq!(
            coordinator
                .run(completion.progress.root_id, completion.progress.scan_id, &control)
                .await?,
            FileTypeCoordinationOutcome::Completed {
                scheduled: 2,
                published: 2,
                failed: 0,
                stale: 0,
            }
        );
        assert_eq!(
            coordinator
                .run(
                    completion.progress.root_id,
                    completion.progress.scan_id,
                    &FileTypeCoordinationControl::default(),
                )
                .await?,
            FileTypeCoordinationOutcome::Completed {
                scheduled: 0,
                published: 0,
                failed: 0,
                stale: 0,
            }
        );
        assert_eq!(detector.calls.load(Ordering::Acquire), 2);
        assert!(!format!("{coordinator:?}").contains(&directory.path().display().to_string()));
        let shutdown = FileTypeCoordinationControl::default();
        assert!(shutdown.shutdown());
        assert_eq!(
            coordinator
                .run(
                    completion.progress.root_id,
                    completion.progress.scan_id,
                    &shutdown
                )
                .await?,
            FileTypeCoordinationOutcome::Shutdown
        );
        Ok(())
    }

    #[tokio::test]
    async fn failure_is_attempted_once_per_sweep_and_retried_next_run()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = image_root(1, false)?;
        let mut catalog = CatalogStore::open_in_memory(true)?;
        let completion = scan(&mut catalog, directory.path(), 10)?;
        let detector = Arc::new(QueueDetector::new([
            DetectorAction::Failure,
            DetectorAction::Success,
        ])?);
        let coordinator = FileTypeCoordinator::new(catalog, scheduler(Arc::clone(&detector))?);
        let first = coordinator
            .run(
                completion.progress.root_id,
                completion.progress.scan_id,
                &FileTypeCoordinationControl::default(),
            )
            .await?;
        assert_eq!(
            first,
            FileTypeCoordinationOutcome::Completed {
                scheduled: 1,
                published: 0,
                failed: 1,
                stale: 0,
            }
        );
        let second = coordinator
            .run(
                completion.progress.root_id,
                completion.progress.scan_id,
                &FileTypeCoordinationControl::default(),
            )
            .await?;
        assert_eq!(
            second,
            FileTypeCoordinationOutcome::Completed {
                scheduled: 1,
                published: 1,
                failed: 0,
                stale: 0,
            }
        );
        assert_eq!(detector.calls.load(Ordering::Acquire), 2);
        Ok(())
    }

    #[tokio::test]
    async fn cancellation_drains_current_ticket_and_frees_the_scheduler_slot()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = image_root(1, false)?;
        let mut catalog = CatalogStore::open_in_memory(true)?;
        let completion = scan(&mut catalog, directory.path(), 10)?;
        let started = Arc::new(Notify::new());
        let observed = Arc::new(AtomicBool::new(false));
        let detector = Arc::new(QueueDetector::new([
            DetectorAction::WaitForCancellation {
                started: Arc::clone(&started),
                observed: Arc::clone(&observed),
            },
            DetectorAction::Success,
        ])?);
        let coordinator = FileTypeCoordinator::new(catalog, scheduler(Arc::clone(&detector))?);
        let control = FileTypeCoordinationControl::default();
        let cancel_control = control.clone();
        let run = coordinator.run(completion.progress.root_id, completion.progress.scan_id, &control);
        let cancel = async move {
            started.notified().await;
            assert!(cancel_control.cancel());
        };
        let (outcome, ()) = tokio::join!(run, cancel);
        assert_eq!(outcome?, FileTypeCoordinationOutcome::Cancelled);
        assert!(observed.load(Ordering::Acquire));
        assert_eq!(
            coordinator
                .run(
                    completion.progress.root_id,
                    completion.progress.scan_id,
                    &FileTypeCoordinationControl::default(),
                )
                .await?,
            FileTypeCoordinationOutcome::Completed {
                scheduled: 1,
                published: 1,
                failed: 0,
                stale: 0,
            }
        );
        Ok(())
    }

    #[tokio::test]
    async fn aborted_run_raii_cancels_ticket_and_frees_the_scheduler_slot()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = image_root(1, false)?;
        let mut catalog = CatalogStore::open_in_memory(true)?;
        let completion = scan(&mut catalog, directory.path(), 10)?;
        let started = Arc::new(Notify::new());
        let observed = Arc::new(AtomicBool::new(false));
        let detector = Arc::new(QueueDetector::new([
            DetectorAction::WaitForCancellation {
                started: Arc::clone(&started),
                observed: Arc::clone(&observed),
            },
            DetectorAction::Success,
        ])?);
        let coordinator = FileTypeCoordinator::new(catalog, scheduler(detector)?);
        let root_id = completion.progress.root_id;
        let scan_id = completion.progress.scan_id;
        let task_coordinator = coordinator.clone();
        let task = tokio::spawn(async move {
            task_coordinator
                .run(root_id, scan_id, &FileTypeCoordinationControl::default())
                .await
        });
        started.notified().await;
        task.abort();
        assert!(task.await.is_err_and(|error| error.is_cancelled()));
        tokio::time::timeout(Duration::from_secs(1), async {
            while !observed.load(Ordering::Acquire) {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        assert_eq!(
            coordinator
                .run(root_id, scan_id, &FileTypeCoordinationControl::default(),)
                .await?,
            FileTypeCoordinationOutcome::Completed {
                scheduled: 1,
                published: 1,
                failed: 0,
                stale: 0,
            }
        );
        Ok(())
    }

    #[tokio::test]
    async fn newer_scan_and_model_change_supersede_inflight_runs() -> Result<(), Box<dyn std::error::Error>> {
        let directory = image_root(1, false)?;
        let database = directory.path().join("catalog.sqlite3");
        let config = CatalogStoreConfig::local_default(database);
        let mut catalog = CatalogStore::open(&config)?;
        let first = scan(&mut catalog, directory.path(), 10)?;
        let mut second_connection = CatalogStore::open(&config)?;
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let detector = Arc::new(QueueDetector::new([DetectorAction::Gated {
            started: Arc::clone(&started),
            release: Arc::clone(&release),
        }])?);
        let coordinator = FileTypeCoordinator::new(catalog, scheduler(Arc::clone(&detector))?);
        let control = FileTypeCoordinationControl::default();
        let run = coordinator.run(first.progress.root_id, first.progress.scan_id, &control);
        let rescan = async move {
            started.notified().await;
            let _second = scan(&mut second_connection, directory.path(), 30)?;
            release.notify_one();
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (outcome, rescanned) = tokio::join!(run, rescan);
        rescanned?;
        assert_eq!(outcome?, FileTypeCoordinationOutcome::Superseded);

        let directory = image_root(1, false)?;
        let mut catalog = CatalogStore::open_in_memory(true)?;
        let completion = scan(&mut catalog, directory.path(), 10)?;
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let detector = Arc::new(QueueDetector::new([DetectorAction::Gated {
            started: Arc::clone(&started),
            release: Arc::clone(&release),
        }])?);
        let coordinator = FileTypeCoordinator::new(catalog, scheduler(Arc::clone(&detector))?);
        let control = FileTypeCoordinationControl::default();
        let run = coordinator.run(completion.progress.root_id, completion.progress.scan_id, &control);
        let change = async {
            started.notified().await;
            detector.set_model("model-b")?;
            release.notify_one();
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (outcome, changed) = tokio::join!(run, change);
        changed?;
        assert_eq!(outcome?, FileTypeCoordinationOutcome::Superseded);
        Ok(())
    }

    #[tokio::test]
    async fn newer_scan_after_last_publication_is_caught_by_final_fence()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = image_root(1, false)?;
        let database = directory.path().join("final-fence.sqlite3");
        let config = CatalogStoreConfig::local_default(database);
        let mut catalog = CatalogStore::open(&config)?;
        let first = scan(&mut catalog, directory.path(), 10)?;
        let mut second_connection = CatalogStore::open(&config)?;
        let detector = Arc::new(QueueDetector::new([DetectorAction::Success])?);
        let fence_reached = Arc::new(Notify::new());
        let fence_release = Arc::new(Notify::new());
        let coordinator = FileTypeCoordinator::new(catalog, scheduler(detector)?)
            .with_final_fence_hook(Arc::clone(&fence_reached), Arc::clone(&fence_release));
        let control = FileTypeCoordinationControl::default();
        let run = coordinator.run(first.progress.root_id, first.progress.scan_id, &control);
        let rescan_after_publish = async move {
            fence_reached.notified().await;
            let _second = scan(&mut second_connection, directory.path(), 30)?;
            fence_release.notify_one();
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (outcome, rescanned) = tokio::join!(run, rescan_after_publish);
        rescanned?;
        assert_eq!(outcome?, FileTypeCoordinationOutcome::Superseded);
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn hardlinks_receive_independent_location_detections() -> Result<(), Box<dyn std::error::Error>> {
        let directory = image_root(1, true)?;
        let mut catalog = CatalogStore::open_in_memory(true)?;
        let completion = scan(&mut catalog, directory.path(), 10)?;
        let detector = Arc::new(QueueDetector::new([
            DetectorAction::Success,
            DetectorAction::Success,
        ])?);
        let coordinator = FileTypeCoordinator::new(catalog, scheduler(Arc::clone(&detector))?);
        assert_eq!(
            coordinator
                .run(
                    completion.progress.root_id,
                    completion.progress.scan_id,
                    &FileTypeCoordinationControl::default(),
                )
                .await?,
            FileTypeCoordinationOutcome::Completed {
                scheduled: 2,
                published: 2,
                failed: 0,
                stale: 0,
            }
        );
        assert_eq!(detector.calls.load(Ordering::Acquire), 2);
        Ok(())
    }
}
