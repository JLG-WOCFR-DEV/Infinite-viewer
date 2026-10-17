//! Lazy, bounded native supervisor for the dedicated file-type sidecar.

#![deny(missing_docs)]

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use atlas_file_type_core::{
    ConfidenceScore, DetectionControl, DetectionDecision, DetectorDescriptor, DetectorError,
    DetectorErrorKind, FileTypeCandidate, FileTypeDetectionFuture, FileTypeDetectionRequest,
    FileTypeDetector,
};
use atlas_file_type_protocol::{
    DetectRequest, DetectionDecisionWire, WorkerCommand, WorkerFailureCode, WorkerResponse, decode_response,
    encode_command, read_frame, write_frame,
};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::{oneshot, watch};

const MAX_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_GRACE: Duration = Duration::from_secs(2);
const MAX_IDLE: Duration = Duration::from_mins(30);
const MAX_STDERR_BYTES: u64 = 64 * 1024;

/// Validated application-owned sidecar executable and fixed arguments.
#[derive(Clone)]
pub struct SidecarSpec {
    executable: ExpectedArtifact,
    runtimes: Vec<ExpectedArtifact>,
    arguments: Vec<OsString>,
}

impl fmt::Debug for SidecarSpec {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SidecarSpec")
            .field("executable", &"[redacted]")
            .field("runtime_count", &self.runtimes.len())
            .field("argument_count", &self.arguments.len())
            .finish()
    }
}

impl SidecarSpec {
    /// Creates a launch specification with pinned sidecar and runtime SHA-256 hashes.
    ///
    /// A macOS app uses its sibling `Contents/Frameworks`; standalone stages remain adjacent.
    ///
    /// # Errors
    ///
    /// Returns a redacted configuration error for inconsistent artifact locations or counts,
    /// a relative executable, or more than eight args.
    pub fn new(
        executable: ExpectedArtifact,
        runtimes: impl IntoIterator<Item = ExpectedArtifact>,
        arguments: impl IntoIterator<Item = impl Into<OsString>>,
    ) -> Result<Self, SupervisorConfigError> {
        let runtimes: Vec<ExpectedArtifact> = runtimes.into_iter().collect();
        let arguments: Vec<OsString> = arguments.into_iter().map(Into::into).collect();
        if arguments.len() > 8 || !artifacts_share_runtime_layout(&executable, &runtimes) {
            return Err(SupervisorConfigError::Launch);
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if runtimes.len() != 1 {
            return Err(SupervisorConfigError::Launch);
        }
        #[cfg(target_os = "windows")]
        if runtimes.len() != 2 {
            return Err(SupervisorConfigError::Launch);
        }
        Ok(Self {
            executable,
            runtimes,
            arguments,
        })
    }

    /// Creates a hash-pinned fixture launch without native runtime artifacts.
    ///
    /// # Errors
    ///
    /// Returns a redacted configuration error for more than eight fixed arguments.
    #[cfg(feature = "test-fixture")]
    pub fn test_fixture(
        executable: ExpectedArtifact,
        arguments: impl IntoIterator<Item = impl Into<OsString>>,
    ) -> Result<Self, SupervisorConfigError> {
        let arguments: Vec<OsString> = arguments.into_iter().map(Into::into).collect();
        if arguments.len() > 8 {
            return Err(SupervisorConfigError::Launch);
        }
        Ok(Self {
            executable,
            runtimes: Vec::new(),
            arguments,
        })
    }
}

/// One absolute application-owned artifact and its expected SHA-256 digest.
#[derive(Clone, Eq, PartialEq)]
pub struct ExpectedArtifact {
    path: PathBuf,
    sha256: [u8; 32],
}

impl fmt::Debug for ExpectedArtifact {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExpectedArtifact")
            .field("path", &"[redacted]")
            .field("sha256", &"[redacted]")
            .finish()
    }
}

impl ExpectedArtifact {
    /// Creates a pinned artifact from an absolute application-derived path.
    ///
    /// # Errors
    ///
    /// Returns an error for a relative path or all-zero digest.
    pub fn new(path: impl Into<PathBuf>, sha256: [u8; 32]) -> Result<Self, SupervisorConfigError> {
        let path = path.into();
        if !path.is_absolute() || sha256.iter().all(|byte| *byte == 0) {
            return Err(SupervisorConfigError::Launch);
        }
        Ok(Self { path, sha256 })
    }
}

