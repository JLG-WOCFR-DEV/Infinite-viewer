use std::collections::{HashMap, VecDeque};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fs2::FileExt;

use atlas_media_protocol::{
    AnimationBufferDescriptor, BoundedLine, BufferLease, ImageBufferDescriptor, JobPriority, LeaseTransport,
    MAX_COMMAND_FRAME_BYTES, MAX_EVENT_FRAME_BYTES, MAX_PREVIEW_EDGE, MAX_STDERR_FRAME_BYTES, MediaJob,
    MediaJobKind, MediaJobResult, MediaSource, PROTOCOL_VERSION, WorkerCapabilities, WorkerCommand,
    WorkerEvent, WorkerHealth, WorkerProtocolErrorCode, read_bounded_line,
};
use atlas_native_file_id::{NativeFileIdProbe, probe_file, probe_path};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use uuid::Uuid;

use crate::app_paths::app_cache_directory;
use crate::library_commands::catalog_database_path;
use crate::preview_cache::PreviewSourceFingerprint;
use atlas_media_protocol::lease_broker::{FileReadTicket, HostLeaseBroker};
use atlas_media_protocol::lease_transport::{
    BinaryEndpoint, BudgetReservation, TransportBudget, TransportConfiguration,
};

const MEDIA_SOURCE_CHANGED: &str = "media source changed before image publication";
const EVENT_QUEUE_CAPACITY: usize = 2_048;
const DEFAULT_PARALLEL_DECODES: u16 = 4;
const WORKER_STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
const HEARTBEAT_DEGRADED_AFTER: Duration = Duration::from_secs(3);
const HEARTBEAT_RESTART_AFTER: Duration = Duration::from_secs(8);
const MAX_AUTOMATIC_RESTART_ATTEMPTS: u32 = 6;
const BASE_RESTART_DELAY_MS: u64 = 250;
const MAX_RESTART_DELAY_MS: u64 = 4_000;
const LEGACY_LEASE_RETENTION: Duration = Duration::from_hours(24);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SequencedWorkerEvent {
    pub sequence: u64,
    pub worker_generation: u64,
    pub event: WorkerEvent,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaWorkerStatus {
    pub available: bool,
    pub process_id: Option<u32>,
    pub health: WorkerHealth,
    pub protocol_version: Option<u32>,
    pub capabilities: Vec<String>,
    pub max_parallel_decodes: Option<u16>,
    pub queued_jobs: usize,
    pub active_jobs: usize,
    pub last_heartbeat_sequence: Option<u64>,
    pub last_heartbeat_uptime_ms: Option<u64>,
    pub last_heartbeat_received_at_ms: Option<i64>,
    pub worker_generation: u64,
    pub restart_count: u32,
    pub next_restart_delay_ms: Option<u64>,
    pub lease_session_id: Option<Uuid>,
    pub orphaned_lease_sessions_removed: u64,
}

#[cfg(feature = "e2e")]
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum E2eMediaJobOutcome {
    Finished,
    Failed {
        retryable: bool,
        code: atlas_media_protocol::WorkerFailureCode,
    },
}

impl MediaWorkerStatus {
    #[cfg(test)]
    const fn unavailable() -> Self {
        Self {
            available: false,
            process_id: None,
            health: WorkerHealth::Crashed,
            protocol_version: None,
            capabilities: Vec::new(),
            max_parallel_decodes: None,
            queued_jobs: 0,
            active_jobs: 0,
            last_heartbeat_sequence: None,
            last_heartbeat_uptime_ms: None,
            last_heartbeat_received_at_ms: None,
            worker_generation: 0,
            restart_count: 0,
            next_restart_delay_ms: None,
            lease_session_id: None,
            orphaned_lease_sessions_removed: 0,
        }
    }
}

#[derive(Debug)]
struct SharedWorkerState {
    status: MediaWorkerStatus,
    last_error: Option<String>,
    events: VecDeque<SequencedWorkerEvent>,
    next_event_sequence: u64,
    stopping: bool,
    last_heartbeat_received_at: Option<Instant>,
    heartbeat_degraded: bool,
    transport: std::sync::Weak<HostLeaseBroker>,
    #[cfg(feature = "e2e")]
    e2e_job_outcomes: VecDeque<(Uuid, E2eMediaJobOutcome)>,
}

impl SharedWorkerState {
    fn push_event(&mut self, worker_generation: u64, event: WorkerEvent) {
        if matches!(
            event,
            WorkerEvent::ClockSample { .. }
                | WorkerEvent::LeaseMeasured { .. }
                | WorkerEvent::LeaseRequested { .. }
                | WorkerEvent::LeaseAbandoned { .. }
                | WorkerEvent::TransportReady { .. }
        ) {
            return;
        }
        if worker_generation != self.status.worker_generation {
            return;
        }
        self.apply_event(&event);
        #[cfg(feature = "e2e")]
        self.record_e2e_job_outcome(&event);
        if self.events.len() >= EVENT_QUEUE_CAPACITY
            && let Some(evicted) = self.events.pop_front()
            && let WorkerEvent::JobFinished {
                result: MediaJobResult::Preview { lease, .. },
                ..
            } = evicted.event
            && let Some(transport) = self.transport.upgrade()
        {
            transport.release(lease.lease_id);
        }
        self.events.push_back(SequencedWorkerEvent {
            sequence: self.next_event_sequence,
            worker_generation,
            event,
        });
        self.next_event_sequence = self.next_event_sequence.wrapping_add(1);
    }

    #[cfg(feature = "e2e")]
    fn record_e2e_job_outcome(&mut self, event: &WorkerEvent) {
        let outcome = match event {
            WorkerEvent::JobFinished { job_id, .. } => (*job_id, E2eMediaJobOutcome::Finished),
            WorkerEvent::JobFailed {
                job_id,
                retryable,
                code,
            } => (
                *job_id,
                E2eMediaJobOutcome::Failed {
                    retryable: *retryable,
                    code: *code,
                },
            ),
            _ => return,
        };
        if self.e2e_job_outcomes.len() >= EVENT_QUEUE_CAPACITY {
            self.e2e_job_outcomes.pop_front();
        }
        self.e2e_job_outcomes.push_back(outcome);
    }

    fn apply_event(&mut self, event: &WorkerEvent) {
        match event {
            WorkerEvent::Hello { health, capabilities } => {
                self.status.available = false;
                self.status.health = if capabilities.protocol_version == PROTOCOL_VERSION {
                    *health
                } else {
                    WorkerHealth::Degraded
                };
                self.apply_capabilities(capabilities);
                self.record_heartbeat_received();
                self.heartbeat_degraded = false;
                if capabilities.protocol_version == PROTOCOL_VERSION {
                    self.last_error = None;
                } else {
                    self.last_error = Some(format!(
                        "media protocol mismatch: desktop={}, worker={}",
                        PROTOCOL_VERSION, capabilities.protocol_version
                    ));
                }
            }
            WorkerEvent::HealthChanged { health } => {
                if !self.heartbeat_degraded {
                    self.status.health = *health;
                }
            }
            WorkerEvent::Heartbeat {
                sequence,
                uptime_ms,
                queued_jobs,
                active_jobs,
            } => {
                self.status.queued_jobs = *queued_jobs;
                self.status.active_jobs = *active_jobs;
                self.status.last_heartbeat_sequence = Some(*sequence);
                self.status.last_heartbeat_uptime_ms = Some(*uptime_ms);
                self.record_heartbeat_received();
                if self.heartbeat_degraded {
                    self.heartbeat_degraded = false;
                    self.status.health = if *queued_jobs > 0 || *active_jobs > 0 {
                        WorkerHealth::Busy
                    } else {
                        WorkerHealth::Ready
                    };
                    if self
                        .last_error
                        .as_deref()
                        .is_some_and(|message| message.starts_with("media worker heartbeat"))
                    {
                        self.last_error = None;
                    }
                }
            }
            WorkerEvent::JobStarted { .. } => {
                self.status.active_jobs = self.status.active_jobs.saturating_add(1);
            }
            WorkerEvent::JobFinished { .. }
            | WorkerEvent::JobCancelled { .. }
            | WorkerEvent::JobFailed { .. } => {
                self.status.active_jobs = self.status.active_jobs.saturating_sub(1);
            }
            WorkerEvent::ProtocolError { code } => {
                self.last_error = Some(format!("media worker protocol error: {code:?}"));
                self.status.health = WorkerHealth::Degraded;
            }
            WorkerEvent::LeaseReleased { .. }
            | WorkerEvent::Pong { .. }
            | WorkerEvent::ClockSample { .. }
            | WorkerEvent::LeaseMeasured { .. }
            | WorkerEvent::LeaseRequested { .. }
            | WorkerEvent::LeaseAbandoned { .. }
            | WorkerEvent::TransportReady { .. } => {}
        }
    }

    fn record_heartbeat_received(&mut self) {
        self.last_heartbeat_received_at = Some(Instant::now());
        self.status.last_heartbeat_received_at_ms = now_epoch_ms();
    }

    fn apply_capabilities(&mut self, capabilities: &WorkerCapabilities) {
        self.status.protocol_version = Some(capabilities.protocol_version);
        self.status.capabilities.clone_from(&capabilities.capabilities);
        self.status.max_parallel_decodes = Some(capabilities.max_parallel_decodes);
    }

    fn prepare_generation(
        &mut self,
        worker_generation: u64,
        restart_count: u32,
        session: &LeaseSession,
        health: WorkerHealth,
    ) {
        self.status.available = false;
        self.status.process_id = None;
        self.status.health = health;
        self.status.protocol_version = None;
        self.status.capabilities.clear();
        self.status.max_parallel_decodes = None;
        self.status.queued_jobs = 0;
        self.status.active_jobs = 0;
        self.status.last_heartbeat_sequence = None;
        self.status.last_heartbeat_uptime_ms = None;
        self.status.last_heartbeat_received_at_ms = None;
        self.status.worker_generation = worker_generation;
        self.status.restart_count = restart_count;
        self.status.next_restart_delay_ms = None;
        self.status.lease_session_id = Some(session.id);
        self.last_error = None;
        self.events.clear();
        self.stopping = false;
        self.last_heartbeat_received_at = None;
        self.heartbeat_degraded = false;
        self.push_event(worker_generation, WorkerEvent::HealthChanged { health });
    }

    fn mark_heartbeat_degraded(&mut self, elapsed: Duration) {
        if self.heartbeat_degraded {
            return;
        }
        self.heartbeat_degraded = true;
        self.status.health = WorkerHealth::Degraded;
        self.last_error = Some(format!(
            "media worker heartbeat is stale ({:.1}s)",
            elapsed.as_secs_f64()
        ));
    }

    fn mark_process_exit(&mut self, worker_generation: u64, message: String) {
        if worker_generation != self.status.worker_generation {
            return;
        }
        self.status.available = false;
        self.status.process_id = None;
        self.status.health = if self.stopping {
            WorkerHealth::Stopping
        } else {
            WorkerHealth::Crashed
        };
        self.status.queued_jobs = 0;
        self.status.active_jobs = 0;
        self.last_error = Some(message);
        self.last_heartbeat_received_at = None;
        self.heartbeat_degraded = false;
    }
}

#[derive(Debug)]
struct LeaseSession {
    id: Uuid,
    directory: PathBuf,
    lock_file: Option<File>,
    cleanup_requested: AtomicBool,
}

impl LeaseSession {
    fn cleanup(&mut self) -> Result<(), String> {
        if let Some(lock) = self.lock_file.take() {
            let _unlock = FileExt::unlock(&lock);
            drop(lock);
        }
        match fs::remove_dir_all(&self.directory) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("failed to remove media lease session: {error}")),
        }
    }
}

impl Drop for LeaseSession {
    fn drop(&mut self) {
        if self.cleanup_requested.load(AtomicOrdering::Acquire) {
            let _cleanup = self.cleanup();
        }
    }
}

type WorkerInput = Arc<Mutex<BufWriter<ChildStdin>>>;

struct WorkerProcess {
    child: Child,
    stdin: WorkerInput,
    transport: Option<Arc<HostLeaseBroker>>,
    generation: u64,
    launched_at: Instant,
    last_clock_probe: Instant,
    session: Arc<LeaseSession>,
}

fn send_clock_probes_if_due(process: &mut WorkerProcess) {
    if atlas_media_protocol::lease_metrics::enabled()
        && process.last_clock_probe.elapsed() >= Duration::from_millis(250)
    {
        process.last_clock_probe = Instant::now();
        for _ in 0..4 {
            let nonce = atlas_media_protocol::lease_metrics::ticks_us();
            atlas_media_protocol::lease_metrics::probe_started(process.generation, nonce);
            let _probe = write_worker_command(&process.stdin, &WorkerCommand::MeasureClock { nonce });
        }
    }
}

pub struct MediaWorkerSupervisor {
    process: Option<WorkerProcess>,
    shared: Arc<Mutex<SharedWorkerState>>,
    lease_root: PathBuf,
    generation: u64,
    restart_attempt: u32,
    restart_count: u32,
    next_restart_at: Option<Instant>,
    transport_budget: TransportBudget,
}

fn take_after_reaping<T>(
    process: &mut Option<T>,
    reap: impl FnOnce(&mut T) -> Result<(), String>,
) -> Result<Option<T>, String> {
    if let Some(process) = process.as_mut() {
        reap(process)?;
    }
    Ok(process.take())
}

impl MediaWorkerSupervisor {
    fn start(app_handle: &AppHandle) -> Self {
        let lease_root = resolve_lease_directory(app_handle);
        let _create_result = fs::create_dir_all(&lease_root);
        let (orphaned_lease_sessions_removed, cleanup_error) =
            match prune_orphaned_lease_sessions(&lease_root) {
                Ok(removed) => (removed, None),
                Err(error) => (0, Some(error)),
            };
        let initial_status = MediaWorkerStatus {
            available: false,
            process_id: None,
            health: WorkerHealth::Starting,
            protocol_version: None,
            capabilities: Vec::new(),
            max_parallel_decodes: None,
            queued_jobs: 0,
            active_jobs: 0,
            last_heartbeat_sequence: None,
            last_heartbeat_uptime_ms: None,
            last_heartbeat_received_at_ms: None,
            worker_generation: 0,
            restart_count: 0,
            next_restart_delay_ms: None,
            lease_session_id: None,
            orphaned_lease_sessions_removed,
        };
        let shared = Arc::new(Mutex::new(SharedWorkerState {
            status: initial_status,
            last_error: cleanup_error,
            events: VecDeque::new(),
            next_event_sequence: 0,
            stopping: false,
            last_heartbeat_received_at: None,
            heartbeat_degraded: false,
            transport: std::sync::Weak::new(),
            #[cfg(feature = "e2e")]
            e2e_job_outcomes: VecDeque::new(),
        }));
        let mut supervisor = Self {
            process: None,
            shared,
            lease_root,
            generation: 0,
            restart_attempt: 0,
            restart_count: 0,
            next_restart_at: None,
            transport_budget: TransportBudget::default(),
        };
        if let Err(error) = supervisor.launch_process(false) {
            supervisor.schedule_restart(error);
        }
        supervisor
    }

