use std::collections::{HashMap, HashSet};
use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use atlas_media_protocol::{
    BoundedLine, MAX_COMMAND_FRAME_BYTES, MAX_EVENT_FRAME_BYTES, MediaJob, MediaJobKind, MediaJobResult,
    WorkerCommand, WorkerEvent, WorkerFailureCode, WorkerHealth, WorkerProtocolErrorCode, read_bounded_line,
};
use thiserror::Error;
use uuid::Uuid;

use crate::codec::{
    CodecError, DecodedAnimation, DecodedPreview, decode_animation_with_cancel, decode_image_with_cancel,
    decode_preview_with_cancel, extract_embedded_preview, inspect_source,
};
use crate::lease::{BinaryPublisher, FileCompletion, FilePayload, FilePublisher, LeaseError};
use crate::{MediaScheduler, hello_event};
use atlas_media_protocol::lease_broker::preview_edge;
use atlas_media_protocol::lease_transport::{LeaseGrant, TransportConfiguration};

const COMMAND_POLL_INTERVAL: Duration = Duration::from_millis(20);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);

fn command_wait_duration(has_pending_work: bool, heartbeat_elapsed: Duration) -> Duration {
    let heartbeat_wait = HEARTBEAT_INTERVAL.saturating_sub(heartbeat_elapsed);
    if has_pending_work {
        heartbeat_wait.min(COMMAND_POLL_INTERVAL)
    } else {
        heartbeat_wait
    }
}

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("worker I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("worker JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("worker lease error: {0}")]
    Lease(#[from] LeaseError),
    #[error("worker protocol frame exceeds its bounded transport size")]
    FrameTooLarge,
}

#[derive(Debug)]
enum Inbound {
    Command(WorkerCommand),
    ProtocolError(WorkerProtocolErrorCode),
    EndOfInput,
    Wake,
}

#[derive(Debug)]
struct ExecutionOutcome {
    job: MediaJob,
    result: Result<ExecutionPayload, CodecError>,
}

#[derive(Debug)]
enum ExecutionPayload {
    Metadata(atlas_media_protocol::ImageMetadata),
    Preview(DecodedPreview),
    Animation(DecodedAnimation),
}

pub struct WorkerRuntime {
    max_parallel_decodes: usize,
    advertised_parallel_decodes: u16,
    file_publisher: FilePublisher,
    scheduler: MediaScheduler,
    active: HashMap<Uuid, MediaJob>,
    active_cancels: HashMap<Uuid, Arc<AtomicBool>>,
    cancelled_active: HashSet<Uuid>,
    cancellation_notified: HashSet<Uuid>,
    health: WorkerHealth,
    started_at: Instant,
    heartbeat_sequence: u64,
    configuration: Option<TransportConfiguration>,
    publisher: Option<BinaryPublisher>,
    waiting: HashMap<Uuid, MediaJob>,
    latest_queued: HashMap<atlas_media_protocol::MediaJobKey, Uuid>,
    grants: HashMap<Uuid, LeaseGrant>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl WorkerRuntime {
    /// Creates a media-worker runtime and its lease manager.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the lease directory cannot be initialized.
    pub fn new(max_parallel_decodes: u16, lease_directory: PathBuf) -> Result<Self, RuntimeError> {
        let advertised_parallel_decodes = max_parallel_decodes.max(1);
        Ok(Self {
            max_parallel_decodes: usize::from(advertised_parallel_decodes),
            advertised_parallel_decodes,
            file_publisher: FilePublisher::new(lease_directory)?,
            scheduler: MediaScheduler::default(),
            active: HashMap::new(),
            active_cancels: HashMap::new(),
            cancelled_active: HashSet::new(),
            cancellation_notified: HashSet::new(),
            health: WorkerHealth::Starting,
            started_at: Instant::now(),
            heartbeat_sequence: 0,
            configuration: None,
            publisher: None,
            waiting: HashMap::new(),
            latest_queued: HashMap::new(),
            grants: HashMap::new(),
            wake: None,
        })
    }

    /// Runs the newline-delimited JSON worker protocol over standard input and output.
    ///
    /// # Errors
    ///
    /// Returns an error when protocol serialization, standard I/O, or lease management fails.
    pub fn run_stdio(mut self) -> Result<(), RuntimeError> {
        let (command_tx, command_rx) = mpsc::channel();
        let (result_tx, result_rx) = mpsc::channel();
        let wake_tx = command_tx.clone();
        self.wake = Some(Arc::new(move || {
            let _wake = wake_tx.send(Inbound::Wake);
        }));
        if let Some(wake) = self.wake.as_ref() {
            self.file_publisher.set_wake(Arc::clone(wake));
        }
        spawn_stdin_reader(command_tx);

        let stdout = std::io::stdout();
        let mut writer = BufWriter::new(stdout.lock());
        Self::emit(&mut writer, &hello_event(self.advertised_parallel_decodes))?;
        self.set_health(&mut writer, WorkerHealth::Ready)?;

        let mut shutting_down = false;
        let mut last_heartbeat = Instant::now();
        loop {
            let has_pending_work = !self.active.is_empty() || self.scheduler.snapshot().queued_jobs > 0;
            let wait_duration = command_wait_duration(has_pending_work, last_heartbeat.elapsed());
            match command_rx.recv_timeout(wait_duration) {
                Ok(Inbound::Command(command)) => {
                    if matches!(command, WorkerCommand::Shutdown) {
                        shutting_down = true;
                        self.set_health(&mut writer, WorkerHealth::Stopping)?;
                    } else if !shutting_down {
                        self.handle_command(command, &result_tx, &mut writer)?;
                    }
                }
                Ok(Inbound::ProtocolError(code)) => {
                    Self::emit(&mut writer, &WorkerEvent::ProtocolError { code })?;
                }
                Ok(Inbound::EndOfInput) => {
                    shutting_down = true;
                    self.set_health(&mut writer, WorkerHealth::Stopping)?;
                }
                Ok(Inbound::Wake) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    shutting_down = true;
                }
            }

            if shutting_down {
                for cancel in self.active_cancels.values() {
                    cancel.store(true, Ordering::Release);
                }
                self.publisher.take();
                break;
            }
            self.collect_results(&result_rx, &mut writer)?;
            if !shutting_down {
                self.start_queued_jobs(&result_tx, &mut writer)?;
            }

            if last_heartbeat.elapsed() >= HEARTBEAT_INTERVAL {
                self.emit_heartbeat(&mut writer)?;
                last_heartbeat = Instant::now();
            }

            if shutting_down && self.active.is_empty() {
                break;
            }
        }
        Ok(())
    }