/// Bounded lifecycle policy for one sidecar process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SupervisorConfig {
    request_timeout: Duration,
    termination_grace: Duration,
    idle_timeout: Duration,
    stderr_limit: u64,
}

impl SupervisorConfig {
    /// Creates validated request, termination, idle, and stderr bounds.
    ///
    /// # Errors
    ///
    /// Returns an error for zero or excessive values.
    pub const fn new(
        request_timeout: Duration,
        termination_grace: Duration,
        idle_timeout: Duration,
        stderr_limit: u64,
    ) -> Result<Self, SupervisorConfigError> {
        if request_timeout.is_zero() || request_timeout.as_nanos() > MAX_TIMEOUT.as_nanos() {
            return Err(SupervisorConfigError::Timeout);
        }
        if termination_grace.is_zero() || termination_grace.as_nanos() > MAX_GRACE.as_nanos() {
            return Err(SupervisorConfigError::Grace);
        }
        if idle_timeout.is_zero() || idle_timeout.as_nanos() > MAX_IDLE.as_nanos() {
            return Err(SupervisorConfigError::Idle);
        }
        if stderr_limit > MAX_STDERR_BYTES {
            return Err(SupervisorConfigError::Stderr);
        }
        Ok(Self {
            request_timeout,
            termination_grace,
            idle_timeout,
            stderr_limit,
        })
    }
}

/// Supervisor construction failure.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum SupervisorConfigError {
    /// Launch path or arguments are outside the private bounded contract.
    #[error("file type sidecar launch specification is invalid")]
    Launch,
    /// Request timeout is zero or excessive.
    #[error("file type sidecar request timeout is invalid")]
    Timeout,
    /// Termination grace is zero or excessive.
    #[error("file type sidecar termination grace is invalid")]
    Grace,
    /// Idle timeout is zero or excessive.
    #[error("file type sidecar idle timeout is invalid")]
    Idle,
    /// Retained stderr accounting bound is excessive.
    #[error("file type sidecar stderr bound is invalid")]
    Stderr,
}

/// Normalized, path-free invocation failure.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum SupervisorError {
    /// The one executing and one queued request slots are occupied.
    #[error("file type sidecar queue is full")]
    Busy,
    /// Caller cancellation or dropped invocation stopped the request.
    #[error("file type sidecar request was cancelled")]
    Cancelled,
    /// The total queue, spawn, write, and response deadline elapsed.
    #[error("file type sidecar request timed out")]
    TimedOut,
    /// The sidecar could not be started or its private pipe failed.
    #[error("file type sidecar is unavailable")]
    Unavailable,
    /// The response violated framing, version, size, or correlation rules.
    #[error("file type sidecar protocol failed")]
    Protocol,
    /// A required application-owned artifact is missing or does not match its pinned SHA-256.
    #[error("file type sidecar artifact integrity failed")]
    Integrity,
}

/// Redacted failure to complete deterministic supervisor shutdown.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
#[error("file type sidecar shutdown failed")]
pub struct SupervisorShutdownError;

/// Cloneable cooperative cancellation signal for one invocation.
#[derive(Clone, Debug)]
pub struct SupervisorCancellation {
    sender: Arc<watch::Sender<bool>>,
}

impl Default for SupervisorCancellation {
    fn default() -> Self {
        let (sender, _) = watch::channel(false);
        Self {
            sender: Arc::new(sender),
        }
    }
}

impl SupervisorCancellation {
    /// Requests cancellation once.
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

    /// Reports whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        *self.sender.borrow()
    }
}

#[derive(Default)]
struct Metrics {
    generation: AtomicU64,
    starts: AtomicU64,
    kills: AtomicU64,
    reaps: AtomicU64,
    running: AtomicBool,
    queued: AtomicU64,
    stderr_retained: AtomicU64,
    stderr_discarded: AtomicU64,
    shutdown_acks: AtomicU64,
}

/// Read-only lifecycle counters containing no path, stderr content, or detector output.
#[derive(Clone)]
pub struct SupervisorMetrics {
    inner: Arc<Metrics>,
}