    fn launch_process(&mut self, restarting: bool) -> Result<(), String> {
        if self.process.is_some() {
            return Err("previous media process has not been reaped".to_owned());
        }
        let next_generation = self.generation.wrapping_add(1).max(1);
        let session = create_lease_session(&self.lease_root, next_generation)?;
        if restarting {
            self.restart_count = self.restart_count.saturating_add(1);
        }
        let health = if restarting {
            WorkerHealth::Restarting
        } else {
            WorkerHealth::Starting
        };
        {
            let mut shared = self
                .shared
                .lock()
                .map_err(|_| "media worker state lock is poisoned".to_owned())?;
            shared.prepare_generation(next_generation, self.restart_count, &session, health);
        }

        match spawn_worker_process(
            &session,
            Arc::clone(&self.shared),
            next_generation,
            self.transport_budget.clone(),
        ) {
            Ok((child, stdin, transport)) => {
                self.generation = next_generation;
                self.next_restart_at = None;
                self.process = Some(WorkerProcess {
                    child,
                    stdin,
                    transport: Some(transport),
                    generation: next_generation,
                    launched_at: Instant::now(),
                    last_clock_probe: Instant::now(),
                    session,
                });
                Ok(())
            }
            Err(error) => {
                let cleanup_result = cleanup_lease_session(session);
                if let Err(cleanup_error) = cleanup_result {
                    return Err(format!("{error}; {cleanup_error}"));
                }
                Err(error)
            }
        }
    }

    fn send(&mut self, command: &WorkerCommand) -> Result<(), String> {
        self.send_generation(command).map(|_| ())
    }

    fn send_generation(&mut self, command: &WorkerCommand) -> Result<u64, String> {
        self.refresh_process_state()?;
        let submitted_generation = self
            .process
            .as_ref()
            .ok_or("media worker process is unavailable")?
            .generation;
        let write_result = {
            let process = self
                .process
                .as_mut()
                .ok_or_else(|| "media worker process is unavailable".to_owned())?;
            if let WorkerCommand::Submit { job } = command {
                let transport = process
                    .transport
                    .as_ref()
                    .ok_or("media transport is unavailable")?;
                if transport.selected().is_none() {
                    return Err("media transport is not ready".to_owned());
                }
                transport
                    .register(job)
                    .map_err(|_| "media reservation registry is full")?;
            }
            write_worker_command(&process.stdin, command)
        };
        if let Err(error) = write_result {
            self.handle_process_failure(format!("media worker stdin failed: {error}"), true);
            return Err(error);
        }
        Ok(submitted_generation)
    }

    fn status(&mut self) -> Result<MediaWorkerStatus, String> {
        self.refresh_process_state()?;
        self.update_restart_delay_status();
        self.shared
            .lock()
            .map(|state| state.status.clone())
            .map_err(|_| "media worker state lock is poisoned".to_owned())
    }

    fn drain_events(&mut self, max_events: usize) -> Result<Vec<SequencedWorkerEvent>, String> {
        self.refresh_process_state()?;
        self.update_restart_delay_status();
        let mut shared = self
            .shared
            .lock()
            .map_err(|_| "media worker state lock is poisoned".to_owned())?;
        let count = max_events.clamp(1, EVENT_QUEUE_CAPACITY);
        let drain_count = shared.events.len().min(count);
        Ok(shared.events.drain(..drain_count).collect())
    }

    fn restart(&mut self) -> Result<MediaWorkerStatus, String> {
        self.restart_attempt = 0;
        self.next_restart_at = None;
        self.stop_current_process()?;
        if let Err(error) = self.launch_process(true) {
            self.schedule_restart(error);
        }
        self.status()
    }

    fn refresh_process_state(&mut self) -> Result<(), String> {
        let mut failure = None;
        if let Some(process) = self.process.as_mut() {
            send_clock_probes_if_due(process);
            if process
                .transport
                .as_ref()
                .is_some_and(|transport| transport.failed())
            {
                failure = Some(("media binary channel was invalidated".to_owned(), true));
            }
            if let Some(status) = process.child.try_wait().map_err(|error| error.to_string())? {
                failure = Some((format!("media worker exited with status {status}"), false));
            } else {
                let (available, protocol_version, last_heartbeat) = self
                    .shared
                    .lock()
                    .map(|shared| {
                        (
                            shared.status.available,
                            shared.status.protocol_version,
                            shared.last_heartbeat_received_at,
                        )
                    })
                    .map_err(|_| "media worker state lock is poisoned".to_owned())?;
                if !available
                    && protocol_version.is_none_or(|version| version == PROTOCOL_VERSION)
                    && process.launched_at.elapsed() >= WORKER_STARTUP_TIMEOUT
                {
                    failure = Some((
                        "media worker did not complete its protocol handshake".to_owned(),
                        true,
                    ));
                } else if protocol_version.is_some()
                    && let Some(last_heartbeat) = last_heartbeat
                {
                    let elapsed = last_heartbeat.elapsed();
                    if elapsed >= HEARTBEAT_RESTART_AFTER {
                        failure = Some((
                            format!(
                                "media worker heartbeat timed out after {:.1}s",
                                elapsed.as_secs_f64()
                            ),
                            true,
                        ));
                    } else if elapsed >= HEARTBEAT_DEGRADED_AFTER
                        && let Ok(mut shared) = self.shared.lock()
                    {
                        shared.mark_heartbeat_degraded(elapsed);
                    }
                }
            }
        }

        if let Some((message, terminate)) = failure {
            self.handle_process_failure(message, terminate);
        }
        self.maybe_restart();
        self.reset_backoff_if_ready();
        Ok(())
    }

    fn handle_process_failure(&mut self, message: String, _terminate: bool) {
        let generation = self
            .process
            .as_ref()
            .map_or(self.generation, |process| process.generation);
        if let Some(process) = self.process.as_mut() {
            if let Some(transport) = &process.transport {
                transport.close();
            }
            if let Err(error) = terminate_worker_process_checked(process) {
                self.next_restart_at = None;
                if let Ok(mut shared) = self.shared.lock() {
                    shared.mark_process_exit(generation, format!("{message}; {error}"));
                }
                return; // Keep process, session and worker reservations for a later reaping attempt.
            }
        }
        let mut failure_message = message;
        if let Some(process) = self.process.take()
            && let Err(error) = cleanup_lease_session(process.session)
        {
            failure_message = format!("{failure_message}; {error}");
        }
        if let Ok(mut shared) = self.shared.lock() {
            shared.mark_process_exit(generation, failure_message.clone());
        }
        self.schedule_restart(failure_message);
    }

    fn schedule_restart(&mut self, message: String) {
        let stopping = self.shared.lock().map_or(true, |shared| shared.stopping);
        if stopping {
            return;
        }
        if self.restart_attempt >= MAX_AUTOMATIC_RESTART_ATTEMPTS {
            self.next_restart_at = None;
            if let Ok(mut shared) = self.shared.lock() {
                shared.status.health = WorkerHealth::Crashed;
                shared.status.next_restart_delay_ms = None;
                shared.last_error = Some(format!(
                    "{message}; automatic restart limit reached ({MAX_AUTOMATIC_RESTART_ATTEMPTS})"
                ));
            }
            return;
        }
        self.restart_attempt = self.restart_attempt.saturating_add(1);
        let delay = restart_delay(self.restart_attempt);
        self.next_restart_at = Some(Instant::now() + delay);
        if let Ok(mut shared) = self.shared.lock() {
            shared.status.available = false;
            shared.status.health = WorkerHealth::Restarting;
            shared.status.next_restart_delay_ms = Some(duration_millis(delay));
            shared.last_error = Some(message);
        }
    }

    fn maybe_restart(&mut self) {
        if self.process.is_some() {
            return;
        }
        let Some(deadline) = self.next_restart_at else {
            return;
        };
        if Instant::now() < deadline {
            return;
        }
        self.next_restart_at = None;
        if let Err(error) = self.launch_process(true) {
            self.schedule_restart(error);
        }
    }

    fn reset_backoff_if_ready(&mut self) {
        let ready = self.shared.lock().is_ok_and(|shared| shared.status.available);
        if ready {
            self.restart_attempt = 0;
            self.next_restart_at = None;
            if let Ok(mut shared) = self.shared.lock() {
                shared.status.next_restart_delay_ms = None;
            }
        }
    }

    fn update_restart_delay_status(&self) {
        let delay = self
            .next_restart_at
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
            .map(duration_millis);
        if let Ok(mut shared) = self.shared.lock() {
            shared.status.next_restart_delay_ms = delay;
            shared.status.restart_count = self.restart_count;
        }
    }

    fn stop_current_process(&mut self) -> Result<(), String> {
        if let Some(process) = take_after_reaping(&mut self.process, terminate_worker_process_checked)? {
            cleanup_lease_session(process.session)?;
        }
        Ok(())
    }
}

impl Drop for MediaWorkerSupervisor {
    fn drop(&mut self) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.stopping = true;
            shared.status.health = WorkerHealth::Stopping;
            shared.status.next_restart_delay_ms = None;
        }
        self.next_restart_at = None;
        if self.stop_current_process().is_err()
            && let Some(mut process) = self.process.take()
        {
            // Preserve all ownership if the OS has not acknowledged death, including during Drop.
            thread::spawn(move || {
                loop {
                    if terminate_worker_process_checked(&mut process).is_ok() {
                        let _cleanup = cleanup_lease_session(process.session);
                        break;
                    }
                    thread::sleep(Duration::from_secs(1));
                }
            });
        }
    }
}

pub struct MediaWorkerState {
    app_handle: AppHandle,
    supervisor: Mutex<MediaWorkerSupervisor>,
    capabilities: Mutex<MediaCapabilityRegistry>,
    source_resolver: Result<Arc<MediaSourceResolver>, String>,
    session_sources: Arc<Mutex<HashMap<Uuid, ResolvedPreviewSource>>>,
    diagnostic_events: Mutex<VecDeque<SequencedWorkerEvent>>,
    dispatch_loop_started: AtomicBool,
    image_requests: Mutex<NativeImageRequests>,
}

#[derive(Default)]
struct MediaCapabilityRegistry {
    leases: HashMap<Uuid, RegisteredLease>,
    pending_previews: HashMap<Uuid, PendingPreviewSource>,
    lease_owners: HashMap<Uuid, u64>,
}

type NativeImageRequests = HashMap<Uuid, tokio::sync::oneshot::Sender<Result<NativeDecodedMedia, String>>>;

pub enum NativeDecodedMedia {
    Image(NativeDecodedImage),
    Animation {
        asset_id: Uuid,
        animation: AnimationBufferDescriptor,
        lease: BufferLease,
    },
    Still,
}
impl NativeDecodedMedia {
    const fn lease_id(&self) -> Option<Uuid> {
        match self {
            Self::Image(image) => Some(image.lease.lease_id),
            Self::Animation { lease, .. } => Some(lease.lease_id),
            Self::Still => None,
        }
    }
}

pub struct NativeDecodedImage {
    pub asset_id: Uuid,
    pub image: ImageBufferDescriptor,
    pub lease: BufferLease,
}

pub struct MediaSourceResolver {
    config: CatalogStoreConfig,
    catalog: Mutex<Option<CatalogStore>>,
    #[cfg(test)]
    open_attempts: AtomicUsize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedPreviewSource {
    source: MediaSource,
    fingerprint: PreviewSourceFingerprint,
}

#[derive(Clone)]
struct PreviewSourceLookup {
    resolver: Result<Arc<MediaSourceResolver>, String>,
    session_sources: Arc<Mutex<HashMap<Uuid, ResolvedPreviewSource>>>,
}

impl PreviewSourceLookup {
    fn resolve(&self, asset_id: Uuid, location_key: Uuid) -> Result<ResolvedPreviewSource, String> {
        {
            let sessions = self
                .session_sources
                .lock()
                .map_err(|_| "media session source lock is poisoned".to_owned())?;
            if let Some(source) = sessions.get(&location_key) {
                return Ok(source.clone());
            }
        }
        self.resolver
            .as_ref()
            .map(Arc::clone)
            .map_err(Clone::clone)?
            .source_from_location(asset_id, location_key)
    }
}

/// Where a finished preview is delivered. Viewport is the historical default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PreviewDestination {
    #[default]
    Viewport,
    /// Persist a search thumbnail and leave the viewport and Photo session unchanged.
    Thumbnail,
    /// Full image held for a native clipboard/export consumer, never a viewport upload.
    NativeImage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubmittedMedia {
    Bounded(u16),
    FullImage,
    Animation,
    Metadata,
}

impl SubmittedMedia {
    fn from_kind(kind: &MediaJobKind) -> Result<Self, String> {
        atlas_media_protocol::lease_broker::validate_preview_kind(kind)
            .map_err(|_| "invalid bounded preview request")?;
        Ok(atlas_media_protocol::lease_broker::preview_edge(kind).map_or(
            match kind {
                MediaJobKind::DecodeImage | MediaJobKind::DecodeEditedImage { .. } => Self::FullImage,
                MediaJobKind::DecodeAnimation { .. } => Self::Animation,
                _ => Self::Metadata,
            },
            Self::Bounded,
        ))
    }
}

#[derive(Debug, Clone)]
struct PendingPreviewSource {
    allocation: SubmittedMedia,
    asset_id: Uuid,
    worker_generation: u64,
    fingerprint: PreviewSourceFingerprint,
    lod: u16,
    geometry_revision: u64,
    destination: PreviewDestination,
    /// The viewport dispatch loop drains every worker event. A preview held for
    /// the stale-source check must stay registered until that check reads it.
    retain_for_e2e_verification: bool,
}

impl MediaSourceResolver {
    const fn new(database_path: PathBuf) -> Self {
        Self {
            config: CatalogStoreConfig::local_default(database_path),
            catalog: Mutex::new(None),
            #[cfg(test)]
            open_attempts: AtomicUsize::new(0),
        }
    }