    fn handle_command<W: Write>(
        &mut self,
        command: WorkerCommand,
        result_tx: &Sender<ExecutionOutcome>,
        writer: &mut W,
    ) -> Result<(), RuntimeError> {
        match command {
            WorkerCommand::ConfigureTransport {
                protocol_version,
                configuration,
            } => {
                if protocol_version != atlas_media_protocol::PROTOCOL_VERSION
                    || !self.active.is_empty()
                    || !self.waiting.is_empty()
                    || self.scheduler.snapshot().queued_jobs != 0
                    || self
                        .configuration
                        .as_ref()
                        .is_some_and(|old| old.endpoint.is_none() || self.publisher.is_some())
                {
                    Self::emit(
                        writer,
                        &WorkerEvent::ProtocolError {
                            code: WorkerProtocolErrorCode::InvalidCommand,
                        },
                    )?;
                    return Ok(());
                }
                if configuration.endpoint.is_some() {
                    let wake = self
                        .wake
                        .clone()
                        .ok_or_else(|| std::io::Error::other("missing runtime wake"))?;
                    if let Ok(publisher) = BinaryPublisher::connect(&configuration, wake) {
                        self.publisher = Some(publisher);
                        Self::emit(
                            writer,
                            &WorkerEvent::TransportReady {
                                protocol_version,
                                transport: atlas_media_protocol::LeaseTransport::BinaryChannel,
                            },
                        )?;
                        self.set_health(writer, WorkerHealth::Ready)?;
                    }
                    // A failed startup remains unready. Only an explicit File command can enable it.
                } else {
                    Self::emit(
                        writer,
                        &WorkerEvent::TransportReady {
                            protocol_version,
                            transport: atlas_media_protocol::LeaseTransport::File,
                        },
                    )?;
                    self.set_health(writer, WorkerHealth::Ready)?;
                }
                self.configuration = Some(configuration);
            }
            WorkerCommand::GrantLease { grant } => {
                let Some(job) = self.waiting.remove(&grant.job_id) else {
                    Self::emit(
                        writer,
                        &WorkerEvent::LeaseAbandoned {
                            lease_id: grant.lease_id,
                            transferred: false,
                        },
                    )?;
                    return Ok(());
                };
                let valid = self.configuration.as_ref().is_some_and(|configuration| {
                    configuration.session_id == grant.session_id
                        && configuration.generation == grant.generation
                }) && grant.asset_id == job.asset_id
                    && preview_edge(&job.kind) == Some(grant.max_edge)
                    && grant.max_byte_len == u64::from(grant.max_edge) * u64::from(grant.max_edge) * 4
                    && self
                        .configuration
                        .as_ref()
                        .is_some_and(|c| c.endpoint.is_none() || self.publisher.is_some());
                if !valid {
                    return Err(std::io::Error::other("invalid lease grant").into());
                }
                self.grants.insert(job.id, grant);
                self.start_job(job, result_tx, writer)?;
            }
            WorkerCommand::Submit { job } => {
                if atlas_media_protocol::lease_broker::validate_preview_kind(&job.kind).is_err() {
                    return Self::emit(
                        writer,
                        &WorkerEvent::JobFailed {
                            job_id: job.id,
                            retryable: false,
                            code: WorkerFailureCode::InvalidRequest,
                        },
                    );
                }
                if self.configuration.is_none()
                    || (self.configuration.as_ref().is_some_and(|c| c.endpoint.is_some())
                        && self.publisher.is_none())
                {
                    Self::emit(
                        writer,
                        &WorkerEvent::ProtocolError {
                            code: WorkerProtocolErrorCode::InvalidCommand,
                        },
                    )?;
                    return Ok(());
                }
                self.enqueue_job(job, writer)?;
            }
            WorkerCommand::Cancel { job_id } => {
                self.scheduler.cancel(job_id);
                self.latest_queued.retain(|_, queued| *queued != job_id);
                self.waiting.remove(&job_id);
                if let Some(cancel) = self.active_cancels.get(&job_id) {
                    cancel.store(true, Ordering::Relaxed);
                    self.cancelled_active.insert(job_id);
                }
                if !self.active.contains_key(&job_id) {
                    self.notify_cancelled(job_id, writer)?;
                }
            }
            WorkerCommand::ReleaseLease { lease_id } => {
                self.file_publisher.release(lease_id)?;
            }
            WorkerCommand::MeasureClock { nonce } => {
                let received_us = atlas_media_protocol::lease_metrics::ticks_us();
                let sent_us = atlas_media_protocol::lease_metrics::ticks_us();
                Self::emit(
                    writer,
                    &WorkerEvent::ClockSample {
                        nonce,
                        received_us,
                        sent_us,
                    },
                )?;
            }
            WorkerCommand::Ping { nonce } => {
                Self::emit(writer, &WorkerEvent::Pong { nonce })?;
            }
            WorkerCommand::Shutdown => {}
        }
        Ok(())
    }