impl SupervisorMetrics {
    /// Returns the current process generation fence.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.inner.generation.load(Ordering::Acquire)
    }

    /// Returns successful spawn count.
    #[must_use]
    pub fn starts(&self) -> u64 {
        self.inner.starts.load(Ordering::Acquire)
    }

    /// Returns forced-kill count.
    #[must_use]
    pub fn kills(&self) -> u64 {
        self.inner.kills.load(Ordering::Acquire)
    }

    /// Returns reaped-child count.
    #[must_use]
    pub fn reaps(&self) -> u64 {
        self.inner.reaps.load(Ordering::Acquire)
    }

    /// Reports whether a managed child currently exists.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.inner.running.load(Ordering::Acquire)
    }

    /// Returns requests waiting in the single bounded queue slot.
    #[must_use]
    pub fn queued(&self) -> u64 {
        self.inner.queued.load(Ordering::Acquire)
    }

    /// Returns stderr bytes counted within the retention bound, without their content.
    #[must_use]
    pub fn stderr_retained_bytes(&self) -> u64 {
        self.inner.stderr_retained.load(Ordering::Acquire)
    }

    /// Returns stderr bytes drained beyond the retention bound, without their content.
    #[must_use]
    pub fn stderr_discarded_bytes(&self) -> u64 {
        self.inner.stderr_discarded.load(Ordering::Acquire)
    }

    /// Returns orderly worker shutdown acknowledgements observed before process exit.
    #[must_use]
    pub fn shutdown_acks(&self) -> u64 {
        self.inner.shutdown_acks.load(Ordering::Acquire)
    }
}

struct Invocation {
    request: DetectRequest,
    deadline: Instant,
    cancellation: watch::Receiver<bool>,
    abandoned: watch::Receiver<bool>,
    response: oneshot::Sender<Result<WorkerResponse, SupervisorError>>,
}

/// Lazy actor-backed supervisor. Clones share one process and one bounded queue.
pub struct FileTypeSupervisor {
    ownership: Arc<SupervisorOwnership>,
    config: SupervisorConfig,
    metrics: SupervisorMetrics,
}

impl Clone for FileTypeSupervisor {
    fn clone(&self) -> Self {
        Self {
            ownership: Arc::clone(&self.ownership),
            config: self.config,
            metrics: self.metrics.clone(),
        }
    }
}

struct SupervisorOwnership {
    requests: Mutex<Option<SyncSender<Invocation>>>,
    shutdown: Arc<AtomicBool>,
    lifecycle: Mutex<ActorLifecycle>,
    stopped: Condvar,
}

struct ActorLifecycle {
    handle: Option<thread::JoinHandle<()>>,
    joining: bool,
    stopped: bool,
    failed: bool,
}

/// Adapter from the pure detector contract to the isolated native sidecar.
///
/// The adapter carries no path outside Rust and validates the descriptor returned by every worker
/// response against its protocol descriptor while advertising a separately source-fenced cache
/// descriptor to schedulers and catalogue readers.
#[derive(Clone)]
pub struct SidecarFileTypeDetector {
    supervisor: FileTypeSupervisor,
    protocol_descriptor: DetectorDescriptor,
    cache_descriptor: DetectorDescriptor,
}

impl SidecarFileTypeDetector {
    /// Creates an adapter whose protocol and cache identities are identical.
    ///
    /// This compatibility constructor is appropriate for isolated benchmarks. Product wiring
    /// must use [`Self::with_descriptors`] so cache identity includes the trusted runtime hashes.
    #[must_use]
    pub fn new(supervisor: FileTypeSupervisor, descriptor: DetectorDescriptor) -> Self {
        Self {
            supervisor,
            protocol_descriptor: descriptor.clone(),
            cache_descriptor: descriptor,
        }
    }

    /// Creates an adapter with distinct worker-protocol and durable-cache identities.
    #[must_use]
    pub const fn with_descriptors(
        supervisor: FileTypeSupervisor,
        protocol_descriptor: DetectorDescriptor,
        cache_descriptor: DetectorDescriptor,
    ) -> Self {
        Self {
            supervisor,
            protocol_descriptor,
            cache_descriptor,
        }
    }
}

impl FileTypeDetector for SidecarFileTypeDetector {
    fn descriptor(&self) -> DetectorDescriptor {
        self.cache_descriptor.clone()
    }

    fn detect<'a>(
        &'a self,
        request: &'a FileTypeDetectionRequest,
        control: DetectionControl,
    ) -> FileTypeDetectionFuture<'a> {
        Box::pin(async move {
            let request = protocol_request(request)?;
            let cancellation = SupervisorCancellation::default();
            let detection = self.supervisor.detect(request, &cancellation);
            tokio::pin!(detection);
            let response = tokio::select! {
                biased;
                () = control.cancelled() => {
                    let _ = cancellation.cancel();
                    return Err(DetectorError::new(DetectorErrorKind::Cancelled));
                }
                result = &mut detection => result.map_err(map_supervisor_error)?,
            };
            response_to_candidate(response, &self.protocol_descriptor)
        })
    }
}