    fn source_from_location(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
    ) -> Result<ResolvedPreviewSource, String> {
        let mut cached = self
            .catalog
            .lock()
            .map_err(|_| "media source catalogue lock is poisoned".to_owned())?;
        if cached.is_none() {
            #[cfg(test)]
            self.open_attempts.fetch_add(1, Ordering::Relaxed);
            *cached = Some(
                CatalogStore::open(&self.config)
                    .map_err(|_| "media source catalogue is unavailable".to_owned())?,
            );
        }
        let resolved = cached
            .as_ref()
            .ok_or_else(|| "media source catalogue is unavailable".to_owned())?
            .resolve_native_location(asset_id, location_key)
            .map_err(|_| "media source capability is unavailable".to_owned())?;
        drop(cached);
        let expected_file_id = resolved
            .expected_file_id_key
            .as_ref()
            .ok_or_else(|| "media source native identity is unavailable".to_owned())?;
        let source = MediaSource::from_absolute_path(
            &resolved.path,
            Some(expected_file_id),
            Some(resolved.expected_byte_size),
            Some(resolved.expected_modified_at_ms),
        )
        .map_err(|_| "media source path is invalid".to_owned())?;
        Ok(ResolvedPreviewSource {
            source,
            fingerprint: PreviewSourceFingerprint {
                location_key,
                file_id_key: expected_file_id.clone(),
                byte_size: resolved.expected_byte_size,
                modified_at_ms: resolved.expected_modified_at_ms,
            },
        })
    }

    #[cfg(test)]
    fn validate_source(&self, asset_id: Uuid, expected: &PreviewSourceFingerprint) -> Result<(), String> {
        let current = self.source_from_location(asset_id, expected.location_key)?;
        if current.fingerprint != *expected {
            return Err(MEDIA_SOURCE_CHANGED.to_owned());
        }
        validate_current_media_source(&current.source, expected)
    }

    pub(crate) fn validate_location(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
    ) -> Result<PreviewSourceFingerprint, String> {
        let resolved = self.source_from_location(asset_id, location_key)?;
        validate_current_media_source(&resolved.source, &resolved.fingerprint)?;
        Ok(resolved.fingerprint)
    }

    #[cfg(test)]
    fn open_attempts(&self) -> usize {
        self.open_attempts.load(Ordering::Relaxed)
    }
}

fn validate_current_media_source(
    source: &MediaSource,
    expected: &PreviewSourceFingerprint,
) -> Result<(), String> {
    let path = source
        .native_path()
        .to_path_buf()
        .map_err(|_| "media source path is invalid".to_owned())?;
    let file = open_media_source_without_following_final_link(&path)
        .map_err(|_| "media source is unavailable".to_owned())?;
    let metadata = file
        .metadata()
        .map_err(|_| "media source metadata is unavailable".to_owned())?;
    if !metadata.file_type().is_file()
        || metadata.len() != expected.byte_size
        || metadata.modified().ok().and_then(system_time_to_epoch_ms) != Some(expected.modified_at_ms)
    {
        return Err(MEDIA_SOURCE_CHANGED.to_owned());
    }
    match probe_file(&file).map_err(|_| "media source native identity is unavailable".to_owned())? {
        NativeFileIdProbe::Supported(file_id) if file_id == expected.file_id_key => Ok(()),
        NativeFileIdProbe::Supported(_) => Err(MEDIA_SOURCE_CHANGED.to_owned()),
        NativeFileIdProbe::Unsupported(_) => Err("media source native identity is unavailable".to_owned()),
    }
}

#[cfg(unix)]
fn open_media_source_without_following_final_link(path: &Path) -> Result<File, std::io::Error> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(windows)]
fn open_media_source_without_following_final_link(path: &Path) -> Result<File, std::io::Error> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(any(unix, windows)))]
fn open_media_source_without_following_final_link(path: &Path) -> Result<File, std::io::Error> {
    OpenOptions::new().read(true).open(path)
}

#[derive(Debug, Clone)]
struct RegisteredLease {
    allocation: SubmittedMedia,
    asset_id: Uuid,
    /// Kept so the E2E command can find a preview after the dispatcher has consumed its event.
    #[cfg(any(test, feature = "e2e"))]
    job_id: Uuid,
    worker_generation: u64,
    lease: BufferLease,
    max_byte_len: u64,
    content_hash: String,
    source: PreviewSourceFingerprint,
    lod: u16,
    geometry_revision: u64,
    destination: PreviewDestination,
    #[cfg(any(test, feature = "e2e"))]
    image_height: u32,
    #[cfg(any(test, feature = "e2e"))]
    image_stride_bytes: u32,
    retain_for_e2e_verification: bool,
}

#[cfg(any(test, feature = "e2e"))]
struct RetainedE2ePreview {
    image_height: u32,
    image_stride_bytes: u32,
    lease: BufferLease,
}

#[cfg(test)]
fn viewport_visible_lease(registry: &MediaCapabilityRegistry, lease_id: Uuid) -> Option<&RegisteredLease> {
    registry.leases.get(&lease_id).filter(|registered| {
        !registered.retain_for_e2e_verification && registered.destination == PreviewDestination::Viewport
    })
}

#[cfg(any(test, feature = "e2e"))]
fn retained_e2e_preview(registry: &MediaCapabilityRegistry, job_id: Uuid) -> Option<RetainedE2ePreview> {
    registry
        .leases
        .values()
        .find(|registered| registered.job_id == job_id && registered.retain_for_e2e_verification)
        .map(|registered| RetainedE2ePreview {
            image_height: registered.image_height,
            image_stride_bytes: registered.image_stride_bytes,
            lease: registered.lease.clone(),
        })
}

pub struct VerifiedLeasePayload {
    pub bytes: VerifiedLeaseBytes,
    pub source: PreviewSourceFingerprint,
}

/// Pixels and their reservation move as one object, including into detached blocking tasks.
pub struct VerifiedLeaseBytes {
    bytes: Vec<u8>,
    binary_guard: Option<BudgetReservation>,
    file_ticket: Option<FileReadTicket>,
    _session: Option<Arc<LeaseSession>>,
}

impl std::ops::Deref for VerifiedLeaseBytes {
    type Target = Vec<u8>;
    fn deref(&self) -> &Self::Target {
        &self.bytes
    }
}

impl From<Vec<u8>> for VerifiedLeaseBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            binary_guard: None,
            file_ticket: None,
            _session: None,
        }
    }
}

impl VerifiedLeaseBytes {
    pub fn into_unreserved(self) -> Result<Vec<u8>, String> {
        if self.binary_guard.is_some() || self.file_ticket.as_ref().is_some_and(FileReadTicket::is_bounded) {
            return Err("cannot detach pixels from an active preview reservation".to_owned());
        }
        Ok(self.bytes)
    }
}

/// Claim the single dispatcher. The caller starts the loop only when this returns true.
fn claim_dispatch_loop(started: &AtomicBool) -> bool {
    !started.swap(true, AtomicOrdering::AcqRel)
}

impl MediaWorkerState {
    /// Blocking shutdown after accepted native-image consumers and cache publications drain.
    pub fn stop_after_drain(&self) -> Result<(), String> {
        let mut supervisor = self
            .supervisor
            .lock()
            .map_err(|_| "media supervisor unavailable")?;
        if !self
            .image_requests
            .lock()
            .map_err(|_| "native image requests unavailable")?
            .is_empty()
        {
            return Err("native image consumers have not drained".into());
        }
        {
            let mut shared = supervisor.shared.lock().map_err(|_| "media state unavailable")?;
            shared.stopping = true;
            shared.status.available = false;
            shared.status.health = WorkerHealth::Stopping;
            shared.status.next_restart_delay_ms = None;
        }
        supervisor.next_restart_at = None;
        // Keep the child owned if termination/reaping fails. A retry cannot launch a duplicate.
        if let Some(process) = supervisor.process.as_mut() {
            terminate_worker_process_checked(process)?;
        }
        let process = supervisor.process.take();
        let mut capabilities = self
            .capabilities
            .lock()
            .map_err(|_| "media capabilities unavailable")?;
        capabilities.leases.clear();
        capabilities.pending_previews.clear();
        drop(capabilities);
        drop(supervisor);
        if let Some(process) = process {
            cleanup_lease_session(process.session)?;
        }
        Ok(())
    }

    pub fn restore_after_failed_close(&self) -> Result<(), String> {
        let mut supervisor = self
            .supervisor
            .lock()
            .map_err(|_| "media supervisor unavailable")?;
        supervisor
            .shared
            .lock()
            .map_err(|_| "media state unavailable")?
            .stopping = false;
        if supervisor.process.is_none() {
            supervisor.restart_attempt = 0;
            if let Err(error) = supervisor.launch_process(true) {
                supervisor.schedule_restart(error);
                drop(supervisor);
                return Err("media process recovery failed".into());
            }
        }
        drop(supervisor);
        Ok(())
    }