    fn enqueue_job<W: Write>(&mut self, job: MediaJob, writer: &mut W) -> Result<(), RuntimeError> {
        let job_id = job.id;
        let key = job.key();
        if self.scheduler.submit(job).is_err() {
            return Self::emit(
                writer,
                &WorkerEvent::JobFailed {
                    job_id,
                    retryable: true,
                    code: WorkerFailureCode::QueueFull,
                },
            );
        }
        if let Some(superseded) = self.latest_queued.insert(key.clone(), job_id)
            && superseded != job_id
        {
            self.notify_cancelled(superseded, writer)?;
        }
        let superseded_waiting: Vec<_> = self
            .waiting
            .values()
            .filter(|waiting| waiting.id != job_id && waiting.key() == key)
            .map(|waiting| waiting.id)
            .collect();
        for superseded in superseded_waiting {
            self.waiting.remove(&superseded);
            self.notify_cancelled(superseded, writer)?;
        }
        Ok(())
    }

    fn start_queued_jobs<W: Write>(
        &mut self,
        result_tx: &Sender<ExecutionOutcome>,
        writer: &mut W,
    ) -> Result<(), RuntimeError> {
        while self.active.len() + self.waiting.len() < self.max_parallel_decodes {
            let Some(job) = self.scheduler.pop_next() else {
                break;
            };
            self.latest_queued.remove(&job.key());
            if preview_edge(&job.kind).is_some() {
                let job_id = job.id;
                self.waiting.insert(job_id, job);
                Self::emit(writer, &WorkerEvent::LeaseRequested { job_id })?;
            } else {
                self.start_job(job, result_tx, writer)?;
            }
        }
        self.update_busy_health(writer)
    }

    fn start_job<W: Write>(
        &mut self,
        job: MediaJob,
        result_tx: &Sender<ExecutionOutcome>,
        writer: &mut W,
    ) -> Result<(), RuntimeError> {
        let job_id = job.id;
        let asset_id = job.asset_id;
        let cancel = Arc::new(AtomicBool::new(false));
        self.active.insert(job_id, job.clone());
        self.active_cancels.insert(job_id, cancel.clone());
        Self::emit(writer, &WorkerEvent::JobStarted { job_id, asset_id })?;
        let thread_tx = result_tx.clone();
        let wake = self.wake.clone();
        thread::spawn(move || {
            let result = execute_job(&job, &cancel);
            let _send = thread_tx.send(ExecutionOutcome { job, result });
            if let Some(wake) = wake {
                wake();
            }
        });
        Ok(())
    }

    fn collect_publications<W: Write>(&mut self, writer: &mut W) -> Result<(), RuntimeError> {
        while let Some(completion) = self.file_publisher.collect()? {
            let completed = match completion {
                FileCompletion::Released {
                    lease_id,
                    cancelled_job: Some(job_id),
                } => {
                    self.finish_file_cancel(job_id, lease_id, writer)?;
                    continue;
                }
                FileCompletion::Released {
                    lease_id,
                    cancelled_job: None,
                } => {
                    Self::emit(writer, &WorkerEvent::LeaseReleased { lease_id })?;
                    continue;
                }
                FileCompletion::Published(completed) => completed,
            };
            let job_id = completed.job_id;
            let result = completed
                .result
                .map_err(|()| std::io::Error::other("file publication failed"))?;
            if self.cancelled_active.contains(&job_id) && result.is_some() {
                drop(result);
                self.file_publisher.abandon(job_id, completed.lease_id)?;
                continue;
            }
            if result.is_none() {
                self.finish_file_cancel(job_id, completed.lease_id, writer)?;
                continue;
            }
            self.active.remove(&job_id);
            self.active_cancels.remove(&job_id);
            self.grants.remove(&job_id);
            if let Some(result) = result {
                if atlas_media_protocol::lease_metrics::enabled()
                    && matches!(result, MediaJobResult::Preview { .. })
                {
                    Self::emit(
                        writer,
                        &WorkerEvent::LeaseMeasured {
                            job_id,
                            lease_id: completed.lease_id,
                            started_us: completed.started_us,
                            optimized: !cfg!(debug_assertions),
                        },
                    )?;
                }
                Self::emit(
                    writer,
                    &WorkerEvent::JobFinished {
                        job_id,
                        asset_id: completed.asset_id,
                        result,
                    },
                )?;
            }
        }
        while let Some(completed) = self.publisher.as_ref().and_then(BinaryPublisher::collect) {
            let job_id = completed.job_id;
            self.active.remove(&job_id);
            self.active_cancels.remove(&job_id);
            self.grants.remove(&job_id);
            let result = completed
                .result
                .map_err(|()| std::io::Error::other("binary publication failed"))?;
            if self.cancelled_active.remove(&job_id) || result.is_none() {
                drop(result);
                Self::emit(
                    writer,
                    &WorkerEvent::LeaseAbandoned {
                        lease_id: completed.lease_id,
                        transferred: completed.transferred,
                    },
                )?;
                self.notify_cancelled(job_id, writer)?;
                continue;
            }
            if let Some((metadata, image, lease)) = result {
                if atlas_media_protocol::lease_metrics::enabled() {
                    Self::emit(
                        writer,
                        &WorkerEvent::LeaseMeasured {
                            job_id,
                            lease_id: lease.lease_id,
                            started_us: completed.started_us,
                            optimized: !cfg!(debug_assertions),
                        },
                    )?;
                }
                Self::emit(
                    writer,
                    &WorkerEvent::JobFinished {
                        job_id,
                        asset_id: completed.asset_id,
                        result: MediaJobResult::Preview {
                            metadata,
                            image,
                            lease,
                        },
                    },
                )?;
            }
        }
        Ok(())
    }

    fn finish_file_cancel<W: Write>(
        &mut self,
        job_id: Uuid,
        lease_id: Uuid,
        writer: &mut W,
    ) -> Result<(), RuntimeError> {
        self.active.remove(&job_id);
        self.active_cancels.remove(&job_id);
        self.cancelled_active.remove(&job_id);
        if self.grants.remove(&job_id).is_some() {
            Self::emit(
                writer,
                &WorkerEvent::LeaseAbandoned {
                    lease_id,
                    transferred: false,
                },
            )?;
        }
        self.notify_cancelled(job_id, writer)
    }