fn protocol_request(request: &FileTypeDetectionRequest) -> Result<DetectRequest, DetectorError> {
    let path = atlas_file_type_protocol::NativePathWire::try_from_blob(request.source_path().as_blob())
        .map_err(|_| DetectorError::new(DetectorErrorKind::InvalidOutput))?;
    let source = request.source_fingerprint();
    let fingerprint = atlas_file_type_protocol::SourceFingerprintWire::new(
        source.file_id().clone(),
        source.byte_size(),
        source.modified_seconds(),
        source.modified_nanoseconds(),
    )
    .map_err(|_| DetectorError::new(DetectorErrorKind::InvalidOutput))?;
    DetectRequest::new(request.request_id(), request.source_id(), path, fingerprint)
        .map_err(|_| DetectorError::new(DetectorErrorKind::InvalidOutput))
}

fn response_to_candidate(
    response: WorkerResponse,
    expected_descriptor: &DetectorDescriptor,
) -> Result<FileTypeCandidate, DetectorError> {
    match response {
        WorkerResponse::Detected { payload, .. } => {
            let descriptor = DetectorDescriptor::new(
                payload.descriptor().detector_id(),
                payload.descriptor().adapter_version(),
                payload.descriptor().model_version(),
                payload.descriptor().mode(),
            )
            .map_err(|_| DetectorError::new(DetectorErrorKind::InvalidOutput))?;
            if &descriptor != expected_descriptor {
                return Err(DetectorError::new(DetectorErrorKind::InvalidOutput));
            }
            let score = ConfidenceScore::from_parts(payload.score_parts())
                .map_err(|_| DetectorError::new(DetectorErrorKind::InvalidOutput))?;
            let decision = match payload.decision() {
                DetectionDecisionWire::Trusted => DetectionDecision::Trusted,
                DetectionDecisionWire::GenericFallback => DetectionDecision::GenericFallback,
            };
            FileTypeCandidate::new(
                payload.label(),
                payload.mime_type(),
                payload.group(),
                score,
                decision,
                payload.extensions().iter().cloned(),
            )
            .map_err(|_| DetectorError::new(DetectorErrorKind::InvalidOutput))
        }
        WorkerResponse::Failed { code, .. } => Err(DetectorError::new(map_worker_failure(code))),
        WorkerResponse::ShutdownAck => Err(DetectorError::new(DetectorErrorKind::InvalidOutput)),
    }
}

const fn map_worker_failure(code: WorkerFailureCode) -> DetectorErrorKind {
    match code {
        WorkerFailureCode::Unavailable => DetectorErrorKind::Unavailable,
        WorkerFailureCode::Unsupported => DetectorErrorKind::Unsupported,
        WorkerFailureCode::SourceChanged => DetectorErrorKind::SourceChanged,
        WorkerFailureCode::ResourceLimit => DetectorErrorKind::ResourceLimit,
        WorkerFailureCode::Internal => DetectorErrorKind::Internal,
        WorkerFailureCode::InvalidOutput => DetectorErrorKind::InvalidOutput,
    }
}

const fn map_supervisor_error(error: SupervisorError) -> DetectorError {
    let kind = match error {
        SupervisorError::Busy => DetectorErrorKind::ResourceLimit,
        SupervisorError::Cancelled => DetectorErrorKind::Cancelled,
        SupervisorError::TimedOut => DetectorErrorKind::TimedOut,
        SupervisorError::Unavailable | SupervisorError::Integrity => DetectorErrorKind::Unavailable,
        SupervisorError::Protocol => DetectorErrorKind::InvalidOutput,
    };
    DetectorError::new(kind)
}