    pub fn start(app_handle: &AppHandle) -> Self {
        Self {
            app_handle: app_handle.clone(),
            supervisor: Mutex::new(MediaWorkerSupervisor::start(app_handle)),
            capabilities: Mutex::new(MediaCapabilityRegistry::default()),
            source_resolver: catalog_database_path(app_handle)
                .map(MediaSourceResolver::new)
                .map(Arc::new),
            session_sources: Arc::new(Mutex::new(HashMap::new())),
            diagnostic_events: Mutex::new(VecDeque::new()),
            dispatch_loop_started: AtomicBool::new(false),
            image_requests: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn source_resolver(&self) -> Result<Arc<MediaSourceResolver>, String> {
        self.source_resolver
            .as_ref()
            .map(Arc::clone)
            .map_err(Clone::clone)
    }

    pub fn claim_dispatch_loop(&self) -> bool {
        claim_dispatch_loop(&self.dispatch_loop_started)
    }

    pub fn register_session_source(
        &self,
        location_key: Uuid,
        path: &Path,
    ) -> Result<PreviewSourceFingerprint, String> {
        let metadata = std::fs::metadata(path).map_err(|_| "media source is unavailable".to_owned())?;
        if !metadata.file_type().is_file() {
            return Err("media source is unavailable".to_owned());
        }
        let modified_at_ms = metadata
            .modified()
            .ok()
            .and_then(system_time_to_epoch_ms)
            .ok_or_else(|| "media source metadata is unavailable".to_owned())?;
        let NativeFileIdProbe::Supported(file_id) =
            probe_path(path).map_err(|_| "media source native identity is unavailable".to_owned())?
        else {
            return Err("media source native identity is unavailable".to_owned());
        };
        let source =
            MediaSource::from_absolute_path(path, Some(&file_id), Some(metadata.len()), Some(modified_at_ms))
                .map_err(|_| "media source path is invalid".to_owned())?;
        let resolved = ResolvedPreviewSource {
            source,
            fingerprint: PreviewSourceFingerprint {
                location_key,
                file_id_key: file_id,
                byte_size: metadata.len(),
                modified_at_ms,
            },
        };
        let fingerprint = resolved.fingerprint.clone();
        self.session_sources
            .lock()
            .map_err(|_| "media session source lock is poisoned".to_owned())?
            .insert(location_key, resolved);
        Ok(fingerprint)
    }

    pub fn clear_session_sources(&self) -> Result<(), String> {
        self.session_sources
            .lock()
            .map_err(|_| "media session source lock is poisoned".to_owned())?
            .clear();
        Ok(())
    }

    fn resolve_preview_source(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
    ) -> Result<ResolvedPreviewSource, String> {
        self.preview_lookup().resolve(asset_id, location_key)
    }

    fn preview_lookup(&self) -> PreviewSourceLookup {
        PreviewSourceLookup {
            resolver: self.source_resolver.clone(),
            session_sources: Arc::clone(&self.session_sources),
        }
    }

    pub fn source_path(&self, asset_id: Uuid, location_key: Uuid) -> Result<PathBuf, String> {
        let resolved = self.preview_lookup().resolve(asset_id, location_key)?;
        validate_current_media_source(&resolved.source, &resolved.fingerprint)?;
        resolved
            .source
            .native_path()
            .to_path_buf()
            .map_err(|_| "media source path is invalid".to_owned())
    }

    pub fn drain_worker_into_diagnostics(
        &self,
        max_events: usize,
    ) -> Result<Vec<SequencedWorkerEvent>, String> {
        let mut events = self
            .supervisor
            .lock()
            .map_err(|_| "media worker supervisor lock is poisoned".to_owned())?
            .drain_events(max_events)?;
        self.register_and_redact_leases(&mut events)?;
        self.deliver_native_images(&mut events)?;
        let mut diagnostics = self
            .diagnostic_events
            .lock()
            .map_err(|_| "media diagnostic event lock is poisoned".to_owned())?;
        for event in &events {
            if diagnostics.len() >= EVENT_QUEUE_CAPACITY {
                diagnostics.pop_front();
            }
            diagnostics.push_back(event.clone());
        }
        drop(diagnostics);
        Ok(events)
    }

    pub fn take_diagnostic_events(&self, max_events: usize) -> Result<Vec<SequencedWorkerEvent>, String> {
        let mut diagnostics = self
            .diagnostic_events
            .lock()
            .map_err(|_| "media diagnostic event lock is poisoned".to_owned())?;
        let count = max_events.clamp(1, EVENT_QUEUE_CAPACITY).min(diagnostics.len());
        Ok(diagnostics.drain(..count).collect())
    }

    pub fn dispatched_preview_from_event(
        &self,
        event: &SequencedWorkerEvent,
    ) -> Option<(
        Uuid,
        Uuid,
        u16,
        u64,
        ImageBufferDescriptor,
        BufferLease,
        u32,
        u32,
        PreviewDestination,
    )> {
        let WorkerEvent::JobFinished {
            asset_id,
            result:
                MediaJobResult::Preview {
                    metadata,
                    image,
                    lease,
                    ..
                },
            ..
        } = &event.event
        else {
            return None;
        };
        let capabilities = self.capabilities.lock().ok()?;
        let registered = capabilities.leases.get(&lease.lease_id)?;
        if registered.retain_for_e2e_verification {
            return None;
        }
        let location_key = registered.source.location_key;
        let lod = registered.lod;
        let geometry_revision = registered.geometry_revision;
        let destination = registered.destination;
        drop(capabilities);
        Some((
            *asset_id,
            location_key,
            lod,
            geometry_revision,
            image.clone(),
            lease.clone(),
            metadata.display_width,
            metadata.display_height,
            destination,
        ))
    }

    /// Destination of a finished preview that the dispatcher may still deliver.
    /// Held end-to-end fixtures stay out of both deliveries.
    pub fn preview_destination(&self, event: &SequencedWorkerEvent) -> Option<PreviewDestination> {
        let WorkerEvent::JobFinished {
            result: MediaJobResult::Preview { lease, .. } | MediaJobResult::Animation { lease, .. },
            ..
        } = &event.event
        else {
            return None;
        };
        let capabilities = self.capabilities.lock().ok()?;
        let destination = capabilities.leases.get(&lease.lease_id).and_then(|registered| {
            (!registered.retain_for_e2e_verification).then_some(registered.destination)
        });
        drop(capabilities);
        destination
    }

    /// Requests a complete image from the separate media process. Only the native caller
    /// receives its file lease; the `WebView` diagnostic stream does not see this operation.
    pub async fn request_native_media(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
        kind: MediaJobKind,
    ) -> Result<NativeDecodedMedia, String> {
        let resolved = self.resolve_preview_source(asset_id, location_key)?;
        let allocation = SubmittedMedia::from_kind(&kind)?;
        let job_id = Uuid::new_v4();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        {
            let mut supervisor = self
                .supervisor
                .lock()
                .map_err(|_| "media worker lock is poisoned".to_owned())?;
            let mut capabilities = self
                .capabilities
                .lock()
                .map_err(|_| "media capability lock is poisoned".to_owned())?;
            let mut requests = self
                .image_requests
                .lock()
                .map_err(|_| "native image request lock is poisoned".to_owned())?;
            if requests.len() >= 4 {
                return Err("Too many image operations are already running".to_owned());
            }
            let worker_generation = supervisor.send_generation(&WorkerCommand::Submit {
                job: MediaJob {
                    id: job_id,
                    asset_id,
                    priority: JobPriority::Focus,
                    geometry_revision: 0,
                    source: resolved.source,
                    kind,
                },
            })?;
            drop(supervisor);
            capabilities.pending_previews.insert(
                job_id,
                PendingPreviewSource {
                    allocation,
                    asset_id,
                    worker_generation,
                    fingerprint: resolved.fingerprint,
                    lod: u16::MAX,
                    geometry_revision: 0,
                    destination: PreviewDestination::NativeImage,
                    retain_for_e2e_verification: false,
                },
            );
            drop(capabilities);
            requests.insert(job_id, sender);
            drop(requests);
        }
        match tokio::time::timeout(Duration::from_mins(1), receiver).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("The image worker stopped before copying finished".to_owned()),
            Err(_) => {
                if let Ok(mut requests) = self.image_requests.lock() {
                    requests.remove(&job_id);
                }
                if let Ok(mut supervisor) = self.supervisor.lock() {
                    let _cancel = supervisor.send(&WorkerCommand::Cancel { job_id });
                }
                Err("The image operation timed out".to_owned())
            }
        }
    }

    fn deliver_native_images(&self, events: &mut Vec<SequencedWorkerEvent>) -> Result<(), String> {
        let native_ids: std::collections::HashSet<Uuid> = events
            .iter()
            .filter_map(|event| {
                if self.preview_destination(event) != Some(PreviewDestination::NativeImage) {
                    return None;
                }
                if let WorkerEvent::JobFinished { job_id, .. } = event.event {
                    Some(job_id)
                } else {
                    None
                }
            })
            .collect();
        let mut requests = self
            .image_requests
            .lock()
            .map_err(|_| "native image request lock is poisoned".to_owned())?;
        let abandoned = route_native_images(events, &mut requests, &native_ids);
        drop(requests);
        for lease_id in abandoned {
            self.release_lease(lease_id)?;
        }
        Ok(())
    }

    pub fn submit_preview_job(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
        geometry_revision: u64,
        max_edge: u16,
        priority: JobPriority,
        destination: PreviewDestination,
    ) -> Result<Uuid, String> {
        let resolved = self.resolve_preview_source(asset_id, location_key)?;
        let job_id = Uuid::new_v4();
        let max_edge = max_edge.clamp(32, MAX_PREVIEW_EDGE);
        let command = WorkerCommand::Submit {
            job: MediaJob {
                id: job_id,
                asset_id,
                priority,
                geometry_revision,
                source: resolved.source,
                kind: MediaJobKind::DecodePreview { max_edge },
            },
        };
        let mut supervisor = self
            .supervisor
            .lock()
            .map_err(|_| "media worker supervisor lock is poisoned".to_owned())?;
        let mut capabilities = self
            .capabilities
            .lock()
            .map_err(|_| "media capability registry lock is poisoned".to_owned())?;
        if capabilities.pending_previews.len() >= EVENT_QUEUE_CAPACITY {
            return Err("media preview capability queue is full".to_owned());
        }
        let worker_generation = supervisor.send_generation(&command)?;
        drop(supervisor);
        capabilities.pending_previews.insert(
            job_id,
            PendingPreviewSource {
                allocation: SubmittedMedia::Bounded(max_edge),
                asset_id,
                worker_generation,
                fingerprint: resolved.fingerprint,
                lod: max_edge,
                geometry_revision,
                destination,
                retain_for_e2e_verification: false,
            },
        );
        drop(capabilities);
        Ok(job_id)
    }

    fn register_and_redact_leases(&self, events: &mut [SequencedWorkerEvent]) -> Result<(), String> {
        let mut capabilities = self
            .capabilities
            .lock()
            .map_err(|_| "media capability registry lock is poisoned".to_owned())?;
        collect_private_leases(events, &mut capabilities)
    }

    pub fn read_verified_lease(
        &self,
        lease: &BufferLease,
        asset_id: Uuid,
        expected_byte_len: u64,
    ) -> Result<VerifiedLeasePayload, String> {
        let registered = self
            .capabilities
            .lock()
            .map_err(|_| "media capability registry lock is poisoned".to_owned())?
            .leases
            .remove(&lease.lease_id)
            .ok_or_else(|| "media lease capability is unavailable or already consumed".to_owned())?;
        let (current_generation, transport, session) = {
            let mut supervisor = self
                .supervisor
                .lock()
                .map_err(|_| "media supervisor lock is poisoned")?;
            supervisor.refresh_process_state()?;
            let process = supervisor
                .process
                .as_ref()
                .ok_or("media worker process is unavailable")?;
            let snapshot = (
                process.generation,
                process.transport.clone(),
                Arc::clone(&process.session),
            );
            drop(supervisor);
            snapshot
        };
        if registered.worker_generation != current_generation
            || registered.asset_id != asset_id
            || registered.lease.byte_len != lease.byte_len
            || registered.lease.transport != lease.transport
        {
            return Err("media lease capability does not match the requested preview".to_owned());
        }
        let lease = registered.lease;
        if lease.byte_len != expected_byte_len || expected_byte_len > registered.max_byte_len {
            return Err("lease length does not match its native descriptor".to_owned());
        }
        let payload = match lease.transport {
            LeaseTransport::BinaryChannel => {
                let owned = transport
                    .ok_or("binary lease session is unavailable")?
                    .take(lease.lease_id, expected_byte_len)
                    .map_err(|_| "binary lease is unavailable or stale")?;
                VerifiedLeaseBytes {
                    bytes: owned.bytes,
                    binary_guard: Some(owned.guard),
                    file_ticket: None,
                    _session: None,
                }
            }
            LeaseTransport::File => {
                let ticket = transport
                    .as_ref()
                    .ok_or("File lease session is unavailable")?
                    .take_file(
                        lease.lease_id,
                        expected_byte_len,
                        matches!(registered.allocation, SubmittedMedia::Bounded(_)),
                    )
                    .map_err(|_| "File lease is unavailable or stale")?;
                let bytes = read_temporary_lease(&session.directory, lease.lease_id, expected_byte_len)?;
                validate_descriptor_content(&bytes, &registered.content_hash)?;
                VerifiedLeaseBytes {
                    bytes,
                    binary_guard: None,
                    file_ticket: Some(ticket),
                    _session: Some(session),
                }
            }
        };
        let current = self.resolve_preview_source(asset_id, registered.source.location_key)?;
        if current.fingerprint != registered.source {
            return Err(MEDIA_SOURCE_CHANGED.to_owned());
        }
        validate_current_media_source(&current.source, &registered.source)?;
        atlas_media_protocol::lease_metrics::ingress(
            lease.lease_id,
            asset_id,
            registered.source.location_key,
            registered.lod,
        );
        Ok(VerifiedLeasePayload {
            bytes: payload,
            source: registered.source,
        })
    }

    #[cfg(feature = "e2e")]
    fn e2e_preview_observation(&self, job_id: Uuid) -> Result<Option<E2eMediaJobOutcome>, String> {
        let mut supervisor = self
            .supervisor
            .lock()
            .map_err(|_| "media worker supervisor lock is poisoned".to_owned())?;
        supervisor.refresh_process_state()?;
        let shared = Arc::clone(&supervisor.shared);
        drop(supervisor);
        shared
            .lock()
            .map(|shared| {
                shared
                    .e2e_job_outcomes
                    .iter()
                    .rev()
                    .find(|(candidate, _)| *candidate == job_id)
                    .map(|(_, outcome)| outcome.clone())
            })
            .map_err(|_| "media worker state lock is poisoned".to_owned())
    }

    pub fn release_lease(&self, lease_id: Uuid) -> Result<(), String> {
        let owner = {
            let mut capabilities = self
                .capabilities
                .lock()
                .map_err(|_| "media capability lock is poisoned")?;
            capabilities.leases.remove(&lease_id);
            capabilities.lease_owners.remove(&lease_id)
        };
        let Some(owner) = owner else {
            return Ok(());
        };
        let mut supervisor = self
            .supervisor
            .lock()
            .map_err(|_| "media supervisor lock is poisoned")?;
        if let Some(process) = &supervisor.process
            && process.generation == owner
        {
            if let Some(transport) = &process.transport {
                transport.release(lease_id);
            } else {
                supervisor.send(&WorkerCommand::ReleaseLease { lease_id })?;
            }
        }
        drop(supervisor);
        Ok(())
    }
}

fn route_native_images(
    events: &mut Vec<SequencedWorkerEvent>,
    requests: &mut NativeImageRequests,
    native_ids: &std::collections::HashSet<Uuid>,
) -> Vec<Uuid> {
    if requests.is_empty() && native_ids.is_empty() {
        return Vec::new();
    }
    let mut abandoned = Vec::new();
    events.retain(|sequenced| {
        let candidate = match &sequenced.event {
            WorkerEvent::JobFinished { job_id, .. }
            | WorkerEvent::JobFailed { job_id, .. }
            | WorkerEvent::JobCancelled { job_id } => *job_id,
            _ => return true,
        };
        if !requests.contains_key(&candidate) && !native_ids.contains(&candidate) {
            return true;
        }
        let (job_id, result) = match &sequenced.event {
            WorkerEvent::JobFinished {
                job_id,
                asset_id,
                result: MediaJobResult::Preview { image, lease, .. },
            } => (
                *job_id,
                Ok(NativeDecodedMedia::Image(NativeDecodedImage {
                    asset_id: *asset_id,
                    image: image.clone(),
                    lease: lease.clone(),
                })),
            ),
            WorkerEvent::JobFinished {
                job_id,
                asset_id,
                result: MediaJobResult::Animation { animation, lease, .. },
            } => (
                *job_id,
                Ok(NativeDecodedMedia::Animation {
                    asset_id: *asset_id,
                    animation: (**animation).clone(),
                    lease: lease.clone(),
                }),
            ),
            WorkerEvent::JobFinished {
                job_id,
                result: MediaJobResult::Metadata { .. },
                ..
            } => (*job_id, Ok(NativeDecodedMedia::Still)),
            WorkerEvent::JobFailed { job_id, .. } => {
                (*job_id, Err("The source image could not be decoded".to_owned()))
            }
            WorkerEvent::JobCancelled { job_id } => {
                (*job_id, Err("The image operation was cancelled".to_owned()))
            }
            _ => return true,
        };
        let Some(sender) = requests.remove(&job_id) else {
            if native_ids.contains(&job_id) {
                if let Ok(image) = result
                    && let Some(id) = image.lease_id()
                {
                    abandoned.push(id);
                }
                return false;
            }
            return true;
        };
        if let Err(Ok(image)) = sender.send(result)
            && let Some(id) = image.lease_id()
        {
            abandoned.push(id);
        }
        false
    });
    abandoned
}

fn collect_private_leases(
    events: &mut [SequencedWorkerEvent],
    capabilities: &mut MediaCapabilityRegistry,
) -> Result<(), String> {
    if let Some(current_generation) = events.last().map(|event| event.worker_generation) {
        capabilities
            .pending_previews
            .retain(|_, pending| pending.worker_generation == current_generation);
        capabilities
            .leases
            .retain(|_, lease| lease.worker_generation == current_generation);
        capabilities
            .lease_owners
            .retain(|_, generation| *generation == current_generation);
    }
    for sequenced in events {
        match &mut sequenced.event {
            WorkerEvent::LeaseReleased { lease_id } => {
                capabilities.leases.remove(lease_id);
                capabilities.lease_owners.remove(lease_id);
            }
            WorkerEvent::JobFinished {
                job_id,
                asset_id,
                result: MediaJobResult::Animation { animation, lease, .. },
            } => {
                let pending = capabilities
                    .pending_previews
                    .remove(job_id)
                    .ok_or("animation source capability is unavailable")?;
                if pending.asset_id != *asset_id
                    || pending.worker_generation != sequenced.worker_generation
                    || pending.allocation != SubmittedMedia::Animation
                {
                    return Err("animation source capability changed".to_owned());
                }
                capabilities
                    .lease_owners
                    .insert(lease.lease_id, sequenced.worker_generation);
                capabilities.leases.insert(
                    lease.lease_id,
                    RegisteredLease {
                        allocation: pending.allocation,
                        asset_id: *asset_id,
                        #[cfg(any(test, feature = "e2e"))]
                        job_id: *job_id,
                        worker_generation: sequenced.worker_generation,
                        lease: lease.clone(),
                        max_byte_len: animation_allocation_limit(animation, lease.byte_len)?,
                        content_hash: animation.content_hash.clone(),
                        source: pending.fingerprint,
                        lod: pending.lod,
                        geometry_revision: pending.geometry_revision,
                        destination: pending.destination,
                        #[cfg(any(test, feature = "e2e"))]
                        image_height: animation.height,
                        #[cfg(any(test, feature = "e2e"))]
                        image_stride_bytes: animation.stride_bytes,
                        retain_for_e2e_verification: false,
                    },
                );
                lease.mapping_name.clear();
            }
            WorkerEvent::JobFinished {
                job_id,
                asset_id,
                result: MediaJobResult::Preview { image, lease, .. },
            } => {
                let pending = capabilities
                    .pending_previews
                    .remove(job_id)
                    .ok_or_else(|| "media preview source capability is unavailable".to_owned())?;
                if pending.asset_id != *asset_id || pending.worker_generation != sequenced.worker_generation {
                    return Err("media preview source capability does not match the worker result".to_owned());
                }
                let private_lease = lease.clone();
                let lease_id = lease.lease_id;
                capabilities
                    .lease_owners
                    .insert(lease_id, sequenced.worker_generation);
                capabilities.leases.insert(
                    lease_id,
                    RegisteredLease {
                        allocation: pending.allocation,
                        asset_id: *asset_id,
                        #[cfg(any(test, feature = "e2e"))]
                        job_id: *job_id,
                        worker_generation: sequenced.worker_generation,
                        lease: private_lease,
                        max_byte_len: preview_allocation_limit(pending.allocation, image)?,
                        content_hash: image.content_hash.clone(),
                        source: pending.fingerprint,
                        lod: pending.lod,
                        geometry_revision: pending.geometry_revision,
                        destination: pending.destination,
                        #[cfg(any(test, feature = "e2e"))]
                        image_height: image.height,
                        #[cfg(any(test, feature = "e2e"))]
                        image_stride_bytes: image.stride_bytes,
                        retain_for_e2e_verification: pending.retain_for_e2e_verification,
                    },
                );
                lease.mapping_name.clear();
            }
            WorkerEvent::JobFinished { job_id, .. }
            | WorkerEvent::JobCancelled { job_id }
            | WorkerEvent::JobFailed { job_id, .. } => {
                capabilities.pending_previews.remove(job_id);
            }
            _ => {}
        }
    }
    Ok(())
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is injected through the owned State wrapper"
)]
pub fn media_worker_status(state: State<'_, MediaWorkerState>) -> Result<MediaWorkerStatus, String> {
    state
        .supervisor
        .lock()
        .map_err(|_| "media worker supervisor lock is poisoned".to_owned())?
        .status()
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is injected through the owned State wrapper"
)]
pub fn media_worker_poll_events(
    state: State<'_, MediaWorkerState>,
    max_events: Option<usize>,
) -> Result<Vec<SequencedWorkerEvent>, String> {
    state.take_diagnostic_events(max_events.unwrap_or(256))
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is injected through the owned State wrapper"
)]
pub async fn media_worker_submit_preview(
    state: State<'_, MediaWorkerState>,
    asset_id: Uuid,
    location_key: Uuid,
    geometry_revision: u64,
    max_edge: u16,
    priority: JobPriority,
    destination: Option<PreviewDestination>,
) -> Result<Uuid, String> {
    let app = state.app_handle.clone();
    crate::native_work::run(app, move |app| async move {
        let state = app.state::<MediaWorkerState>();
        let job_id = Uuid::new_v4();
        let lookup = state.preview_lookup();
        let resolved_source = tokio::task::spawn_blocking(move || lookup.resolve(asset_id, location_key))
            .await
            .map_err(|error| format!("media source resolution task failed: {error}"))??;
        let command = WorkerCommand::Submit {
            job: MediaJob {
                id: job_id,
                asset_id,
                priority,
                geometry_revision,
                source: resolved_source.source,
                kind: MediaJobKind::DecodePreview {
                    max_edge: max_edge.clamp(32, MAX_PREVIEW_EDGE),
                },
            },
        };
        let mut supervisor = state
            .supervisor
            .lock()
            .map_err(|_| "media worker supervisor lock is poisoned".to_owned())?;
        let mut capabilities = state
            .capabilities
            .lock()
            .map_err(|_| "media capability registry lock is poisoned".to_owned())?;
        if capabilities.pending_previews.len() >= EVENT_QUEUE_CAPACITY {
            return Err("media preview capability queue is full".to_owned());
        }
        let worker_generation = supervisor.send_generation(&command)?;
        capabilities.pending_previews.insert(
            job_id,
            PendingPreviewSource {
                allocation: SubmittedMedia::Bounded(max_edge.clamp(32, MAX_PREVIEW_EDGE)),
                asset_id,
                worker_generation,
                fingerprint: resolved_source.fingerprint,
                lod: max_edge.clamp(32, MAX_PREVIEW_EDGE),
                geometry_revision,
                destination: destination.unwrap_or_default(),
                retain_for_e2e_verification: false,
            },
        );
        drop(capabilities);
        drop(supervisor);
        Ok(job_id)
    })
    .await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is injected through the owned State wrapper"
)]
pub fn media_worker_cancel(state: State<'_, MediaWorkerState>, job_id: Uuid) -> Result<(), String> {
    state
        .supervisor
        .lock()
        .map_err(|_| "media worker supervisor lock is poisoned".to_owned())?
        .send(&WorkerCommand::Cancel { job_id })
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is injected through the owned State wrapper"
)]
pub fn media_worker_release_lease(state: State<'_, MediaWorkerState>, lease_id: Uuid) -> Result<(), String> {
    state.release_lease(lease_id)
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is injected through the owned State wrapper"
)]
pub fn media_worker_restart(state: State<'_, MediaWorkerState>) -> Result<MediaWorkerStatus, String> {
    let _activity = crate::native_work::admission(&state.app_handle).activity()?;
    if let Ok(mut capabilities) = state.capabilities.lock() {
        capabilities.leases.clear();
        capabilities.pending_previews.clear();
    }
    state
        .supervisor
        .lock()
        .map_err(|_| "media worker supervisor lock is poisoned".to_owned())?
        .restart()
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is injected through the owned State wrapper"
)]
pub fn media_worker_e2e_job_outcome(
    state: State<'_, MediaWorkerState>,
    job_id: Uuid,
) -> Result<Option<E2eMediaJobOutcome>, String> {
    state.e2e_preview_observation(job_id)
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is injected through the owned State wrapper"
)]
pub fn media_worker_e2e_reject_stale_preview(
    state: State<'_, MediaWorkerState>,
    asset_id: Uuid,
    location_key: Uuid,
    replacement_asset_id: Uuid,
    replacement_location_key: Uuid,
    geometry_revision: u64,
) -> Result<bool, String> {
    let resolver = state.source_resolver()?;
    let selected = resolver.source_from_location(asset_id, location_key)?;
    let replacement = resolver.source_from_location(replacement_asset_id, replacement_location_key)?;
    let selected_path = selected
        .source
        .native_path()
        .to_path_buf()
        .map_err(|_| "selected media source path is invalid".to_owned())?;
    let replacement_path = replacement
        .source
        .native_path()
        .to_path_buf()
        .map_err(|_| "replacement media source path is invalid".to_owned())?;
    let job_id = Uuid::new_v4();
    let command = WorkerCommand::Submit {
        job: MediaJob {
            id: job_id,
            asset_id,
            priority: JobPriority::Visible,
            geometry_revision,
            source: selected.source,
            kind: MediaJobKind::DecodePreview { max_edge: 160 },
        },
    };

    {
        let mut supervisor = state
            .supervisor
            .lock()
            .map_err(|_| "media worker supervisor lock is poisoned")?;
        let mut capabilities = state
            .capabilities
            .lock()
            .map_err(|_| "media capability registry lock is poisoned")?;
        if capabilities.pending_previews.len() >= EVENT_QUEUE_CAPACITY {
            return Err("media preview capability queue is full".to_owned());
        }
        let worker_generation = supervisor.send_generation(&command)?;
        drop(supervisor);
        capabilities.pending_previews.insert(
            job_id,
            PendingPreviewSource {
                allocation: SubmittedMedia::Bounded(160),
                asset_id,
                worker_generation,
                fingerprint: selected.fingerprint,
                lod: 160,
                geometry_revision,
                destination: PreviewDestination::Viewport,
                retain_for_e2e_verification: true,
            },
        );
        drop(capabilities);
    }

    let deadline = Instant::now() + Duration::from_secs(10);
    let (image_height, image_stride_bytes, lease) = loop {
        let events = state.drain_worker_into_diagnostics(256)?;
        let mut completed = None;
        let mut rejected = None;
        for sequenced in events {
            match sequenced.event {
                WorkerEvent::JobFinished {
                    job_id: finished_job_id,
                    result: MediaJobResult::Preview { image, lease, .. },
                    ..
                } if finished_job_id == job_id => {
                    completed = Some((image.height, image.stride_bytes, lease));
                    break;
                }
                WorkerEvent::JobFailed {
                    job_id: failed_job_id,
                    code,
                    ..
                } if failed_job_id == job_id => {
                    rejected = Some(code);
                    break;
                }
                _ => {}
            }
        }
        if let Some(code) = rejected {
            return Err(format!("media worker rejected the E2E preview with {code:?}"));
        }
        if let Some(completed) = completed {
            break completed;
        }
        match state.e2e_preview_observation(job_id)? {
            Some(E2eMediaJobOutcome::Failed { code, .. }) => {
                return Err(format!("media worker rejected the E2E preview with {code:?}"));
            }
            Some(E2eMediaJobOutcome::Finished) => {
                let capabilities = state
                    .capabilities
                    .lock()
                    .map_err(|_| "media capability registry lock is poisoned".to_owned())?;
                if let Some(retained) = retained_e2e_preview(&capabilities, job_id) {
                    break (retained.image_height, retained.image_stride_bytes, retained.lease);
                }
            }
            None => {}
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for the E2E preview lease".to_owned());
        }
        thread::sleep(Duration::from_millis(10));
    };

    let mut retired_name = selected_path
        .file_name()
        .ok_or_else(|| "selected media source has no file name".to_owned())?
        .to_os_string();
    retired_name.push(format!(".iv-e2e-retired-{}", Uuid::new_v4()));
    let retired_path = selected_path.with_file_name(retired_name);
    fs::rename(&selected_path, &retired_path)
        .map_err(|_| "failed to retire the selected E2E source".to_owned())?;
    if fs::rename(&replacement_path, &selected_path).is_err() {
        let _restore = fs::rename(&retired_path, &selected_path);
        let _release = state.release_lease(lease.lease_id);
        return Err("failed to publish the replacement E2E source".to_owned());
    }

    let expected_byte_len = u64::from(image_stride_bytes)
        .checked_mul(u64::from(image_height))
        .ok_or_else(|| "E2E preview byte length overflow".to_owned())?;
    let verification = state.read_verified_lease(&lease, asset_id, expected_byte_len);
    let _release = state.release_lease(lease.lease_id);
    match verification {
        Ok(_) => Err("stale E2E preview was accepted after source replacement".to_owned()),
        Err(error) => Ok(error == MEDIA_SOURCE_CHANGED),
    }
}