    fn collect_results<W: Write>(
        &mut self,
        result_rx: &Receiver<ExecutionOutcome>,
        writer: &mut W,
    ) -> Result<(), RuntimeError> {
        self.collect_publications(writer)?;
        while let Ok(outcome) = result_rx.try_recv() {
            let job_id = outcome.job.id;
            let asset_id = outcome.job.asset_id;
            self.active.remove(&job_id);
            let cancel = self.active_cancels.remove(&job_id);

            if self.cancelled_active.remove(&job_id) || matches!(outcome.result, Err(CodecError::Cancelled)) {
                self.grants.remove(&job_id);
                drop(outcome.result);
                self.notify_cancelled(job_id, writer)?;
                continue;
            }

            match outcome.result {
                Ok(ExecutionPayload::Metadata(metadata)) => {
                    Self::emit(
                        writer,
                        &WorkerEvent::JobFinished {
                            job_id,
                            asset_id,
                            result: MediaJobResult::Metadata { metadata },
                        },
                    )?;
                }
                Ok(payload @ (ExecutionPayload::Animation(_) | ExecutionPayload::Preview(_))) => {
                    let grant = self.grants.get(&job_id).cloned();
                    let cancel = cancel.ok_or_else(|| std::io::Error::other("missing decode ownership"))?;
                    self.active.insert(job_id, outcome.job);
                    self.active_cancels.insert(job_id, Arc::clone(&cancel));
                    let started_us = atlas_media_protocol::lease_metrics::ticks_us();
                    match (payload, self.publisher.as_ref(), grant) {
                        (ExecutionPayload::Preview(preview), Some(publisher), Some(grant)) => {
                            publisher.publish(grant, preview, cancel, started_us)?;
                        }
                        (ExecutionPayload::Preview(preview), _, grant) => {
                            self.file_publisher.publish(
                                job_id,
                                asset_id,
                                grant,
                                FilePayload::Preview(preview),
                                cancel,
                                started_us,
                            )?;
                        }
                        (ExecutionPayload::Animation(animation), _, None) => {
                            self.file_publisher.publish(
                                job_id,
                                asset_id,
                                None,
                                FilePayload::Animation(animation),
                                cancel,
                                started_us,
                            )?;
                        }
                        _ => return Err(std::io::Error::other("invalid File publication authority").into()),
                    }
                }
                Err(error) => {
                    self.grants.remove(&job_id);
                    Self::emit(
                        writer,
                        &WorkerEvent::JobFailed {
                            job_id,
                            retryable: is_retryable(&error),
                            code: failure_code(&error),
                        },
                    )?;
                }
            }
        }
        self.update_busy_health(writer)
    }

    fn notify_cancelled<W: Write>(&mut self, job_id: Uuid, writer: &mut W) -> Result<(), RuntimeError> {
        if self.cancellation_notified.insert(job_id) {
            Self::emit(writer, &WorkerEvent::JobCancelled { job_id })?;
        }
        Ok(())
    }

    fn update_busy_health<W: Write>(&mut self, writer: &mut W) -> Result<(), RuntimeError> {
        let next = if self.active.is_empty()
            && self.waiting.is_empty()
            && self.scheduler.snapshot().queued_jobs == 0
        {
            WorkerHealth::Ready
        } else {
            WorkerHealth::Busy
        };
        self.set_health(writer, next)
    }

    fn set_health<W: Write>(&mut self, writer: &mut W, health: WorkerHealth) -> Result<(), RuntimeError> {
        if self.health != health {
            self.health = health;
            Self::emit(writer, &WorkerEvent::HealthChanged { health })?;
        }
        Ok(())
    }

    fn emit_heartbeat<W: Write>(&mut self, writer: &mut W) -> Result<(), RuntimeError> {
        let queued_jobs = self.scheduler.snapshot().queued_jobs;
        let uptime_ms = u64::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
        Self::emit(
            writer,
            &WorkerEvent::Heartbeat {
                sequence: self.heartbeat_sequence,
                uptime_ms,
                queued_jobs: queued_jobs + self.waiting.len(),
                active_jobs: self.active.len(),
            },
        )?;
        self.heartbeat_sequence = self.heartbeat_sequence.wrapping_add(1);
        Ok(())
    }

    fn emit<W: Write>(writer: &mut W, event: &WorkerEvent) -> Result<(), RuntimeError> {
        let frame = serde_json::to_vec(event)?;
        if frame.len() > MAX_EVENT_FRAME_BYTES {
            return Err(RuntimeError::FrameTooLarge);
        }
        writer.write_all(&frame)?;
        writer.write_all(b"\n")?;
        writer.flush()?;
        Ok(())
    }
}

fn spawn_stdin_reader(sender: Sender<Inbound>) {
    thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut reader = BufReader::new(stdin.lock());
        let mut line = Vec::with_capacity(MAX_COMMAND_FRAME_BYTES.saturating_add(1));
        loop {
            match read_bounded_line(&mut reader, &mut line, MAX_COMMAND_FRAME_BYTES) {
                Ok(BoundedLine::EndOfInput) => {
                    let _send = sender.send(Inbound::EndOfInput);
                    break;
                }
                Ok(BoundedLine::Line) => match serde_json::from_slice::<WorkerCommand>(&line) {
                    Ok(command) => {
                        if sender.send(Inbound::Command(command)).is_err() {
                            break;
                        }
                    }
                    Err(_error) => {
                        if sender
                            .send(Inbound::ProtocolError(WorkerProtocolErrorCode::InvalidCommand))
                            .is_err()
                        {
                            break;
                        }
                    }
                },
                Ok(BoundedLine::TooLarge) => {
                    if sender
                        .send(Inbound::ProtocolError(WorkerProtocolErrorCode::FrameTooLarge))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(_error) => {
                    let _send = sender.send(Inbound::ProtocolError(WorkerProtocolErrorCode::InputIo));
                    let _end = sender.send(Inbound::EndOfInput);
                    break;
                }
            }
        }
    });
}