impl FileTypeSupervisor {
    /// Starts only the lifecycle actor; the native process remains lazy until first detection.
    #[must_use]
    pub fn new(spec: SidecarSpec, config: SupervisorConfig) -> Self {
        let (requests, receiver) = mpsc::sync_channel(1);
        let metrics = SupervisorMetrics {
            inner: Arc::new(Metrics::default()),
        };
        let actor_metrics = metrics.clone();
        let shutdown = Arc::new(AtomicBool::new(false));
        let actor_shutdown = Arc::clone(&shutdown);
        let handle =
            thread::spawn(move || run_actor(spec, config, actor_metrics, &receiver, &actor_shutdown));
        Self {
            ownership: Arc::new(SupervisorOwnership {
                requests: Mutex::new(Some(requests)),
                shutdown,
                lifecycle: Mutex::new(ActorLifecycle {
                    handle: Some(handle),
                    joining: false,
                    stopped: false,
                    failed: false,
                }),
                stopped: Condvar::new(),
            }),
            config,
            metrics,
        }
    }

    /// Returns redacted lifecycle counters.
    #[must_use]
    pub fn metrics(&self) -> SupervisorMetrics {
        self.metrics.clone()
    }

    /// Stops new submissions, terminates and reaps any child, and joins the lifecycle actor.
    ///
    /// Repeated and concurrent calls wait for the same terminal acknowledgement and succeed once
    /// the actor has joined.
    ///
    /// # Errors
    ///
    /// Returns a redacted error if lifecycle synchronization is poisoned or the actor panicked.
    pub fn shutdown(&self) -> Result<(), SupervisorShutdownError> {
        self.ownership.shutdown()
    }

    /// Detects one source with total deadline, cancellation, and drop safety.
    ///
    /// # Errors
    ///
    /// Returns a normalized error for saturation, cancellation, timeout, process, or protocol failure.
    pub async fn detect(
        &self,
        request: DetectRequest,
        cancellation: &SupervisorCancellation,
    ) -> Result<WorkerResponse, SupervisorError> {
        if cancellation.is_cancelled() {
            return Err(SupervisorError::Cancelled);
        }
        if self.ownership.shutdown.load(Ordering::Acquire) {
            return Err(SupervisorError::Unavailable);
        }
        let (response, receiver) = oneshot::channel();
        let (abandoned, abandoned_receiver) = watch::channel(false);
        let mut guard = InvocationGuard {
            abandoned: Some(abandoned),
        };
        let invocation = Invocation {
            request,
            deadline: Instant::now() + self.config.request_timeout,
            cancellation: cancellation.sender.subscribe(),
            abandoned: abandoned_receiver,
            response,
        };
        let send_result = {
            let requests = self
                .ownership
                .requests
                .lock()
                .map_err(|_| SupervisorError::Unavailable)?;
            if self.ownership.shutdown.load(Ordering::Acquire) {
                return Err(SupervisorError::Unavailable);
            }
            let sender = requests.as_ref().ok_or(SupervisorError::Unavailable)?;
            self.metrics.inner.queued.fetch_add(1, Ordering::AcqRel);
            let send_result = sender.try_send(invocation);
            drop(requests);
            send_result
        };
        if let Err(error) = send_result {
            self.metrics.inner.queued.fetch_sub(1, Ordering::AcqRel);
            return Err(match error {
                TrySendError::Full(_) => SupervisorError::Busy,
                TrySendError::Disconnected(_) => SupervisorError::Unavailable,
            });
        }
        let result = receiver.await.map_err(|_| SupervisorError::Unavailable)?;
        guard.disarm();
        result
    }
}

impl SupervisorOwnership {
    fn shutdown(&self) -> Result<(), SupervisorShutdownError> {
        let requests = {
            let mut requests = self.requests.lock().map_err(|_| SupervisorShutdownError)?;
            self.shutdown.store(true, Ordering::Release);
            requests.take()
        };
        drop(requests);

        let handle = {
            let mut lifecycle = self.lifecycle.lock().map_err(|_| SupervisorShutdownError)?;
            loop {
                if lifecycle.stopped {
                    return if lifecycle.failed {
                        Err(SupervisorShutdownError)
                    } else {
                        Ok(())
                    };
                }
                if !lifecycle.joining {
                    lifecycle.joining = true;
                    break lifecycle.handle.take();
                }
                lifecycle = self
                    .stopped
                    .wait(lifecycle)
                    .map_err(|_| SupervisorShutdownError)?;
            }
        };
        let joined = handle.is_none_or(|handle| handle.join().is_ok());
        let mut lifecycle = self.lifecycle.lock().map_err(|_| SupervisorShutdownError)?;
        lifecycle.stopped = true;
        lifecycle.joining = false;
        lifecycle.failed = !joined;
        self.stopped.notify_all();
        drop(lifecycle);
        if joined {
            Ok(())
        } else {
            Err(SupervisorShutdownError)
        }
    }
}