fn system_time_to_epoch_ms(time: SystemTime) -> Option<i64> {
    let duration = time.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(duration.as_millis()).ok()
}

fn resolve_lease_directory(app_handle: &AppHandle) -> PathBuf {
    app_cache_directory(app_handle)
        .unwrap_or_else(|_| env::temp_dir().join("infinite-viewer"))
        .join("media-leases")
}

fn now_epoch_ms() -> Option<i64> {
    system_time_to_epoch_ms(SystemTime::now())
}

fn duration_millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn restart_delay(attempt: u32) -> Duration {
    let exponent = attempt.saturating_sub(1).min(8);
    let multiplier = 1_u64 << exponent;
    Duration::from_millis(
        BASE_RESTART_DELAY_MS
            .saturating_mul(multiplier)
            .min(MAX_RESTART_DELAY_MS),
    )
}

fn create_lease_session(root: &Path, generation: u64) -> Result<Arc<LeaseSession>, String> {
    fs::create_dir_all(root).map_err(|error| error.to_string())?;
    let id = Uuid::new_v4();
    let directory = root.join(format!("session-{}-{generation}-{id}", process::id()));
    fs::create_dir(&directory).map_err(|error| error.to_string())?;
    let lock_path = directory.join("owner.lock");
    let result = (|| -> Result<File, String> {
        let mut lock_file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|error| error.to_string())?;
        FileExt::lock_exclusive(&lock_file)
            .map_err(|error| format!("failed to lock media lease session: {error}"))?;
        writeln!(
            lock_file,
            "pid={}\ngeneration={}\nsession={id}",
            process::id(),
            generation
        )
        .map_err(|error| error.to_string())?;
        lock_file.sync_all().map_err(|error| error.to_string())?;
        Ok(lock_file)
    })();
    match result {
        Ok(lock_file) => Ok(Arc::new(LeaseSession {
            id,
            directory,
            lock_file: Some(lock_file),
            cleanup_requested: AtomicBool::new(false),
        })),
        Err(error) => {
            let _cleanup = fs::remove_dir_all(&directory);
            Err(error)
        }
    }
}

fn cleanup_lease_session(session: Arc<LeaseSession>) -> Result<(), String> {
    session.cleanup_requested.store(true, AtomicOrdering::Release);
    match Arc::try_unwrap(session) {
        Ok(mut session) => {
            session.cleanup_requested.store(false, AtomicOrdering::Release);
            session.cleanup()
        }
        Err(_readers_still_own_session) => Ok(()),
    }
}

fn prune_orphaned_lease_sessions(root: &Path) -> Result<u64, String> {
    fs::create_dir_all(root).map_err(|error| error.to_string())?;
    let mut removed = prune_legacy_lease_files(root)?;
    for entry_result in fs::read_dir(root).map_err(|error| error.to_string())? {
        let entry = entry_result.map_err(|error| error.to_string())?;
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("session-") {
            continue;
        }
        let directory = entry.path();
        let lock_path = directory.join("owner.lock");
        let lock_file = match OpenOptions::new().read(true).write(true).open(&lock_path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if path_is_older_than(&directory, LEGACY_LEASE_RETENTION) {
                    fs::remove_dir_all(&directory).map_err(|remove_error| {
                        format!(
                            "failed to remove incomplete lease session {}: {remove_error}",
                            directory.display()
                        )
                    })?;
                    removed = removed.saturating_add(1);
                }
                continue;
            }
            Err(error) => {
                return Err(format!(
                    "failed to inspect lease session {}: {error}",
                    directory.display()
                ));
            }
        };
        match FileExt::try_lock_exclusive(&lock_file) {
            Ok(()) => {
                let _unlock_result = FileExt::unlock(&lock_file);
                drop(lock_file);
                fs::remove_dir_all(&directory).map_err(|error| {
                    format!(
                        "failed to remove orphaned lease session {}: {error}",
                        directory.display()
                    )
                })?;
                removed = removed.saturating_add(1);
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_error) => {}
        }
    }
    Ok(removed)
}