fn execute_job(job: &MediaJob, cancel: &AtomicBool) -> Result<ExecutionPayload, CodecError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CodecError::Cancelled);
    }
    match job.kind {
        MediaJobKind::ScanMetadata => inspect_source(&job.source).map(ExecutionPayload::Metadata),
        MediaJobKind::DecodeEditedImage { ref recipe } => {
            crate::photo_export::decode_edited_image(&job.source, recipe, cancel)
                .map(ExecutionPayload::Preview)
        }
        MediaJobKind::DecodeAnimation { max_edge } => {
            decode_animation_with_cancel(&job.source, max_edge, cancel)?.map_or_else(
                || inspect_source(&job.source).map(ExecutionPayload::Metadata),
                |animation| Ok(ExecutionPayload::Animation(animation)),
            )
        }
        MediaJobKind::DecodeImage => {
            decode_image_with_cancel(&job.source, cancel).map(ExecutionPayload::Preview)
        }
        MediaJobKind::DecodePreview { max_edge } => {
            decode_preview_with_cancel(&job.source, max_edge, cancel).map(ExecutionPayload::Preview)
        }
        MediaJobKind::ExtractEmbeddedPreview { max_edge } => {
            extract_embedded_preview(&job.source, max_edge).map(ExecutionPayload::Preview)
        }
        MediaJobKind::BuildLod { edge } => {
            decode_preview_with_cancel(&job.source, edge, cancel).map(ExecutionPayload::Preview)
        }
    }
}

fn is_retryable(error: &CodecError) -> bool {
    matches!(error, CodecError::Io(io_error) if matches!(
        io_error.kind(),
        std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::TimedOut
    ))
}

fn failure_code(error: &CodecError) -> WorkerFailureCode {
    match error {
        CodecError::Io(io_error) => match io_error.kind() {
            std::io::ErrorKind::NotFound => WorkerFailureCode::SourceMissing,
            std::io::ErrorKind::PermissionDenied => WorkerFailureCode::SourceDenied,
            _ => WorkerFailureCode::Io,
        },
        CodecError::Avif(atlas_avif_codec::AvifCodecError::PixelLimitExceeded) => {
            WorkerFailureCode::SourceLimitExceeded
        }
        CodecError::Avif(_) | CodecError::Image(_) | CodecError::InvalidDecodedBuffer => {
            WorkerFailureCode::DecodeFailed
        }
        CodecError::Jpeg2000(
            atlas_jpeg2000_codec::Jpeg2000CodecError::InvalidPreviewEdge
            | atlas_jpeg2000_codec::Jpeg2000CodecError::PreviewEdgeTooLarge,
        ) => WorkerFailureCode::InvalidRequest,
        CodecError::Jpeg2000(
            atlas_jpeg2000_codec::Jpeg2000CodecError::SourceTooLarge
            | atlas_jpeg2000_codec::Jpeg2000CodecError::PixelLimitExceeded,
        ) => WorkerFailureCode::SourceLimitExceeded,
        CodecError::Jpeg2000(_) => WorkerFailureCode::DecodeFailed,
        CodecError::Raw(atlas_raw_preview_codec::RawPreviewError::InvalidPreviewEdge) => {
            WorkerFailureCode::InvalidRequest
        }
        CodecError::Raw(
            atlas_raw_preview_codec::RawPreviewError::SourceTooLarge
            | atlas_raw_preview_codec::RawPreviewError::PixelLimitExceeded,
        ) => WorkerFailureCode::SourceLimitExceeded,
        CodecError::Raw(_) => WorkerFailureCode::DecodeFailed,
        CodecError::Psd(atlas_psd_codec::PsdCodecError::InvalidPreviewEdge) => {
            WorkerFailureCode::InvalidRequest
        }
        CodecError::Psd(
            atlas_psd_codec::PsdCodecError::SourceTooLarge
            | atlas_psd_codec::PsdCodecError::PixelLimitExceeded
            | atlas_psd_codec::PsdCodecError::DecodedDataLimitExceeded,
        ) => WorkerFailureCode::SourceLimitExceeded,
        CodecError::Psd(
            atlas_psd_codec::PsdCodecError::UnsupportedVersion
            | atlas_psd_codec::PsdCodecError::UnsupportedChannelLayout
            | atlas_psd_codec::PsdCodecError::UnsupportedDepth
            | atlas_psd_codec::PsdCodecError::UnsupportedColorMode
            | atlas_psd_codec::PsdCodecError::UnsupportedCompression
            | atlas_psd_codec::PsdCodecError::UnsupportedPrediction,
        ) => WorkerFailureCode::UnsupportedFormat,
        CodecError::Psd(_) => WorkerFailureCode::DecodeFailed,
        CodecError::Svg(
            atlas_svg_codec::SvgDecodeError::Parse(_)
            | atlas_svg_codec::SvgDecodeError::SvgzDecompression
            | atlas_svg_codec::SvgDecodeError::InvalidDimensions,
        ) => WorkerFailureCode::DecodeFailed,
        CodecError::Svg(atlas_svg_codec::SvgDecodeError::InvalidPreviewEdge) => {
            WorkerFailureCode::InvalidRequest
        }
        CodecError::Svg(
            atlas_svg_codec::SvgDecodeError::SourceTooLarge
            | atlas_svg_codec::SvgDecodeError::PixelLimitExceeded { .. }
            | atlas_svg_codec::SvgDecodeError::BufferAllocationFailed,
        ) => WorkerFailureCode::SourceLimitExceeded,
        #[cfg(target_os = "macos")]
        CodecError::AppleImageIo(_) => WorkerFailureCode::DecodeFailed,
        #[cfg(any(windows, target_os = "linux"))]
        CodecError::PlatformHeif(atlas_platform_image_codec::HeifDecodeError::CodecUnavailable) => {
            WorkerFailureCode::UnsupportedFormat
        }
        #[cfg(any(windows, target_os = "linux"))]
        CodecError::PlatformHeif(
            atlas_platform_image_codec::HeifDecodeError::PixelLimitExceeded
            | atlas_platform_image_codec::HeifDecodeError::BufferOverflow,
        ) => WorkerFailureCode::SourceLimitExceeded,
        #[cfg(any(windows, target_os = "linux"))]
        CodecError::PlatformHeif(_) => WorkerFailureCode::DecodeFailed,
        CodecError::UnsupportedFormat | CodecError::FullResolutionUnavailable => {
            WorkerFailureCode::UnsupportedFormat
        }
        CodecError::EmbeddedPreviewMissing => WorkerFailureCode::DecodeFailed,
        CodecError::InvalidPreviewEdge | CodecError::PreviewEdgeTooLarge | CodecError::TimestampOverflow => {
            WorkerFailureCode::InvalidRequest
        }
        CodecError::AnimationLimitExceeded
        | CodecError::DimensionOverflow
        | CodecError::SourceTooLarge
        | CodecError::SourcePixelsTooLarge
        | CodecError::StrideOverflow => WorkerFailureCode::SourceLimitExceeded,
        CodecError::SourceSizeChanged { .. }
        | CodecError::SourceModified { .. }
        | CodecError::SourceIdentityChanged
        | CodecError::SourceChangedDuringDecode => WorkerFailureCode::SourceChanged,
        CodecError::SourceIdentityUnavailable => WorkerFailureCode::SourceIdentityUnavailable,
        CodecError::SourceNotRegularFile => WorkerFailureCode::SourceNotRegular,
        CodecError::Cancelled => WorkerFailureCode::InvalidRequest,
    }
}