impl Drop for SupervisorOwnership {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

struct InvocationGuard {
    abandoned: Option<watch::Sender<bool>>,
}

impl InvocationGuard {
    fn disarm(&mut self) {
        self.abandoned.take();
    }
}

impl Drop for InvocationGuard {
    fn drop(&mut self) {
        if let Some(sender) = self.abandoned.take() {
            let _changed = sender.send(true);
        }
    }
}

struct ManagedChild {
    child: Child,
    writes: SyncSender<WriteRequest>,
    responses: Receiver<Result<Vec<u8>, SupervisorError>>,
    stdin_thread: thread::JoinHandle<()>,
    stdout_thread: thread::JoinHandle<()>,
    stderr_thread: thread::JoinHandle<()>,
    generation: u64,
}

struct WriteRequest {
    payload: Vec<u8>,
    completion: SyncSender<Result<(), SupervisorError>>,
}

struct Actor {
    spec: SidecarSpec,
    config: SupervisorConfig,
    metrics: SupervisorMetrics,
    process: Option<ManagedChild>,
    idle_deadline: Option<Instant>,
}

fn run_actor(
    spec: SidecarSpec,
    config: SupervisorConfig,
    metrics: SupervisorMetrics,
    requests: &Receiver<Invocation>,
    shutdown: &AtomicBool,
) {
    let mut actor = Actor {
        spec,
        config,
        metrics,
        process: None,
        idle_deadline: None,
    };
    loop {
        if shutdown.load(Ordering::Acquire) {
            actor.terminate(true);
            reject_pending(requests, &actor.metrics);
            return;
        }
        let invocation = if let Some(deadline) = actor.idle_deadline {
            match requests.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(request) => Some(request),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    actor.terminate(true);
                    actor.idle_deadline = None;
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => None,
            }
        } else {
            requests.recv().ok()
        };
        let Some(invocation) = invocation else {
            actor.terminate(true);
            reject_pending(requests, &actor.metrics);
            return;
        };
        actor.metrics.inner.queued.fetch_sub(1, Ordering::AcqRel);
        actor.idle_deadline = None;
        let result = actor.execute(&invocation, shutdown);
        if actor.process.is_some() {
            actor.idle_deadline = Some(Instant::now() + actor.config.idle_timeout);
        }
        let _ignored = invocation.response.send(result);
    }
}

fn reject_pending(requests: &Receiver<Invocation>, metrics: &SupervisorMetrics) {
    while let Ok(invocation) = requests.try_recv() {
        metrics.inner.queued.fetch_sub(1, Ordering::AcqRel);
        let _ = invocation.response.send(Err(SupervisorError::Unavailable));
    }
}

impl Actor {
    fn execute(
        &mut self,
        invocation: &Invocation,
        shutdown: &AtomicBool,
    ) -> Result<WorkerResponse, SupervisorError> {
        check_invocation(invocation, shutdown)?;
        if self.process.is_none() {
            self.spawn(invocation, shutdown)?;
        }
        let result = exchange(
            self.process.as_mut().ok_or(SupervisorError::Unavailable)?,
            invocation,
            shutdown,
        );
        if result.is_err() {
            self.terminate(true);
        }
        result
    }

    fn spawn(&mut self, invocation: &Invocation, shutdown: &AtomicBool) -> Result<(), SupervisorError> {
        let check = || check_invocation(invocation, shutdown);
        verify_artifact(&self.spec.executable, check)?;
        for runtime in &self.spec.runtimes {
            verify_artifact(runtime, check)?;
        }
        check()?;
        let mut command = Command::new(&self.spec.executable.path);
        command
            .args(&self.spec.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|_| SupervisorError::Unavailable)?;
        let stdin = child.stdin.take().ok_or(SupervisorError::Unavailable)?;
        let stdout = child.stdout.take().ok_or(SupervisorError::Unavailable)?;
        let stderr = child.stderr.take().ok_or(SupervisorError::Unavailable)?;
        let generation = self.metrics.inner.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.metrics.inner.starts.fetch_add(1, Ordering::AcqRel);
        self.metrics.inner.running.store(true, Ordering::Release);
        let (writes, write_receiver) = mpsc::sync_channel(1);
        let stdin_thread = thread::spawn(move || drain_stdin(stdin, &write_receiver));
        let (responses_sender, responses) = mpsc::sync_channel(1);
        let stdout_thread = thread::spawn(move || drain_stdout(stdout, &responses_sender));
        let stderr_thread = drain_stderr(stderr, self.config.stderr_limit, Arc::clone(&self.metrics.inner));
        self.process = Some(ManagedChild {
            child,
            writes,
            responses,
            stdin_thread,
            stdout_thread,
            stderr_thread,
            generation,
        });
        Ok(())
    }