fn prune_legacy_lease_files(root: &Path) -> Result<u64, String> {
    let mut removed = 0_u64;
    for entry_result in fs::read_dir(root).map_err(|error| error.to_string())? {
        let entry = entry_result.map_err(|error| error.to_string())?;
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let legacy = name.ends_with(".rgba") || name.ends_with(".tmp");
        if legacy && path_is_older_than(&path, LEGACY_LEASE_RETENTION) {
            fs::remove_file(&path).map_err(|error| {
                format!("failed to remove legacy media lease {}: {error}", path.display())
            })?;
            removed = removed.saturating_add(1);
        }
    }
    Ok(removed)
}

fn path_is_older_than(path: &Path, age: Duration) -> bool {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|elapsed| elapsed >= age)
}

fn terminate_worker_process_checked(worker: &mut WorkerProcess) -> Result<(), String> {
    // Only optional decode work remains after application drainage. Do not write a Shutdown
    // frame to a potentially full stdin pipe: that could prevent the reaper from ever running.
    // kill can race a natural exit; successful wait is the authoritative acknowledgement.
    let _kill = worker.child.kill();
    worker
        .child
        .wait()
        .map_err(|_| "media process could not be reaped")?;
    if let Some(transport) = &worker.transport {
        transport.child_reaped();
    }
    Ok(())
}

fn spawn_worker_process(
    session: &LeaseSession,
    shared: Arc<Mutex<SharedWorkerState>>,
    worker_generation: u64,
    budget: TransportBudget,
) -> Result<(Child, WorkerInput, Arc<HostLeaseBroker>), String> {
    let executable =
        resolve_worker_executable().ok_or_else(|| MEDIA_WORKER_EXECUTABLE_NOT_FOUND_MESSAGE.to_owned())?;
    let mut child = Command::new(&executable)
        .arg("--parallel")
        .arg(DEFAULT_PARALLEL_DECODES.to_string())
        .arg("--lease-dir")
        .arg(&session.directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("failed to start {}: {error}", executable.display()))?;

    let process_id = child.id();
    let pipe_result = (|| -> Result<(ChildStdin, ChildStdout, ChildStderr), String> {
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "media worker stdin was not captured".to_owned())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "media worker stdout was not captured".to_owned())?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| "media worker stderr was not captured".to_owned())?;
        Ok((stdin, stdout, stderr))
    })();
    let (stdin, stdout, stderr) = match pipe_result {
        Ok(pipes) => pipes,
        Err(error) => {
            let _kill = child.kill();
            let _wait = child.wait();
            return Err(error);
        }
    };

    {
        let mut state = shared
            .lock()
            .map_err(|_| "media worker state lock is poisoned".to_owned())?;
        if state.status.worker_generation == worker_generation {
            state.status.process_id = Some(process_id);
        }
    }

    let stdin = Arc::new(Mutex::new(BufWriter::new(stdin)));
    let event_state = Arc::clone(&shared);
    let command_input = Arc::clone(&stdin);
    let transport = HostLeaseBroker::new(
        session.id,
        worker_generation,
        budget,
        Arc::new(move |event| {
            if let Ok(mut state) = event_state.lock() {
                state.push_event(worker_generation, event);
            }
        }),
        Arc::new(move |command| write_worker_command(&command_input, &command).is_ok()),
    );
    if let Ok(mut state) = shared.lock() {
        state.transport = Arc::downgrade(&transport);
    }
    spawn_stdout_reader(
        stdout,
        Arc::clone(&shared),
        worker_generation,
        Arc::clone(&transport),
        session.directory.clone(),
    );
    negotiate_lease_transport(
        Arc::clone(&transport),
        Arc::clone(&stdin),
        session.id,
        worker_generation,
    );
    spawn_stderr_reader(stderr, shared, worker_generation);

    Ok((child, stdin, transport))
}

fn spawn_stdout_reader(
    stdout: impl std::io::Read + Send + 'static,
    shared: Arc<Mutex<SharedWorkerState>>,
    worker_generation: u64,
    transport: Arc<HostLeaseBroker>,
    session_directory: PathBuf,
) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::with_capacity(MAX_EVENT_FRAME_BYTES.saturating_add(1));
        loop {
            match read_bounded_line(&mut reader, &mut line, MAX_EVENT_FRAME_BYTES) {
                Ok(BoundedLine::Line) => match serde_json::from_slice::<WorkerEvent>(&line) {
                    Ok(WorkerEvent::ClockSample {
                        nonce,
                        received_us,
                        sent_us,
                    }) => {
                        atlas_media_protocol::lease_metrics::probe_completed(
                            worker_generation,
                            nonce,
                            received_us,
                            sent_us,
                        );
                    }
                    Ok(WorkerEvent::LeaseMeasured {
                        job_id,
                        lease_id,
                        started_us,
                        optimized,
                    }) => {
                        atlas_media_protocol::lease_metrics::publication(
                            worker_generation,
                            job_id,
                            lease_id,
                            started_us,
                            optimized,
                        );
                    }
                    Ok(WorkerEvent::TransportReady {
                        protocol_version,
                        transport: selected,
                    }) => {
                        if protocol_version != PROTOCOL_VERSION || transport.selected() != Some(selected) {
                            transport.close();
                            break;
                        }
                        if let Ok(mut state) = shared.lock()
                            && state.status.worker_generation == worker_generation
                            && state.status.protocol_version == Some(PROTOCOL_VERSION)
                        {
                            state.status.available = true;
                            state.status.health = WorkerHealth::Ready;
                            state.status.capabilities.push(
                                match selected {
                                    LeaseTransport::File => "lease-file",
                                    LeaseTransport::BinaryChannel => "lease-binary-channel",
                                }
                                .to_owned(),
                            );
                        }
                    }
                    Ok(mut event) => {
                        if let WorkerEvent::JobFinished {
                            result:
                                MediaJobResult::Preview { lease, .. } | MediaJobResult::Animation { lease, .. },
                            ..
                        } = &mut event
                            && lease.transport == LeaseTransport::File
                        {
                            lease.mapping_name = session_directory
                                .join(format!("{}.rgba", lease.lease_id))
                                .to_string_lossy()
                                .into_owned();
                        }
                        if transport.event(event).is_err() {
                            transport.close();
                            break;
                        }
                    }
                    Err(_error) => {
                        if let Ok(mut state) = shared.lock() {
                            state.push_event(
                                worker_generation,
                                WorkerEvent::ProtocolError {
                                    code: WorkerProtocolErrorCode::InvalidCommand,
                                },
                            );
                        }
                    }
                },
                Ok(BoundedLine::TooLarge) => {
                    if let Ok(mut state) = shared.lock() {
                        state.mark_process_exit(
                            worker_generation,
                            "media worker event exceeded its maximum frame size".to_owned(),
                        );
                    }
                    break;
                }
                Ok(BoundedLine::EndOfInput) => break,
                Err(error) => {
                    if let Ok(mut state) = shared.lock() {
                        state.mark_process_exit(
                            worker_generation,
                            format!("media worker stdout failed: {error}"),
                        );
                    }
                    break;
                }
            }
        }
        transport.close();
    });
}

fn spawn_stderr_reader(
    stderr: impl std::io::Read + Send + 'static,
    shared: Arc<Mutex<SharedWorkerState>>,
    worker_generation: u64,
) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut line = Vec::with_capacity(MAX_STDERR_FRAME_BYTES.saturating_add(1));
        loop {
            match read_bounded_line(&mut reader, &mut line, MAX_STDERR_FRAME_BYTES) {
                Ok(BoundedLine::Line) if !line.iter().all(u8::is_ascii_whitespace) => {
                    if let Ok(mut state) = shared.lock()
                        && state.status.worker_generation == worker_generation
                    {
                        state.last_error = Some(String::from_utf8_lossy(&line).into_owned());
                    }
                }
                Ok(BoundedLine::Line) => {}
                Ok(BoundedLine::TooLarge) => {
                    if let Ok(mut state) = shared.lock()
                        && state.status.worker_generation == worker_generation
                    {
                        state.last_error = Some("media worker stderr frame was truncated".to_owned());
                    }
                }
                Ok(BoundedLine::EndOfInput) => break,
                Err(error) => {
                    if let Ok(mut state) = shared.lock()
                        && state.status.worker_generation == worker_generation
                    {
                        state.last_error = Some(format!("media worker stderr failed: {error}"));
                    }
                    break;
                }
            }
        }
    });
}

const MEDIA_WORKER_EXECUTABLE_NOT_FOUND_MESSAGE: &str = "infinite-viewer-media-worker executable not found; set INFINITE_VIEWER_MEDIA_WORKER_PATH \
     (ATLAS_MEDIA_WORKER_PATH remains a compatibility alias) or build the workspace";

#[cfg(windows)]
const MEDIA_WORKER_EXECUTABLE_NAMES: [&str; 2] =
    ["infinite-viewer-media-worker.exe", "atlas-media-worker.exe"];
#[cfg(not(windows))]
const MEDIA_WORKER_EXECUTABLE_NAMES: [&str; 2] = ["infinite-viewer-media-worker", "atlas-media-worker"];

fn resolve_worker_executable() -> Option<PathBuf> {
    if let Some(path) = configured_worker_executable(|name| env::var_os(name)) {
        return Some(path);
    }

    let mut directories = Vec::new();
    if let Ok(current_executable) = env::current_exe()
        && let Some(parent) = current_executable.parent()
    {
        directories.push(parent.to_owned());
    }
    if cfg!(debug_assertions) {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        directories.push(workspace.join("target/debug"));
        directories.push(workspace.join("target/release"));
    }
    first_existing_worker_executable(&directories)
}