#[must_use]
pub fn default_lease_directory() -> PathBuf {
    std::env::temp_dir().join(format!("infinite-viewer-media-worker-{}", process::id()))
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::time::Duration;

    use atlas_media_protocol::WorkerFailureCode;

    use super::{
        COMMAND_POLL_INTERVAL, CodecError, HEARTBEAT_INTERVAL, command_wait_duration,
        default_lease_directory, failure_code, is_retryable,
    };

    fn cancellation_fixture() -> Result<
        (
            super::WorkerRuntime,
            atlas_media_protocol::MediaJob,
            tempfile::TempDir,
        ),
        Box<dyn std::error::Error>,
    > {
        let directory = tempfile::tempdir()?;
        let runtime = super::WorkerRuntime::new(1, directory.path().join("leases"))?;
        let job = atlas_media_protocol::MediaJob {
            id: uuid::Uuid::new_v4(),
            asset_id: uuid::Uuid::new_v4(),
            priority: atlas_media_protocol::JobPriority::Visible,
            geometry_revision: 0,
            source: atlas_media_protocol::MediaSource::from_absolute_path(
                &directory.path().join("source.png"),
                None,
                None,
                None,
            )?,
            kind: atlas_media_protocol::MediaJobKind::DecodePreview { max_edge: 160 },
        };
        Ok((runtime, job, directory))
    }

    #[test]
    fn active_cancel_is_acknowledged_after_codec_ownership_ends() -> Result<(), Box<dyn std::error::Error>> {
        let (mut runtime, job, _directory) = cancellation_fixture()?;
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        runtime.active.insert(job.id, job.clone());
        runtime.active_cancels.insert(job.id, cancel.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let mut output = Vec::new();
        runtime.handle_command(
            atlas_media_protocol::WorkerCommand::Cancel { job_id: job.id },
            &tx,
            &mut output,
        )?;
        assert!(cancel.load(std::sync::atomic::Ordering::Acquire));
        assert!(output.is_empty());
        tx.send(super::ExecutionOutcome {
            job,
            result: Err(super::CodecError::Cancelled),
        })?;
        runtime.collect_results(&rx, &mut output)?;
        let events: Vec<atlas_media_protocol::WorkerEvent> = output
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice)
            .collect::<Result<_, _>>()?;
        assert!(matches!(
            events.first(),
            Some(atlas_media_protocol::WorkerEvent::JobCancelled { .. })
        ));
        assert!(runtime.active.is_empty());
        Ok(())
    }

    #[test]
    fn waiting_credit_keeps_heartbeats_ping_and_cancel_responsive() -> Result<(), Box<dyn std::error::Error>>
    {
        let (mut runtime, job, _directory) = cancellation_fixture()?;
        let id = job.id;
        runtime.waiting.insert(id, job);
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut output = Vec::new();
        runtime.emit_heartbeat(&mut output)?;
        runtime.handle_command(
            atlas_media_protocol::WorkerCommand::Ping { nonce: 7 },
            &tx,
            &mut output,
        )?;
        runtime.handle_command(
            atlas_media_protocol::WorkerCommand::Cancel { job_id: id },
            &tx,
            &mut output,
        )?;
        let events: Vec<atlas_media_protocol::WorkerEvent> = output
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice)
            .collect::<Result<_, _>>()?;
        assert!(matches!(
            events.first(),
            Some(atlas_media_protocol::WorkerEvent::Heartbeat { queued_jobs: 1, .. })
        ));
        assert!(matches!(
            events.get(1),
            Some(atlas_media_protocol::WorkerEvent::Pong { nonce: 7 })
        ));
        assert!(
            matches!(events.get(2), Some(atlas_media_protocol::WorkerEvent::JobCancelled { job_id }) if *job_id == id)
        );
        assert!(runtime.waiting.is_empty());
        Ok(())
    }

    #[test]
    fn superseded_queued_job_gets_a_terminal_acknowledgement() -> Result<(), Box<dyn std::error::Error>> {
        let (mut runtime, job, _directory) = cancellation_fixture()?;
        let old_id = job.id;
        let mut replacement = job.clone();
        replacement.id = uuid::Uuid::new_v4();
        let mut output = Vec::new();
        runtime.enqueue_job(job, &mut output)?;
        runtime.enqueue_job(replacement, &mut output)?;
        let events: Vec<atlas_media_protocol::WorkerEvent> = output
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice)
            .collect::<Result<_, _>>()?;
        assert!(
            matches!(events.as_slice(), [atlas_media_protocol::WorkerEvent::JobCancelled { job_id }] if *job_id == old_id)
        );
        assert_eq!(runtime.scheduler.snapshot().queued_jobs, 1);
        Ok(())
    }

    #[test]
    fn superseding_a_credit_waiter_does_not_leave_a_decode_slot_occupied()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut runtime, job, _directory) = cancellation_fixture()?;
        let old_id = job.id;
        let mut replacement = job.clone();
        replacement.id = uuid::Uuid::new_v4();
        runtime.waiting.insert(old_id, job);
        let mut output = Vec::new();
        runtime.enqueue_job(replacement, &mut output)?;
        let events: Vec<atlas_media_protocol::WorkerEvent> = output
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice)
            .collect::<Result<_, _>>()?;
        assert!(
            matches!(events.as_slice(), [atlas_media_protocol::WorkerEvent::JobCancelled { job_id }] if *job_id == old_id)
        );
        assert!(runtime.waiting.is_empty());
        assert_eq!(runtime.scheduler.snapshot().queued_jobs, 1);
        Ok(())
    }

    #[test]
    fn command_wait_sleeps_until_heartbeat_only_when_idle() {
        assert_eq!(command_wait_duration(false, Duration::ZERO), HEARTBEAT_INTERVAL);
        assert_eq!(command_wait_duration(true, Duration::ZERO), COMMAND_POLL_INTERVAL);
        assert_eq!(command_wait_duration(false, HEARTBEAT_INTERVAL), Duration::ZERO);
    }

    #[test]
    fn standalone_lease_directory_uses_the_canonical_ephemeral_prefix() {
        let directory = default_lease_directory();
        assert_eq!(directory.parent(), Some(std::env::temp_dir().as_path()));
        let file_name = directory.file_name().and_then(std::ffi::OsStr::to_str);
        assert!(file_name.is_some_and(|name| name.starts_with("infinite-viewer-media-worker-")));
    }

    #[test]
    fn codec_failures_map_to_stable_redacted_codes() {
        let missing = CodecError::Io(std::io::Error::from(ErrorKind::NotFound));
        assert_eq!(failure_code(&missing), WorkerFailureCode::SourceMissing);
        assert!(!is_retryable(&missing));

        let blocked = CodecError::Io(std::io::Error::from(ErrorKind::WouldBlock));
        assert_eq!(failure_code(&blocked), WorkerFailureCode::Io);
        assert!(is_retryable(&blocked));

        assert_eq!(
            failure_code(&CodecError::SourceIdentityChanged),
            WorkerFailureCode::SourceChanged
        );
        assert_eq!(
            failure_code(&CodecError::SourcePixelsTooLarge),
            WorkerFailureCode::SourceLimitExceeded
        );
        assert_eq!(
            failure_code(&CodecError::Avif(
                atlas_avif_codec::AvifCodecError::PixelLimitExceeded,
            )),
            WorkerFailureCode::SourceLimitExceeded
        );
        assert_eq!(
            failure_code(&CodecError::Svg(
                atlas_svg_codec::SvgDecodeError::SvgzDecompression,
            )),
            WorkerFailureCode::DecodeFailed
        );
        assert_eq!(
            failure_code(&CodecError::Svg(atlas_svg_codec::SvgDecodeError::SourceTooLarge,)),
            WorkerFailureCode::SourceLimitExceeded
        );
        assert_eq!(
            failure_code(&CodecError::Jpeg2000(
                atlas_jpeg2000_codec::Jpeg2000CodecError::PixelLimitExceeded,
            )),
            WorkerFailureCode::SourceLimitExceeded
        );
        assert_eq!(
            failure_code(&CodecError::Jpeg2000(
                atlas_jpeg2000_codec::Jpeg2000CodecError::DecoderPanicked,
            )),
            WorkerFailureCode::DecodeFailed
        );
        assert_eq!(
            failure_code(&CodecError::EmbeddedPreviewMissing),
            WorkerFailureCode::DecodeFailed
        );
        assert_eq!(
            failure_code(&CodecError::Raw(
                atlas_raw_preview_codec::RawPreviewError::EmbeddedPreviewMissing,
            )),
            WorkerFailureCode::DecodeFailed
        );
        assert_eq!(
            failure_code(&CodecError::Psd(
                atlas_psd_codec::PsdCodecError::DecodedDataLimitExceeded,
            )),
            WorkerFailureCode::SourceLimitExceeded
        );
        assert_eq!(
            failure_code(&CodecError::Psd(
                atlas_psd_codec::PsdCodecError::UnsupportedPrediction,
            )),
            WorkerFailureCode::UnsupportedFormat
        );
        assert_eq!(
            failure_code(&CodecError::Cancelled),
            WorkerFailureCode::InvalidRequest
        );
    }
    fn output_events(output: &[u8]) -> Result<Vec<atlas_media_protocol::WorkerEvent>, serde_json::Error> {
        output
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice)
            .collect()
    }

    fn injected_file_preview(job: &atlas_media_protocol::MediaJob) -> super::ExecutionOutcome {
        super::ExecutionOutcome {
            job: job.clone(),
            result: Ok(super::ExecutionPayload::Preview(crate::codec::DecodedPreview {
                metadata: atlas_media_protocol::ImageMetadata {
                    media_type: "image/png".to_owned(),
                    source_width: 256,
                    source_height: 128,
                    display_width: 256,
                    display_height: 128,
                    orientation: 1,
                    byte_size: 1,
                    modified_at_ms: None,
                },
                descriptor: atlas_media_protocol::ImageBufferDescriptor {
                    width: 256,
                    height: 128,
                    stride_bytes: 1024,
                    pixel_format: atlas_media_protocol::PixelFormat::Rgba8Unorm,
                    color_space: atlas_media_protocol::ColorSpace::Srgb,
                    content_hash: String::new(),
                },
                rgba: vec![0; 256 * 128 * 4],
            })),
        }
    }

    #[test]
    fn slow_file_write_and_post_rename_cancel_keep_the_control_loop_responsive()
    -> Result<(), Box<dyn std::error::Error>> {
        for target in ["write", "renamed"] {
            let (mut runtime, mut job, directory) = cancellation_fixture()?;
            job.kind = atlas_media_protocol::MediaJobKind::DecodePreview { max_edge: 256 };
            let (entered, observe_entered) = std::sync::mpsc::channel();
            let (resume, paused) = std::sync::mpsc::channel();
            let paused = std::sync::Mutex::new(paused);
            let count = std::sync::atomic::AtomicUsize::new(0);
            let hook = std::sync::Arc::new(move |stage| {
                if stage == target {
                    let index = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if (target == "write" && index == 1) || (target == "renamed" && index == 0) {
                        let _entered = entered.send(());
                        if let Ok(paused) = paused.lock() {
                            let _wait = paused.recv();
                        }
                    }
                }
            });
            runtime.file_publisher =
                crate::lease::FilePublisher::with_io_hook(directory.path().join("paused"), hook)?;
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            runtime.active.insert(job.id, job.clone());
            runtime.active_cancels.insert(job.id, cancel);
            let grant = atlas_media_protocol::lease_transport::LeaseGrant {
                session_id: uuid::Uuid::new_v4(),
                generation: 1,
                job_id: job.id,
                asset_id: job.asset_id,
                lease_id: uuid::Uuid::new_v4(),
                reservation_id: uuid::Uuid::new_v4(),
                max_byte_len: 256 * 256 * 4,
                max_edge: 256,
            };
            runtime.grants.insert(job.id, grant);
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(injected_file_preview(&job))?;
            let mut output = Vec::new();
            runtime.collect_results(&rx, &mut output)?;
            observe_entered.recv_timeout(Duration::from_secs(2))?;
            runtime.handle_command(
                atlas_media_protocol::WorkerCommand::Ping { nonce: 42 },
                &tx,
                &mut output,
            )?;
            runtime.emit_heartbeat(&mut output)?;
            runtime.handle_command(
                atlas_media_protocol::WorkerCommand::Cancel { job_id: job.id },
                &tx,
                &mut output,
            )?;
            let events = output_events(&output)?;
            assert!(
                events
                    .iter()
                    .any(|e| matches!(e, atlas_media_protocol::WorkerEvent::Pong { nonce: 42 }))
            );
            assert!(
                events
                    .iter()
                    .any(|e| matches!(e, atlas_media_protocol::WorkerEvent::Heartbeat { .. }))
            );
            assert!(!events.iter().any(|e| matches!(
                e,
                atlas_media_protocol::WorkerEvent::JobCancelled { .. }
                    | atlas_media_protocol::WorkerEvent::JobFinished { .. }
            )));
            resume.send(())?;
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            loop {
                runtime.collect_results(&rx, &mut output)?;
                if output_events(&output)?
                    .iter()
                    .any(|e| matches!(e, atlas_media_protocol::WorkerEvent::JobCancelled { .. }))
                {
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    return Err("File cancel did not complete".into());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let events = output_events(&output)?;
            assert!(events.iter().any(|e| matches!(
                e,
                atlas_media_protocol::WorkerEvent::LeaseAbandoned {
                    transferred: false,
                    ..
                }
            )));
            assert!(
                !events
                    .iter()
                    .any(|e| matches!(e, atlas_media_protocol::WorkerEvent::JobFinished { .. }))
            );
            assert_eq!(std::fs::read_dir(directory.path().join("paused"))?.count(), 0);
        }
        Ok(())
    }

    #[test]
    fn slow_file_deletion_acknowledges_after_removal_without_blocking_ping()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut runtime, job, directory) = cancellation_fixture()?;
        let (entered, observe_entered) = std::sync::mpsc::channel();
        let (resume, paused) = std::sync::mpsc::channel();
        let paused = std::sync::Mutex::new(paused);
        let hook = std::sync::Arc::new(move |stage| {
            if stage == "release" {
                let _entered = entered.send(());
                if let Ok(paused) = paused.lock() {
                    let _wait = paused.recv();
                }
            }
        });
        runtime.file_publisher =
            crate::lease::FilePublisher::with_io_hook(directory.path().join("paused"), hook)?;
        runtime.active.insert(job.id, job.clone());
        runtime.active_cancels.insert(
            job.id,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(injected_file_preview(&job))?;
        let mut output = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let lease_id = loop {
            runtime.collect_results(&rx, &mut output)?;
            if let Some(id) = output_events(&output)?.iter().find_map(|e| match e {
                atlas_media_protocol::WorkerEvent::JobFinished {
                    result: atlas_media_protocol::MediaJobResult::Preview { lease, .. },
                    ..
                } => Some(lease.lease_id),
                _ => None,
            }) {
                break id;
            }
            if std::time::Instant::now() >= deadline {
                return Err("File publication did not complete".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        output.clear();
        runtime.handle_command(
            atlas_media_protocol::WorkerCommand::ReleaseLease { lease_id },
            &tx,
            &mut output,
        )?;
        observe_entered.recv_timeout(Duration::from_secs(2))?;
        runtime.handle_command(
            atlas_media_protocol::WorkerCommand::Ping { nonce: 43 },
            &tx,
            &mut output,
        )?;
        assert!(
            output_events(&output)?
                .iter()
                .any(|e| matches!(e, atlas_media_protocol::WorkerEvent::Pong { nonce: 43 }))
        );
        assert!(
            !output_events(&output)?
                .iter()
                .any(|e| matches!(e, atlas_media_protocol::WorkerEvent::LeaseReleased { .. }))
        );
        resume.send(())?;
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            runtime.collect_results(&rx, &mut output)?;
            if output_events(&output)?
                .iter()
                .any(|e| matches!(e, atlas_media_protocol::WorkerEvent::LeaseReleased { .. }))
            {
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err("File release did not complete".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            !directory
                .path()
                .join("paused")
                .join(format!("{lease_id}.rgba"))
                .exists()
        );
        Ok(())
    }
}