    fn terminate(&mut self, cooperative: bool) {
        let Some(mut process) = self.process.take() else {
            return;
        };
        self.metrics.inner.generation.fetch_add(1, Ordering::AcqRel);
        let deadline = Instant::now() + self.config.termination_grace;
        if cooperative && request_shutdown_ack(&process, deadline) {
            self.metrics.inner.shutdown_acks.fetch_add(1, Ordering::AcqRel);
        }
        let exited = loop {
            match process.child.try_wait() {
                Ok(Some(_)) => break true,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(2)),
                Ok(None) | Err(_) => break false,
            }
        };
        if !exited {
            self.metrics.inner.kills.fetch_add(1, Ordering::AcqRel);
            let _ = process.child.kill();
        }
        let _ = process.child.wait();
        drop(process.writes);
        drop(process.responses);
        let _ = process.stdin_thread.join();
        let _ = process.stdout_thread.join();
        let _ = process.stderr_thread.join();
        self.metrics.inner.reaps.fetch_add(1, Ordering::AcqRel);
        self.metrics.inner.running.store(false, Ordering::Release);
    }
}

fn request_shutdown_ack(process: &ManagedChild, deadline: Instant) -> bool {
    let Ok(payload) = encode_command(&WorkerCommand::Shutdown) else {
        return false;
    };
    let (completion, receipt) = mpsc::sync_channel(1);
    if process
        .writes
        .try_send(WriteRequest { payload, completion })
        .is_err()
    {
        return false;
    }
    receive_shutdown_ack(&receipt, &process.responses, deadline)
}

fn receive_shutdown_ack(
    receipt: &Receiver<Result<(), SupervisorError>>,
    responses: &Receiver<Result<Vec<u8>, SupervisorError>>,
    deadline: Instant,
) -> bool {
    // A queued acknowledgement remains observable if the actor was descheduled at the deadline.
    // Both waits share the same grace period; zero remaining time only inspects queued messages.
    if !matches!(
        receipt.recv_timeout(deadline.saturating_duration_since(Instant::now())),
        Ok(Ok(()))
    ) {
        return false;
    }
    let Ok(Ok(payload)) = responses.recv_timeout(deadline.saturating_duration_since(Instant::now())) else {
        return false;
    };
    matches!(decode_response(&payload), Ok(WorkerResponse::ShutdownAck))
}

fn artifacts_share_runtime_layout(executable: &ExpectedArtifact, runtimes: &[ExpectedArtifact]) -> bool {
    let Some(directory) = executable
        .path
        .parent()
        .and_then(atlas_file_type_runtime_layout::runtime_directory)
    else {
        return false;
    };
    runtimes.iter().all(|runtime| {
        runtime
            .path
            .parent()
            .is_some_and(|runtime_parent| runtime_parent == directory)
    })
}

fn verify_artifact(
    artifact: &ExpectedArtifact,
    mut check: impl FnMut() -> Result<(), SupervisorError>,
) -> Result<(), SupervisorError> {
    check()?;
    let path_metadata = std::fs::symlink_metadata(&artifact.path).map_err(|_| SupervisorError::Integrity)?;
    if !path_metadata.file_type().is_file() || path_metadata.file_type().is_symlink() {
        return Err(SupervisorError::Integrity);
    }
    let mut file = std::fs::File::open(&artifact.path).map_err(|_| SupervisorError::Integrity)?;
    let metadata = file.metadata().map_err(|_| SupervisorError::Integrity)?;
    if !metadata.file_type().is_file() {
        return Err(SupervisorError::Integrity);
    }
    let observed = hash_artifact(&mut file, check)?;
    if observed == artifact.sha256 {
        Ok(())
    } else {
        Err(SupervisorError::Integrity)
    }
}

fn hash_artifact(
    reader: &mut impl Read,
    mut check: impl FnMut() -> Result<(), SupervisorError>,
) -> Result<[u8; 32], SupervisorError> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 8 * 1024];
    loop {
        check()?;
        let read = reader.read(&mut buffer).map_err(|_| SupervisorError::Integrity)?;
        check()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize().into();
    check()?;
    Ok(digest)
}