fn first_existing_worker_executable(directories: &[PathBuf]) -> Option<PathBuf> {
    for executable_name in MEDIA_WORKER_EXECUTABLE_NAMES {
        for directory in directories {
            let candidate = directory.join(executable_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn configured_worker_executable(
    mut read_variable: impl FnMut(&str) -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    ["INFINITE_VIEWER_MEDIA_WORKER_PATH", "ATLAS_MEDIA_WORKER_PATH"]
        .into_iter()
        .filter_map(|name| read_variable(name).map(PathBuf::from))
        .find(|path| path.is_file())
}

fn write_worker_command(input: &WorkerInput, command: &WorkerCommand) -> Result<(), String> {
    let frame = serde_json::to_vec(command).map_err(|_| "media command encoding failed")?;
    if frame.len() > MAX_COMMAND_FRAME_BYTES {
        return Err("media command exceeds its bound".to_owned());
    }
    let mut writer = input.lock().map_err(|_| "media command pipe lock is poisoned")?;
    writer
        .write_all(&frame)
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush())
        .map_err(|_| "media command pipe is unavailable".to_owned())
}

fn negotiate_lease_transport(
    broker: Arc<HostLeaseBroker>,
    input: WorkerInput,
    session_id: Uuid,
    generation: u64,
) {
    thread::spawn(move || {
        use atlas_media_protocol::lease_transport::authenticate_equal;
        use std::net::{Ipv4Addr, TcpListener};
        let listener = if std::env::var("INFINITE_VIEWER_LEASE_TRANSPORT").as_deref() == Ok("file") {
            None
        } else {
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()
        };
        let listener = listener.and_then(|listener| listener.set_nonblocking(true).ok().map(|()| listener));
        if let Some(listener) = listener
            && let Ok(address) = listener.local_addr()
        {
            // Each draw uses UUID v4's existing OS-backed RNG, independently of public IDs.
            // Only unconstrained bytes are retained (neither version nor variant bits).
            let mut secret = [0; 32];
            for chunk in secret.chunks_exact_mut(8) {
                let entropy = Uuid::new_v4();
                chunk[..6].copy_from_slice(&entropy.as_bytes()[..6]);
                chunk[6..].copy_from_slice(&entropy.as_bytes()[9..11]);
            }
            let configuration = TransportConfiguration {
                session_id,
                generation,
                endpoint: Some(BinaryEndpoint {
                    port: address.port(),
                    secret,
                }),
            };
            let expected = atlas_media_protocol::lease_transport::authentication(&configuration);
            if write_worker_command(
                &input,
                &WorkerCommand::ConfigureTransport {
                    protocol_version: PROTOCOL_VERSION,
                    configuration,
                },
            )
            .is_err()
            {
                broker.close();
                return;
            }
            let started = Instant::now();
            while !broker.failed() && started.elapsed() < Duration::from_secs(2) {
                match listener.accept() {
                    Ok((mut socket, peer)) if peer.ip().is_loopback() => {
                        let timeout = Some(Duration::from_millis(250));
                        let setup = socket
                            .set_read_timeout(timeout)
                            .and_then(|()| socket.set_write_timeout(timeout));
                        let mut actual = [0; 64];
                        if setup.is_ok()
                            && socket.read_exact(&mut actual).is_ok()
                            && expected
                                .as_ref()
                                .is_ok_and(|expected| authenticate_equal(&actual, expected))
                        {
                            if let Ok(mut acknowledgement) = socket.try_clone()
                                && broker.select_binary(socket).is_ok()
                                && acknowledgement.write_all(b"IVREADY1").is_ok()
                            {
                                return;
                            }
                            broker.close();
                            return;
                        }
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            // The listener is dropped before the explicit fallback command is sent.
        }
        if !broker.failed() {
            broker.select_file();
            if write_worker_command(
                &input,
                &WorkerCommand::ConfigureTransport {
                    protocol_version: PROTOCOL_VERSION,
                    configuration: TransportConfiguration {
                        session_id,
                        generation,
                        endpoint: None,
                    },
                },
            )
            .is_err()
            {
                broker.close();
            }
        }
    });
}

fn read_temporary_lease(directory: &Path, lease_id: Uuid, expected: u64) -> Result<Vec<u8>, String> {
    // Full-image/animation limits remain the validated native descriptor's limits.
    // File name authority comes from the owning session and UUID, never worker JSON.
    let mut file =
        open_media_source_without_following_final_link(&directory.join(format!("{lease_id}.rgba")))
            .map_err(|_| "temporary media lease is unavailable")?;
    let metadata = file
        .metadata()
        .map_err(|_| "temporary media lease cannot be inspected")?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("temporary media lease is a reparse point".to_owned());
        }
    }
    if !metadata.is_file() || metadata.len() != expected {
        return Err("temporary media lease length changed".to_owned());
    }
    let length = usize::try_from(expected).map_err(|_| "temporary media lease is too large")?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .map_err(|_| "temporary media lease allocation failed")?;
    bytes.resize(length, 0);
    file.read_exact(&mut bytes)
        .map_err(|_| "temporary media lease was truncated")?;
    if file
        .read(&mut [0; 1])
        .map_err(|_| "temporary media lease read failed")?
        != 0
    {
        return Err("temporary media lease grew".to_owned());
    }
    Ok(bytes)
}

fn preview_allocation_limit(
    allocation: SubmittedMedia,
    image: &ImageBufferDescriptor,
) -> Result<u64, String> {
    let (limit, edge) = match allocation {
        SubmittedMedia::Bounded(edge) if (1..=4096).contains(&edge) => {
            (u64::from(edge) * u64::from(edge) * 4, Some(edge))
        }
        SubmittedMedia::FullImage => (250_000_000 * 4, None),
        _ => return Err("media result does not match its submitted job".to_owned()),
    };
    let bytes = u64::from(image.stride_bytes)
        .checked_mul(u64::from(image.height))
        .ok_or("invalid media descriptor size")?;
    if image.width == 0
        || image.height == 0
        || image.width.checked_mul(4) != Some(image.stride_bytes)
        || bytes > limit
        || edge.is_some_and(|edge| image.width > u32::from(edge) || image.height > u32::from(edge))
    {
        return Err("media descriptor exceeds its submitted job bound".to_owned());
    }
    Ok(limit)
}

fn validate_descriptor_content(bytes: &[u8], expected: &str) -> Result<(), String> {
    if format!("blake3:{}", blake3::hash(bytes).to_hex()) != expected {
        return Err("temporary media payload does not match its descriptor content identity".to_owned());
    }
    Ok(())
}

fn animation_allocation_limit(animation: &AnimationBufferDescriptor, byte_len: u64) -> Result<u64, String> {
    let expected = u64::from(animation.stride_bytes)
        .checked_mul(u64::from(animation.height))
        .and_then(|length| length.checked_mul(u64::try_from(animation.frame_durations_us.len()).ok()?));
    let maximum = 128 * 1024 * 1024;
    if expected != Some(byte_len)
        || byte_len == 0
        || byte_len > maximum
        || animation.width == 0
        || animation.height == 0
        || animation.width.checked_mul(4) != Some(animation.stride_bytes)
        || animation.frame_durations_us.len() > 4096
        || animation.frame_durations_us.contains(&0)
    {
        return Err("animation descriptor exceeds the existing codec limits".to_owned());
    }
    Ok(maximum)
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn explicit_shutdown_reaps_a_child_and_is_idempotent() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "read -r line; exit 0"])
            .stdin(std::process::Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take().ok_or("missing owned child pipe")?;
        let mut worker = super::WorkerProcess {
            child,
            stdin: std::sync::Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(stdin))),
            transport: None,
            generation: 1,
            launched_at: std::time::Instant::now(),
            last_clock_probe: std::time::Instant::now(),
            session: super::create_lease_session(root.path(), 1)?,
        };
        super::terminate_worker_process_checked(&mut worker)?;
        assert!(worker.child.try_wait()?.is_some());
        super::terminate_worker_process_checked(&mut worker)?;
        assert!(worker.child.try_wait()?.is_some());
        super::cleanup_lease_session(worker.session)?;
        Ok(())
    }

    use std::ffi::OsString;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, UNIX_EPOCH};

    use atlas_media_protocol::{
        BufferLease, ColorSpace, ImageBufferDescriptor, ImageMetadata, LeaseTransport, MediaJobResult,
        PixelFormat, WorkerEvent,
    };
    use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};
    use catalog_store::{CatalogStore, CatalogStoreConfig};
    use tempfile::tempdir;
    use uuid::Uuid;

    use super::{
        MEDIA_WORKER_EXECUTABLE_NOT_FOUND_MESSAGE, MediaCapabilityRegistry, MediaSourceResolver,
        MediaWorkerStatus, PendingPreviewSource, PreviewDestination, SequencedWorkerEvent, SubmittedMedia,
        WorkerHealth, cleanup_lease_session, collect_private_leases, configured_worker_executable,
        create_lease_session, duration_millis, first_existing_worker_executable,
        prune_orphaned_lease_sessions, restart_delay, retained_e2e_preview, system_time_to_epoch_ms,
        viewport_visible_lease,
    };
    use crate::preview_cache::PreviewSourceFingerprint;

    #[test]
    fn native_image_cancellation_is_delivered_once_and_hidden_from_web_diagnostics() -> Result<(), String> {
        let job_id = Uuid::new_v4();
        let (sender, mut receiver) = tokio::sync::oneshot::channel();
        let mut requests = super::NativeImageRequests::new();
        requests.insert(job_id, sender);
        let mut events = vec![SequencedWorkerEvent {
            sequence: 1,
            worker_generation: 1,
            event: WorkerEvent::JobCancelled { job_id },
        }];
        assert!(
            super::route_native_images(&mut events, &mut requests, &std::collections::HashSet::new())
                .is_empty()
        );
        assert!(events.is_empty());
        assert!(requests.is_empty());
        assert!(receiver.try_recv().map_err(|error| error.to_string())?.is_err());
        Ok(())
    }

    #[test]
    fn private_clock_and_publication_events_never_enter_the_public_queue() {
        let mut status = super::MediaWorkerStatus::unavailable();
        status.worker_generation = 1;
        let mut state = super::SharedWorkerState {
            status,
            last_error: None,
            events: std::collections::VecDeque::new(),
            next_event_sequence: 0,
            stopping: false,
            last_heartbeat_received_at: None,
            heartbeat_degraded: false,
            transport: std::sync::Weak::new(),
            #[cfg(feature = "e2e")]
            e2e_job_outcomes: std::collections::VecDeque::new(),
        };
        state.push_event(
            1,
            WorkerEvent::ClockSample {
                nonce: 1,
                received_us: 2,
                sent_us: 3,
            },
        );
        state.push_event(
            1,
            WorkerEvent::LeaseMeasured {
                job_id: Uuid::new_v4(),
                lease_id: Uuid::new_v4(),
                started_us: 4,
                optimized: false,
            },
        );
        for private in [
            WorkerEvent::TransportReady {
                protocol_version: 7,
                transport: LeaseTransport::BinaryChannel,
            },
            WorkerEvent::LeaseRequested {
                job_id: Uuid::new_v4(),
            },
            WorkerEvent::LeaseAbandoned {
                lease_id: Uuid::new_v4(),
                transferred: true,
            },
        ] {
            state.push_event(1, private);
        }
        assert!(state.events.is_empty());
        assert_eq!(state.next_event_sequence, 0);
    }

    #[test]
    fn ordinary_worker_events_remain_available_to_the_viewport() {
        let job_id = Uuid::new_v4();
        let mut events = vec![SequencedWorkerEvent {
            sequence: 1,
            worker_generation: 1,
            event: WorkerEvent::JobCancelled { job_id },
        }];
        let mut requests = super::NativeImageRequests::new();
        assert!(
            super::route_native_images(&mut events, &mut requests, &std::collections::HashSet::new())
                .is_empty()
        );
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn media_dispatch_starts_on_first_claim_and_never_twice() {
        let started = AtomicBool::new(false);
        assert!(
            super::claim_dispatch_loop(&started),
            "the first caller must start the dispatcher"
        );
        assert!(
            !super::claim_dispatch_loop(&started),
            "a second caller must not start another dispatcher"
        );
    }

    #[test]
    fn media_dispatch_has_one_owner_under_concurrent_startup() -> Result<(), &'static str> {
        let started = AtomicBool::new(false);
        let claims = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..16)
                .map(|_| scope.spawn(|| super::claim_dispatch_loop(&started)))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().map_err(|_| "dispatcher claimant panicked"))
                .collect::<Result<Vec<_>, _>>()
        })?
        .into_iter()
        .filter(|claimed| *claimed)
        .count();
        assert_eq!(
            claims, 1,
            "exactly one startup caller owns event draining and ingest"
        );
        Ok(())
    }

    #[test]
    fn canonical_worker_override_precedes_the_compatibility_alias() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempdir()?;
        let canonical = directory.path().join("infinite-viewer-media-worker");
        let compatibility = directory.path().join("atlas-media-worker");
        std::fs::write(&canonical, b"canonical")?;
        std::fs::write(&compatibility, b"compatibility")?;

        let read_both = |name: &str| match name {
            "INFINITE_VIEWER_MEDIA_WORKER_PATH" => Some(OsString::from(&canonical)),
            "ATLAS_MEDIA_WORKER_PATH" => Some(OsString::from(&compatibility)),
            _ => None,
        };
        assert_eq!(configured_worker_executable(read_both), Some(canonical));

        let read_compatibility = |name: &str| match name {
            "ATLAS_MEDIA_WORKER_PATH" => Some(OsString::from(&compatibility)),
            _ => None,
        };
        assert_eq!(
            configured_worker_executable(read_compatibility),
            Some(compatibility)
        );
        Ok(())
    }

    #[test]
    fn canonical_worker_binary_precedes_the_compatibility_binary() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let suffix = if cfg!(windows) { ".exe" } else { "" };
        let canonical = directory
            .path()
            .join(format!("infinite-viewer-media-worker{suffix}"));
        let compatibility = directory.path().join(format!("atlas-media-worker{suffix}"));
        std::fs::write(&canonical, b"canonical")?;
        std::fs::write(&compatibility, b"compatibility")?;

        assert_eq!(
            first_existing_worker_executable(&[directory.path().to_owned()]),
            Some(canonical.clone())
        );
        std::fs::remove_file(canonical)?;
        assert_eq!(
            first_existing_worker_executable(&[directory.path().to_owned()]),
            Some(compatibility)
        );
        Ok(())
    }

    #[test]
    fn missing_worker_message_publishes_the_canonical_override_without_a_local_path() {
        let canonical = MEDIA_WORKER_EXECUTABLE_NOT_FOUND_MESSAGE.find("INFINITE_VIEWER_MEDIA_WORKER_PATH");
        let compatibility = MEDIA_WORKER_EXECUTABLE_NOT_FOUND_MESSAGE.find("ATLAS_MEDIA_WORKER_PATH");
        assert!(matches!(
            (canonical, compatibility),
            (Some(canonical), Some(compatibility)) if canonical < compatibility
        ));
        assert!(!MEDIA_WORKER_EXECUTABLE_NOT_FOUND_MESSAGE.contains(":\\"));
        assert!(!MEDIA_WORKER_EXECUTABLE_NOT_FOUND_MESSAGE.contains("/Users/"));
    }

    #[test]
    fn converts_system_time_to_epoch_milliseconds() {
        assert_eq!(
            system_time_to_epoch_ms(UNIX_EPOCH + Duration::from_millis(1_234)),
            Some(1_234)
        );
    }

    #[test]
    fn restart_backoff_is_bounded() {
        let expected = [250_u64, 500, 1_000, 2_000, 4_000, 4_000, 4_000];
        let actual = (1..=7)
            .map(|attempt| duration_millis(restart_delay(attempt)))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }

    #[test]
    fn orphaned_lease_session_is_removed_after_lock_release() -> Result<(), String> {
        let root = tempdir().map_err(|error| error.to_string())?;
        let session = create_lease_session(root.path(), 1)?;
        let directory = session.directory.clone();
        drop(session); // Simulate an owner exiting without requesting cleanup.
        assert_eq!(prune_orphaned_lease_sessions(root.path())?, 1);
        assert!(!directory.exists());
        Ok(())
    }

    #[test]
    fn normal_lease_session_cleanup_is_idempotent() -> Result<(), String> {
        let root = tempdir().map_err(|error| error.to_string())?;
        let session = create_lease_session(root.path(), 1)?;
        let directory = session.directory.clone();
        cleanup_lease_session(session)?;
        assert!(!directory.exists());
        Ok(())
    }

    #[test]
    fn file_fallback_reads_exact_bytes_and_rejects_length_mismatch() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempdir()?;
        let id = Uuid::new_v4();
        std::fs::write(directory.path().join(format!("{id}.rgba")), [1, 2, 3, 4])?;
        assert_eq!(
            super::read_temporary_lease(directory.path(), id, 4)?,
            vec![1, 2, 3, 4]
        );
        assert!(super::read_temporary_lease(directory.path(), id, 5).is_err());
        assert!(super::read_temporary_lease(directory.path(), id, 3).is_err());
        assert!(super::read_temporary_lease(directory.path(), Uuid::new_v4(), 4).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn file_fallback_refuses_a_link_even_to_a_matching_length_file() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempdir()?;
        let outside = tempdir()?;
        let id = Uuid::new_v4();
        let target = outside.path().join("payload");
        std::fs::write(&target, [1, 2, 3, 4])?;
        std::os::unix::fs::symlink(target, directory.path().join(format!("{id}.rgba")))?;
        assert!(super::read_temporary_lease(directory.path(), id, 4).is_err());
        Ok(())
    }

    #[test]
    fn file_content_identity_rejects_a_same_length_mutation() {
        let expected = format!("blake3:{}", blake3::hash(&[1, 2, 3, 4]).to_hex());
        assert!(super::validate_descriptor_content(&[1, 2, 3, 4], &expected).is_ok());
        assert!(super::validate_descriptor_content(&[1, 2, 3, 5], &expected).is_err());
    }

    #[test]
    fn source_replacement_with_preserved_metadata_reports_stale_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let selected = directory.path().join("selected.png");
        std::fs::write(&selected, [1, 2, 3, 4])?;
        let metadata = std::fs::metadata(&selected)?;
        let modified = metadata.modified()?;
        let atlas_native_file_id::NativeFileIdProbe::Supported(identity) =
            atlas_native_file_id::probe_path(&selected)?
        else {
            return Err("native identity is required for the source fixture".into());
        };
        let fingerprint = PreviewSourceFingerprint {
            location_key: Uuid::new_v4(),
            file_id_key: identity.clone(),
            byte_size: metadata.len(),
            modified_at_ms: system_time_to_epoch_ms(modified).ok_or("invalid fixture time")?,
        };
        let source = atlas_media_protocol::MediaSource::from_absolute_path(
            &selected,
            Some(&identity),
            Some(fingerprint.byte_size),
            Some(fingerprint.modified_at_ms),
        )?;
        super::validate_current_media_source(&source, &fingerprint)?;
        let replacement = directory.path().join("replacement.png");
        std::fs::write(&replacement, [4, 3, 2, 1])?;
        std::fs::File::options()
            .write(true)
            .open(&replacement)?
            .set_times(std::fs::FileTimes::new().set_modified(modified))?;
        std::fs::rename(&selected, directory.path().join("retired.png"))?;
        std::fs::rename(&replacement, &selected)?;
        assert_eq!(std::fs::metadata(&selected)?.len(), fingerprint.byte_size);
        assert_eq!(
            system_time_to_epoch_ms(std::fs::metadata(&selected)?.modified()?),
            Some(fingerprint.modified_at_ms)
        );
        assert_eq!(
            super::validate_current_media_source(&source, &fingerprint),
            Err("media source changed before image publication".to_owned())
        );
        Ok(())
    }

    #[test]
    fn unavailable_status_is_explicit() -> Result<(), serde_json::Error> {
        let status = MediaWorkerStatus::unavailable();
        assert!(!status.available);
        assert_eq!(status.health, WorkerHealth::Crashed);
        assert_eq!(status.worker_generation, 0);
        assert_eq!(status.restart_count, 0);
        let serialized = serde_json::to_value(status)?;
        assert!(serialized.get("executablePath").is_none());
        assert!(serialized.get("leaseDirectory").is_none());
        assert!(serialized.get("lastError").is_none());
        Ok(())
    }

    #[test]
    fn preview_source_resolution_reuses_the_hot_catalogue_connection() -> Result<(), String> {
        let directory = tempdir().map_err(|error| error.to_string())?;
        let library = directory.path().join("library");
        std::fs::create_dir(&library).map_err(|error| error.to_string())?;
        let image_path = library.join("fixture.png");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/32x32.png"),
            &image_path,
        )
        .map_err(|error| error.to_string())?;
        let report = library_scanner::scan_root(&library, library_scanner::ScanOptions::default())
            .map_err(|error| error.to_string())?;
        let database_path = directory.path().join("catalog.sqlite3");
        let mut catalogue = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))
            .map_err(|error| error.to_string())?;
        catalogue
            .apply_scan_report(&report)
            .map_err(|error| error.to_string())?;
        let page = catalogue
            .list_browse_assets(report.root_id, 0, 10)
            .map_err(|error| error.to_string())?;
        let location = page
            .assets
            .first()
            .ok_or_else(|| "fixture was not indexed".to_owned())?;
        let asset_id = location.asset_id;
        let location_key = location.location_key;
        drop(catalogue);

        let resolver = MediaSourceResolver::new(database_path);
        let first = resolver.source_from_location(asset_id, location_key)?;
        let second = resolver.source_from_location(asset_id, location_key)?;

        assert_eq!(first, second);
        assert_eq!(
            first.source.expected_byte_size,
            Some(
                std::fs::metadata(&image_path)
                    .map_err(|error| error.to_string())?
                    .len()
            )
        );
        resolver.validate_source(asset_id, &first.fingerprint)?;
        let replacement = library.join("replacement.png");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/128x128.png"),
            &replacement,
        )
        .map_err(|error| error.to_string())?;
        std::fs::rename(&image_path, library.join("retired.png")).map_err(|error| error.to_string())?;
        std::fs::rename(replacement, &image_path).map_err(|error| error.to_string())?;
        assert!(resolver.validate_source(asset_id, &first.fingerprint).is_err());
        assert_eq!(resolver.open_attempts(), 1);
        Ok(())
    }

    #[test]
    fn lease_paths_are_registered_privately_and_redacted_before_serialization() -> Result<(), String> {
        let asset_id = Uuid::new_v4();
        let job_id = Uuid::new_v4();
        let lease_id = Uuid::new_v4();
        let file_id_key = NativeFileIdKey::from_parts(NativeFileIdParts::Unix { device: 1, inode: 2 })
            .map_err(|error| error.to_string())?;
        let lease = BufferLease {
            lease_id,
            byte_len: 4,
            mapping_name: "/private/cache/session/image.rgba".to_owned(),
            transport: LeaseTransport::File,
        };
        let mut events = [SequencedWorkerEvent {
            sequence: 1,
            worker_generation: 7,
            event: WorkerEvent::JobFinished {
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
                    lease,
                },
            },
        }];
        let mut registry = MediaCapabilityRegistry::default();
        let fingerprint = PreviewSourceFingerprint {
            location_key: Uuid::new_v4(),
            file_id_key,
            byte_size: 1,
            modified_at_ms: 1,
        };
        registry.pending_previews.insert(
            job_id,
            PendingPreviewSource {
                allocation: SubmittedMedia::Bounded(160),
                asset_id,
                worker_generation: 7,
                fingerprint: fingerprint.clone(),
                lod: 160,
                geometry_revision: 0,
                destination: PreviewDestination::Viewport,
                retain_for_e2e_verification: false,
            },
        );
        let stale_job_id = Uuid::new_v4();
        registry.pending_previews.insert(
            stale_job_id,
            PendingPreviewSource {
                allocation: SubmittedMedia::Bounded(160),
                asset_id,
                worker_generation: 6,
                fingerprint,
                lod: 160,
                geometry_revision: 0,
                destination: PreviewDestination::Viewport,
                retain_for_e2e_verification: false,
            },
        );
        collect_private_leases(&mut events, &mut registry)?;

        let WorkerEvent::JobFinished {
            result: MediaJobResult::Preview { lease, .. },
            ..
        } = &events[0].event
        else {
            return Err("expected preview event".to_owned());
        };
        assert!(lease.mapping_name.is_empty());
        let registered = registry
            .leases
            .get(&lease_id)
            .ok_or_else(|| "lease was not registered".to_owned())?;
        assert_eq!(registered.asset_id, asset_id);
        assert_eq!(registered.worker_generation, 7);
        assert_eq!(registered.lease.mapping_name, "/private/cache/session/image.rgba");
        assert_eq!(registered.job_id, job_id);
        assert!(!registered.retain_for_e2e_verification);
        assert!(viewport_visible_lease(&registry, lease_id).is_some());
        assert!(retained_e2e_preview(&registry, job_id).is_none());
        assert!(!registry.pending_previews.contains_key(&stale_job_id));
        let mut released = [SequencedWorkerEvent {
            sequence: 2,
            worker_generation: 7,
            event: WorkerEvent::LeaseReleased { lease_id },
        }];
        collect_private_leases(&mut released, &mut registry)?;
        assert!(registry.leases.is_empty());
        assert!(registry.lease_owners.is_empty());
        Ok(())
    }

    #[test]
    fn held_e2e_preview_survives_the_viewport_dispatch_drain() -> Result<(), String> {
        let asset_id = Uuid::new_v4();
        let job_id = Uuid::new_v4();
        let lease_id = Uuid::new_v4();
        let file_id_key = NativeFileIdKey::from_parts(NativeFileIdParts::Unix { device: 1, inode: 2 })
            .map_err(|error| error.to_string())?;
        let mut events = [SequencedWorkerEvent {
            sequence: 1,
            worker_generation: 7,
            event: WorkerEvent::JobFinished {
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
                        width: 2,
                        height: 2,
                        stride_bytes: 8,
                        pixel_format: PixelFormat::Rgba8Unorm,
                        color_space: ColorSpace::Srgb,
                        content_hash: "blake3:test".to_owned(),
                    },
                    lease: BufferLease {
                        lease_id,
                        byte_len: 16,
                        mapping_name: "/private/cache/session/held.rgba".to_owned(),
                        transport: LeaseTransport::File,
                    },
                },
            },
        }];
        let mut registry = MediaCapabilityRegistry::default();
        registry.pending_previews.insert(
            job_id,
            PendingPreviewSource {
                allocation: SubmittedMedia::Bounded(160),
                asset_id,
                worker_generation: 7,
                fingerprint: PreviewSourceFingerprint {
                    location_key: Uuid::new_v4(),
                    file_id_key,
                    byte_size: 1,
                    modified_at_ms: 1,
                },
                lod: 160,
                geometry_revision: 4,
                destination: PreviewDestination::Viewport,
                retain_for_e2e_verification: true,
            },
        );

        collect_private_leases(&mut events, &mut registry)?;

        let WorkerEvent::JobFinished {
            result: MediaJobResult::Preview { lease, .. },
            ..
        } = &events[0].event
        else {
            return Err("expected preview event".to_owned());
        };
        assert!(lease.mapping_name.is_empty());
        assert!(viewport_visible_lease(&registry, lease_id).is_none());
        let retained = retained_e2e_preview(&registry, job_id)
            .ok_or_else(|| "held preview was dropped by the dispatch drain".to_owned())?;
        assert_eq!(retained.image_height, 2);
        assert_eq!(retained.image_stride_bytes, 8);
        assert_eq!(retained.lease.lease_id, lease_id);
        assert_eq!(retained.lease.mapping_name, "/private/cache/session/held.rgba");
        assert_eq!(retained.lease.byte_len, 16);
        Ok(())
    }

    #[test]
    fn thumbnail_destination_is_not_a_viewport_lease() -> Result<(), String> {
        let asset_id = Uuid::new_v4();
        let job_id = Uuid::new_v4();
        let lease_id = Uuid::new_v4();
        let file_id_key = NativeFileIdKey::from_parts(NativeFileIdParts::Unix { device: 1, inode: 2 })
            .map_err(|error| error.to_string())?;
        let mut events = [SequencedWorkerEvent {
            sequence: 1,
            worker_generation: 3,
            event: WorkerEvent::JobFinished {
                job_id,
                asset_id,
                result: MediaJobResult::Preview {
                    metadata: ImageMetadata {
                        media_type: "image/jpeg".to_owned(),
                        source_width: 8,
                        source_height: 8,
                        display_width: 8,
                        display_height: 8,
                        orientation: 1,
                        byte_size: 16,
                        modified_at_ms: None,
                    },
                    image: ImageBufferDescriptor {
                        width: 8,
                        height: 8,
                        stride_bytes: 32,
                        pixel_format: PixelFormat::Rgba8Unorm,
                        color_space: ColorSpace::Srgb,
                        content_hash: "blake3:thumb".to_owned(),
                    },
                    lease: BufferLease {
                        lease_id,
                        byte_len: 256,
                        mapping_name: "/private/cache/session/thumb.rgba".to_owned(),
                        transport: LeaseTransport::File,
                    },
                },
            },
        }];
        let mut registry = MediaCapabilityRegistry::default();
        registry.pending_previews.insert(
            job_id,
            PendingPreviewSource {
                allocation: SubmittedMedia::Bounded(160),
                asset_id,
                worker_generation: 3,
                fingerprint: PreviewSourceFingerprint {
                    location_key: Uuid::new_v4(),
                    file_id_key,
                    byte_size: 16,
                    modified_at_ms: 1,
                },
                lod: 160,
                geometry_revision: 2,
                destination: PreviewDestination::Thumbnail,
                retain_for_e2e_verification: false,
            },
        );
        collect_private_leases(&mut events, &mut registry)?;
        let registered = registry
            .leases
            .get(&lease_id)
            .ok_or_else(|| "thumbnail lease was not registered".to_owned())?;
        assert_eq!(registered.destination, PreviewDestination::Thumbnail);
        assert!(viewport_visible_lease(&registry, lease_id).is_none());
        assert!(retained_e2e_preview(&registry, job_id).is_none());
        Ok(())
    }
    #[test]
    fn preview_bounds_follow_the_submitted_kind_including_native_image_destination()
    -> Result<(), Box<dyn std::error::Error>> {
        let image = atlas_media_protocol::ImageBufferDescriptor {
            width: 32,
            height: 32,
            stride_bytes: 128,
            pixel_format: atlas_media_protocol::PixelFormat::Rgba8Unorm,
            color_space: atlas_media_protocol::ColorSpace::Srgb,
            content_hash: String::new(),
        };
        let bounded = super::SubmittedMedia::from_kind(&atlas_media_protocol::MediaJobKind::DecodePreview {
            max_edge: 16,
        })?;
        assert!(super::preview_allocation_limit(bounded, &image).is_err());
        assert!(super::preview_allocation_limit(super::SubmittedMedia::FullImage, &image).is_ok());
        assert!(
            super::SubmittedMedia::from_kind(&atlas_media_protocol::MediaJobKind::DecodePreview {
                max_edge: 0
            })
            .is_err()
        );
        assert!(super::preview_allocation_limit(super::SubmittedMedia::Animation, &image).is_err());
        Ok(())
    }

    #[test]
    fn moved_bytes_keep_their_reservation_after_the_blocking_task_handle_is_dropped()
    -> Result<(), Box<dyn std::error::Error>> {
        let budget = atlas_media_protocol::lease_transport::TransportBudget::default();
        let mut reservation = budget.try_reserve(16).ok_or("missing reservation")?;
        reservation.retain_host_buffer(16)?;
        let bytes = super::VerifiedLeaseBytes {
            bytes: vec![0; 16],
            binary_guard: Some(reservation),
            file_ticket: None,
            _session: None,
        };
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let (started, observe_started) = std::sync::mpsc::channel();
        let (release, proceed) = std::sync::mpsc::channel();
        let (done, observe_done) = std::sync::mpsc::channel();
        let handle = runtime.spawn_blocking(move || {
            let _started = started.send(());
            let _wait = proceed.recv();
            assert_eq!(bytes.len(), 16);
            drop(bytes);
            let _done = done.send(());
        });
        observe_started.recv_timeout(std::time::Duration::from_secs(2))?;
        drop(handle);
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((16, 1)));
        release.send(())?;
        observe_done.recv_timeout(std::time::Duration::from_secs(2))?;
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((0, 0)));
        Ok(())
    }

    #[test]
    fn failed_reaping_preserves_the_process_session_and_worker_credits()
    -> Result<(), Box<dyn std::error::Error>> {
        let budget = atlas_media_protocol::lease_transport::TransportBudget::default();
        let root = tempfile::tempdir()?;
        let session = super::create_lease_session(root.path(), 1)?;
        let directory = session.directory.clone();
        let mut process = Some((budget.try_reserve(16).ok_or("missing reservation")?, session));
        let result = super::take_after_reaping(&mut process, |_| Err("injected wait failure".to_owned()));
        assert!(result.is_err());
        assert!(process.is_some());
        assert!(directory.exists());
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((32, 1)));
        let (_, session) =
            super::take_after_reaping(&mut process, |_| Ok(()))?.ok_or("missing retained process")?;
        super::cleanup_lease_session(session)?;
        assert!(!directory.exists());
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((0, 0)));
        Ok(())
    }

    #[test]
    fn session_cleanup_waits_for_the_last_file_reader() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let session = super::create_lease_session(root.path(), 1)?;
        let directory = session.directory.clone();
        let reader = std::sync::Arc::clone(&session);
        super::cleanup_lease_session(session)?;
        assert!(directory.exists());
        assert_eq!(super::prune_orphaned_lease_sessions(root.path())?, 0);
        drop(reader);
        assert!(!directory.exists());
        Ok(())
    }
}
