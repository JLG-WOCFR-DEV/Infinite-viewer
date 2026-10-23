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
use crate::lease::{LeaseError, LeaseManager};
use crate::{MediaScheduler, hello_event};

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
    lease_manager: LeaseManager,
    scheduler: MediaScheduler,
    active: HashMap<Uuid, MediaJob>,
    active_cancels: HashMap<Uuid, Arc<AtomicBool>>,
    cancelled_active: HashSet<Uuid>,
    cancellation_notified: HashSet<Uuid>,
    health: WorkerHealth,
    started_at: Instant,
    heartbeat_sequence: u64,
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
            lease_manager: LeaseManager::new(lease_directory)?,
            scheduler: MediaScheduler::default(),
            active: HashMap::new(),
            active_cancels: HashMap::new(),
            cancelled_active: HashSet::new(),
            cancellation_notified: HashSet::new(),
            health: WorkerHealth::Starting,
            started_at: Instant::now(),
            heartbeat_sequence: 0,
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
                        self.handle_command(command, &mut writer)?;
                    }
                }
                Ok(Inbound::ProtocolError(code)) => {
                    Self::emit(&mut writer, &WorkerEvent::ProtocolError { code })?;
                }
                Ok(Inbound::EndOfInput) => {
                    shutting_down = true;
                    self.set_health(&mut writer, WorkerHealth::Stopping)?;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    shutting_down = true;
                }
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
                self.lease_manager.cleanup_all()?;
                break;
            }
        }
        Ok(())
    }

    fn handle_command<W: Write>(
        &mut self,
        command: WorkerCommand,
        writer: &mut W,
    ) -> Result<(), RuntimeError> {
        match command {
            WorkerCommand::Submit { job } => {
                let job_id = job.id;
                if self.scheduler.submit(job).is_err() {
                    Self::emit(
                        writer,
                        &WorkerEvent::JobFailed {
                            job_id,
                            retryable: true,
                            code: WorkerFailureCode::QueueFull,
                        },
                    )?;
                }
            }
            WorkerCommand::Cancel { job_id } => {
                self.scheduler.cancel(job_id);
                if let Some(cancel) = self.active_cancels.get(&job_id) {
                    cancel.store(true, Ordering::Relaxed);
                    self.cancelled_active.insert(job_id);
                }
                self.notify_cancelled(job_id, writer)?;
            }
            WorkerCommand::ReleaseLease { lease_id } => {
                let _released = self.lease_manager.release(lease_id)?;
                Self::emit(writer, &WorkerEvent::LeaseReleased { lease_id })?;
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

    fn start_queued_jobs<W: Write>(
        &mut self,
        result_tx: &Sender<ExecutionOutcome>,
        writer: &mut W,
    ) -> Result<(), RuntimeError> {
        while self.active.len() < self.max_parallel_decodes {
            let Some(job) = self.scheduler.pop_next() else {
                break;
            };
            let job_id = job.id;
            let asset_id = job.asset_id;
            let cancel = Arc::new(AtomicBool::new(false));
            self.active.insert(job_id, job.clone());
            self.active_cancels.insert(job_id, cancel.clone());
            Self::emit(writer, &WorkerEvent::JobStarted { job_id, asset_id })?;
            let thread_tx = result_tx.clone();
            thread::spawn(move || {
                let result = execute_job(&job, &cancel);
                let _send_result = thread_tx.send(ExecutionOutcome { job, result });
            });
        }
        self.update_busy_health(writer)
    }

    fn collect_results<W: Write>(
        &mut self,
        result_rx: &Receiver<ExecutionOutcome>,
        writer: &mut W,
    ) -> Result<(), RuntimeError> {
        while let Ok(outcome) = result_rx.try_recv() {
            let job_id = outcome.job.id;
            let asset_id = outcome.job.asset_id;
            self.active.remove(&job_id);
            self.active_cancels.remove(&job_id);

            if self.cancelled_active.remove(&job_id) || matches!(outcome.result, Err(CodecError::Cancelled)) {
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
                Ok(ExecutionPayload::Animation(animation)) => {
                    let lease = self.lease_manager.publish(&animation.rgba)?;
                    Self::emit(
                        writer,
                        &WorkerEvent::JobFinished {
                            job_id,
                            asset_id,
                            result: MediaJobResult::Animation {
                                metadata: animation.metadata,
                                animation: Box::new(animation.descriptor),
                                lease,
                            },
                        },
                    )?;
                }
                Ok(ExecutionPayload::Preview(preview)) => {
                    let started_us = atlas_media_protocol::lease_metrics::ticks_us();
                    let lease = self.lease_manager.publish(&preview.rgba)?;
                    if atlas_media_protocol::lease_metrics::enabled() {
                        Self::emit(
                            writer,
                            &WorkerEvent::LeaseMeasured {
                                job_id,
                                lease_id: lease.lease_id,
                                started_us,
                                optimized: !cfg!(debug_assertions),
                            },
                        )?;
                    }
                    Self::emit(
                        writer,
                        &WorkerEvent::JobFinished {
                            job_id,
                            asset_id,
                            result: MediaJobResult::Preview {
                                metadata: preview.metadata,
                                image: preview.descriptor,
                                lease,
                            },
                        },
                    )?;
                }
                Err(error) => {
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
        let next = if self.active.is_empty() {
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
                queued_jobs,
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
}