fn check_invocation(invocation: &Invocation, shutdown: &AtomicBool) -> Result<(), SupervisorError> {
    if shutdown.load(Ordering::Acquire) {
        return Err(SupervisorError::Unavailable);
    }
    if *invocation.abandoned.borrow() || *invocation.cancellation.borrow() {
        return Err(SupervisorError::Cancelled);
    }
    if Instant::now() >= invocation.deadline {
        return Err(SupervisorError::TimedOut);
    }
    Ok(())
}

fn exchange(
    process: &ManagedChild,
    invocation: &Invocation,
    shutdown: &AtomicBool,
) -> Result<WorkerResponse, SupervisorError> {
    check_invocation(invocation, shutdown)?;
    let generation = process.generation;
    let payload = encode_command(&WorkerCommand::Detect(invocation.request.clone()))
        .map_err(|_| SupervisorError::Protocol)?;
    let (write_completion, write_receipt) = mpsc::sync_channel(1);
    process
        .writes
        .try_send(WriteRequest {
            payload,
            completion: write_completion,
        })
        .map_err(|_| SupervisorError::Unavailable)?;
    wait_for_write(&write_receipt, invocation, shutdown)?;
    let payload = loop {
        check_invocation(invocation, shutdown)?;
        match process.responses.try_recv() {
            Ok(result) => break result?,
            Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(2)),
            Err(TryRecvError::Disconnected) => return Err(SupervisorError::Unavailable),
        }
    };
    let response = decode_response(&payload).map_err(|_| SupervisorError::Protocol)?;
    if process.generation != generation {
        return Err(SupervisorError::Protocol);
    }
    let correlated = match &response {
        WorkerResponse::Detected { request_id, .. } | WorkerResponse::Failed { request_id, .. } => {
            *request_id == invocation.request.request_id()
        }
        WorkerResponse::ShutdownAck => false,
    };
    if !correlated {
        return Err(SupervisorError::Protocol);
    }
    Ok(response)
}

fn wait_for_write(
    receipt: &Receiver<Result<(), SupervisorError>>,
    invocation: &Invocation,
    shutdown: &AtomicBool,
) -> Result<(), SupervisorError> {
    loop {
        check_invocation(invocation, shutdown)?;
        match receipt.try_recv() {
            Ok(result) => return result,
            Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(2)),
            Err(TryRecvError::Disconnected) => return Err(SupervisorError::Unavailable),
        }
    }
}

fn drain_stdin(mut stdin: ChildStdin, receiver: &Receiver<WriteRequest>) {
    while let Ok(request) = receiver.recv() {
        let result = write_frame(&mut stdin, &request.payload).map_err(|_| SupervisorError::Unavailable);
        let failed = result.is_err();
        let _ = request.completion.send(result);
        if failed {
            return;
        }
    }
}

fn drain_stdout(
    mut stdout: std::process::ChildStdout,
    sender: &SyncSender<Result<Vec<u8>, SupervisorError>>,
) {
    loop {
        let result = match read_frame(&mut stdout) {
            Ok(Some(payload)) => Ok(payload),
            Ok(None) => return,
            Err(_) => Err(SupervisorError::Protocol),
        };
        let failed = result.is_err();
        if sender.send(result).is_err() || failed {
            return;
        }
    }
}

fn drain_stderr(mut stderr: ChildStderr, limit: u64, metrics: Arc<Metrics>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buffer = [0_u8; 1024];
        let mut retained = 0_u64;
        loop {
            let read = match stderr.read(&mut buffer) {
                Ok(0) | Err(_) => return,
                Ok(read) => u64::try_from(read).unwrap_or(u64::MAX),
            };
            let can_retain = limit.saturating_sub(retained);
            let newly_retained = read.min(can_retain);
            retained = retained.saturating_add(newly_retained);
            metrics
                .stderr_retained
                .fetch_add(newly_retained, Ordering::AcqRel);
            metrics
                .stderr_discarded
                .fetch_add(read.saturating_sub(newly_retained), Ordering::AcqRel);
        }
    })
}

/// Returns whether a launch path is absolute without exposing it.
#[must_use]
pub fn is_absolute_launch_path(path: &Path) -> bool {
    path.is_absolute()
}
