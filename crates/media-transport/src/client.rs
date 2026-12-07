//! The host's side: it starts the worker, grants leases, and is answerable for every region name.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use decoded_image::DecodedImage;

use crate::TransportError;
use crate::protocol::{Command, Event, Lease, PROTOCOL_VERSION};
use crate::region::{ImageRegion, RegionName, SLOTS, remove_session};

/// The decode worker's executable.
const WORKER_NAME: &str = "infinite-viewer-decode-worker";
/// How long a worker may take to say it is ready, and to leave after a shutdown.
const WORKER_GRACE: Duration = Duration::from_secs(5);
const EXIT_POLL: Duration = Duration::from_millis(10);

/// How a [`DecodeClient`] runs.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    /// The decode worker's executable.
    pub worker: PathBuf,
    /// Extra arguments for the worker.
    pub worker_arguments: Vec<String>,
    /// How long a decode may take before its lease expires. Generous: 100 MP files take seconds.
    pub lease_timeout: Duration,
    /// How long a decode may wait for a free slot.
    pub slot_timeout: Duration,
    /// The largest image the worker will decode.
    pub max_pixels: u64,
    /// Where the session is recorded while it runs, so that the next start can remove what a crash of both
    /// processes left behind.
    pub session_file: Option<PathBuf>,
}

impl ClientOptions {
    /// The worker installed beside the running executable, where packaging puts it.
    ///
    /// # Errors
    ///
    /// Returns [`TransportError::Spawn`] when the executable's path is unknown.
    pub fn beside_executable() -> Result<Self, TransportError> {
        let executable = std::env::current_exe().map_err(TransportError::Spawn)?;
        Ok(Self::new(executable.with_file_name(WORKER_NAME)))
    }

    #[must_use]
    pub const fn new(worker: PathBuf) -> Self {
        Self {
            worker,
            worker_arguments: Vec::new(),
            lease_timeout: Duration::from_mins(2),
            slot_timeout: Duration::from_mins(2),
            max_pixels: 250_000_000,
            session_file: None,
        }
    }
}

/// What a slot's holder waits for.
type Outcome = Result<u64, TransportError>;

/// A lease in flight.
struct Grant {
    lease: Lease,
    job: u64,
    answer: SyncSender<Outcome>,
    /// The holder gave the decode up and left. The slot stays taken until the worker answers for this job: only
    /// then is it certain that the worker writes nothing more under the slot's name.
    abandoned: bool,
}

/// A way to give a decode up ([`DecodeClient::decode_unless`]). Cloning shares it. It serves one decode at a time.
#[derive(Clone, Default)]
pub struct Cancellation(Arc<CancellationState>);

#[derive(Default)]
struct CancellationState {
    cancelled: AtomicBool,
    /// The decode in flight, while there is one.
    target: Mutex<Option<Target>>,
}

struct Target {
    shared: Weak<Shared>,
    lease: Lease,
    job: u64,
}

impl Cancellation {
    /// Gives the decode up. The call that waits for it answers [`TransportError::Cancelled`] at once, unless the
    /// worker's answer had already arrived; the worker is told, and stops as soon as it can. A decode started
    /// with this cancellation afterwards is given up before it is asked of the worker.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
        self.abandon_target();
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    fn target(&self) -> MutexGuard<'_, Option<Target>> {
        self.0.target.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn abandon_target(&self) {
        let target = self.target().take();
        if let Some(target) = target
            && let Some(shared) = target.shared.upgrade()
        {
            shared.abandon(target.lease, target.job);
        }
    }
}

impl std::fmt::Debug for Cancellation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Cancellation")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

#[derive(Default)]
struct State {
    slots: [Option<Grant>; SLOTS as usize],
    next_generation: u64,
    next_job: u64,
    exited: bool,
    /// The host stopped the worker itself ([`DecodeClient::stop_given_up`]): no file is at fault.
    killed: bool,
}

/// What became of the decodes that were given up ([`DecodeClient::stop_given_up`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GivenUp {
    /// None was in flight.
    Nothing,
    /// The worker stopped them all in time.
    Stopped,
    /// The worker still runs one, beside a decode that is wanted: it is left alone.
    Busy,
    /// The worker still ran one, and nothing else: it was killed. This client is over; start another.
    Killed,
}

struct Shared {
    session: u64,
    state: Mutex<State>,
    freed: Condvar,
    stdin: Mutex<Option<ChildStdin>>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the first free slot, waiting for one up to `timeout`.
    fn acquire(
        &self,
        timeout: Duration,
    ) -> Result<(usize, Lease, u64, mpsc::Receiver<Outcome>), TransportError> {
        let deadline = Instant::now() + timeout;
        let mut state = self.state();
        loop {
            if state.exited {
                return Err(if state.killed {
                    TransportError::WorkerStopped
                } else {
                    TransportError::WorkerExited
                });
            }
            if let Some(index) = state.slots.iter().position(Option::is_none) {
                state.next_generation += 1;
                state.next_job += 1;
                let lease = Lease {
                    slot: u8::try_from(index).unwrap_or(0),
                    generation: state.next_generation,
                };
                let job = state.next_job;
                let (answer, outcome) = mpsc::sync_channel(1);
                state.slots[index] = Some(Grant {
                    lease,
                    job,
                    answer,
                    abandoned: false,
                });
                return Ok((index, lease, job, outcome));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(TransportError::NoFreeSlot);
            }
            state = self
                .freed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Ends a lease. Its generation is dead from here on, whatever the worker still sends. A lease whose decode
    /// was given up stays until the worker answers ([`Self::deliver`]).
    fn release(&self, index: usize, generation: u64) {
        let mut state = self.state();
        if state.slots[index]
            .as_ref()
            .is_some_and(|grant| grant.lease.generation == generation && !grant.abandoned)
        {
            state.slots[index] = None;
        }
        drop(state);
        self.freed.notify_all();
    }

    /// Gives the decode of `lease` up: its holder is answered [`TransportError::Cancelled`] and the worker is told.
    /// Nothing happens when the worker's answer is already there, or the lease is over.
    fn abandon(&self, lease: Lease, job: u64) {
        let mut state = self.state();
        let abandoned = match state.slots.get_mut(usize::from(lease.slot)) {
            Some(Some(grant)) if grant.lease == lease && grant.job == job && !grant.abandoned => {
                // A full channel holds the worker's answer: the decode was faster than its cancellation.
                grant.abandoned = grant.answer.try_send(Err(TransportError::Cancelled)).is_ok();
                grant.abandoned
            }
            _ => false,
        };
        drop(state);
        if abandoned {
            // A worker that cannot be told is gone, and `worker_exited` then ends every lease.
            let _ = self.send(&Command::Cancel { job });
        }
    }

    fn deliver(&self, lease: Lease, job: u64, outcome: Outcome) {
        let mut state = self.state();
        let index = usize::from(lease.slot);
        match state.slots.get(index) {
            Some(Some(grant)) if grant.lease == lease && grant.job == job && grant.abandoned => {
                // The worker is done with a decode that was given up: whatever it published is removed, and the
                // slot is free again.
                state.slots[index] = None;
                drop(state);
                crate::region::remove_slot(self.session, lease.slot);
                self.freed.notify_all();
            }
            Some(Some(grant)) if grant.lease == lease && grant.job == job => {
                // The holder may have just given up: nothing is waiting then, and it cleans up.
                let _ = grant.answer.try_send(outcome);
            }
            // A lease that expired: its generation is dead. The slot's name is removed if nobody holds the slot now;
            // otherwise it belongs to the new holder, and the worker replaces it for that lease.
            Some(None) => {
                tracing::debug!(slot = lease.slot, "answer for an expired lease");
                crate::region::remove_slot(self.session, lease.slot);
            }
            _ => tracing::debug!(slot = lease.slot, "answer for an expired lease, slot in use"),
        }
    }

    fn send(&self, command: &Command) -> Result<(), TransportError> {
        let mut line = serde_json::to_vec(command).map_err(|e| TransportError::Protocol(e.to_string()))?;
        line.push(b'\n');
        let mut guard = self.stdin.lock().unwrap_or_else(PoisonError::into_inner);
        let stdin = guard.as_mut().ok_or(TransportError::WorkerExited)?;
        let written = stdin.write_all(&line).and_then(|()| stdin.flush());
        drop(guard);
        written.map_err(|_| TransportError::WorkerExited)
    }

    /// The worker is gone: nothing it wrote will be claimed.
    fn worker_exited(&self) {
        let mut state = self.state();
        state.exited = true;
        for grant in state.slots.iter().flatten() {
            let _ = grant.answer.try_send(Err(TransportError::WorkerExited));
        }
        // Nothing will answer for the decodes that were given up.
        for slot in &mut state.slots {
            if slot.as_ref().is_some_and(|grant| grant.abandoned) {
                *slot = None;
            }
        }
        drop(state);
        remove_session(self.session);
        self.freed.notify_all();
    }
}

/// The decode worker, as the host sees it. Dropping it stops the worker and removes every region name.
///
/// When the worker dies, every decode answers [`TransportError::WorkerExited`], and a new client starts a new one.
pub struct DecodeClient {
    shared: Arc<Shared>,
    options: ClientOptions,
    child: Mutex<Child>,
    reader: Option<JoinHandle<()>>,
}

impl DecodeClient {
    /// Starts a worker and waits until it is ready.
    ///
    /// # Errors
    ///
    /// Returns [`TransportError::Spawn`] when it cannot start, and [`TransportError::Protocol`] or
    /// [`TransportError::WorkerExited`] when it does not greet with this session and protocol.
    pub fn spawn(options: ClientOptions) -> Result<Self, TransportError> {
        sweep_previous(options.session_file.as_deref());
        let session = new_session();
        if let Some(file) = &options.session_file {
            // Without this record a double crash leaks until reboot, which is no reason to refuse to decode.
            if let Err(error) = std::fs::write(file, format!("{session:016x}")) {
                tracing::warn!(%error, "the session file could not be written");
            }
        }
        let mut child = Process::new(&options.worker)
            .arg("--session")
            .arg(format!("{session:016x}"))
            .args(&options.worker_arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(TransportError::Spawn)?;
        let stdin = child.stdin.take().ok_or(TransportError::WorkerExited)?;
        let stdout = child.stdout.take().ok_or(TransportError::WorkerExited)?;
        let shared = Arc::new(Shared {
            session,
            state: Mutex::default(),
            freed: Condvar::new(),
            stdin: Mutex::new(Some(stdin)),
        });
        let (ready, greeted) = mpsc::sync_channel(1);
        let listener = Arc::clone(&shared);
        let reader = thread::spawn(move || listen(&listener, BufReader::new(stdout), &ready));
        let mut client = Self {
            shared,
            options,
            child: Mutex::new(child),
            reader: Some(reader),
        };
        match greeted.recv_timeout(WORKER_GRACE) {
            Ok(Ok(())) => Ok(client),
            Ok(Err(error)) => Err(error),
            Err(_) => {
                client.stop();
                Err(TransportError::WorkerExited)
            }
        }
    }

    /// Decodes `path` in the worker. Blocks the calling thread; the image reads its samples in shared memory.
    ///
    /// # Errors
    ///
    /// Returns [`TransportError::Decode`] when the file cannot be decoded, [`TransportError::WorkerExited`] when the
    /// worker died, [`TransportError::LeaseExpired`] when it took too long, and any failure of the region's checks.
    pub fn decode(&self, path: &Path) -> Result<DecodedImage, TransportError> {
        self.decode_unless(path, &Cancellation::default())
    }

    /// [`Self::decode`], which `cancellation` may give up from another thread.
    ///
    /// # Errors
    ///
    /// As [`Self::decode`], and [`TransportError::Cancelled`] when the decode was given up: this call then answers
    /// at once, without waiting for the worker to stop.
    pub fn decode_unless(
        &self,
        path: &Path,
        cancellation: &Cancellation,
    ) -> Result<DecodedImage, TransportError> {
        self.decode_with_options(path, None, cancellation)
    }

    /// Decodes a thumbnail of `path` (longest edge at most `max_edge` px) in the worker.
    ///
    /// # Errors
    ///
    /// As [`Self::decode_unless`].
    pub fn decode_thumbnail_unless(
        &self,
        path: &Path,
        max_edge: u32,
        cancellation: &Cancellation,
    ) -> Result<DecodedImage, TransportError> {
        self.decode_with_options(path, Some(max_edge.max(1)), cancellation)
    }

    fn decode_with_options(
        &self,
        path: &Path,
        max_edge: Option<u32>,
        cancellation: &Cancellation,
    ) -> Result<DecodedImage, TransportError> {
        if cancellation.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let (index, lease, job, outcome) = self.shared.acquire(self.options.slot_timeout)?;
        let result = self.run(lease, job, path, max_edge, &outcome, cancellation);
        cancellation.target().take();
        self.shared.release(index, lease.generation);
        result
    }

    fn run(
        &self,
        lease: Lease,
        job: u64,
        path: &Path,
        max_edge: Option<u32>,
        outcome: &mpsc::Receiver<Outcome>,
        cancellation: &Cancellation,
    ) -> Result<DecodedImage, TransportError> {
        let name = RegionName::new(self.shared.session, lease.slot);
        self.send(&Command::Decode {
            job,
            lease,
            path: path.to_owned(),
            max_pixels: self.options.max_pixels,
            max_edge,
        })?;
        // The worker knows the job from here on: giving it up now tells the worker, which answers for it.
        *cancellation.target() = Some(Target {
            shared: Arc::downgrade(&self.shared),
            lease,
            job,
        });
        if cancellation.is_cancelled() {
            // Given up while the command was on its way: `cancel` found nothing to abandon then.
            cancellation.abandon_target();
        }
        match outcome.recv_timeout(self.options.lease_timeout) {
            Ok(Ok(byte_len)) => {
                ImageRegion::open(&name, self.shared.session, lease.generation, byte_len)?.into_image()
            }
            Ok(Err(error)) => Err(error),
            Err(RecvTimeoutError::Timeout) => {
                crate::region::remove_slot(self.shared.session, lease.slot);
                Err(TransportError::LeaseExpired)
            }
            Err(RecvTimeoutError::Disconnected) => Err(TransportError::WorkerExited),
        }
    }

    fn send(&self, command: &Command) -> Result<(), TransportError> {
        self.shared.send(command)
    }

    /// Whether the worker is still running.
    #[must_use]
    pub fn is_alive(&self) -> bool {
        !self.shared.state().exited
    }

    /// This client's session, which names its regions.
    #[must_use]
    pub fn session(&self) -> u64 {
        self.shared.session
    }

    /// Whether the host stopped this worker itself, to end a decode that was given up.
    #[must_use]
    pub fn was_stopped(&self) -> bool {
        self.shared.state().killed
    }

    /// Waits up to `grace` for the worker to answer for the decodes that were given up. A codec that has started
    /// is not interrupted: when one is still running after `grace` and no wanted decode runs beside it, the
    /// worker is killed, which is what a separate process allows. Every later decode of this client then answers
    /// [`TransportError::WorkerStopped`], and a new client starts a new worker.
    pub fn stop_given_up(&self, grace: Duration) -> GivenUp {
        let deadline = Instant::now() + grace;
        let mut state = self.shared.state();
        let mut waited = false;
        loop {
            if state.exited {
                return if state.killed {
                    GivenUp::Killed
                } else {
                    GivenUp::Nothing
                };
            }
            if !state.slots.iter().flatten().any(|grant| grant.abandoned) {
                return if waited {
                    GivenUp::Stopped
                } else {
                    GivenUp::Nothing
                };
            }
            waited = true;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .shared
                .freed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if state.slots.iter().flatten().any(|grant| !grant.abandoned) {
            return GivenUp::Busy;
        }
        // From here on no lease is granted: nothing wanted can be lost with the worker.
        state.killed = true;
        state.exited = true;
        drop(state);
        self.shared.freed.notify_all();
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = child.kill();
        let _ = child.wait();
        drop(child);
        remove_session(self.shared.session);
        GivenUp::Killed
    }

    fn stop(&mut self) {
        let _ = self.send(&Command::Shutdown);
        drop(
            self.shared
                .stdin
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        let deadline = Instant::now() + WORKER_GRACE;
        let child = self.child.get_mut().unwrap_or_else(PoisonError::into_inner);
        while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
            thread::sleep(EXIT_POLL);
        }
        // Killing what has already exited is harmless, and `wait` reaps it either way.
        let _ = child.kill();
        let _ = child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        remove_session(self.shared.session);
    }
}

impl Drop for DecodeClient {
    fn drop(&mut self) {
        self.stop();
        // Only its own record: the worker that replaced this one may have written the file since.
        if let Some(file) = &self.options.session_file
            && std::fs::read_to_string(file)
                .is_ok_and(|recorded| recorded.trim() == format!("{:016x}", self.shared.session))
        {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Reads the worker's events until its stdout ends, which is how the host learns that it died.
fn listen(
    shared: &Shared,
    stdout: BufReader<std::process::ChildStdout>,
    ready: &SyncSender<Result<(), TransportError>>,
) {
    for line in stdout.lines() {
        let Ok(line) = line else { break };
        match serde_json::from_str::<Event>(&line) {
            Ok(Event::Ready { protocol, session }) => {
                let greeting = if protocol != PROTOCOL_VERSION {
                    Err(TransportError::Protocol(format!("protocol {protocol}")))
                } else if session != shared.session {
                    Err(TransportError::ForeignSession)
                } else {
                    Ok(())
                };
                let _ = ready.try_send(greeting);
            }
            Ok(Event::Decoded { job, lease, byte_len }) => shared.deliver(lease, job, Ok(byte_len)),
            Ok(Event::Failed { job, lease, message }) => {
                shared.deliver(lease, job, Err(TransportError::Decode(message)));
            }
            Ok(Event::Cancelled { job, lease }) => shared.deliver(lease, job, Err(TransportError::Cancelled)),
            // A worker that writes anything else cannot be trusted with the next lease either.
            Err(error) => {
                tracing::warn!(%error, "the worker sent an unreadable event");
                break;
            }
        }
    }
    shared.worker_exited();
}

/// A session that no other client of this machine holds.
fn new_session() -> u64 {
    let (high, low) = uuid::Uuid::new_v4().as_u64_pair();
    high ^ low
}

/// Removes the regions of a session that ended without cleaning up.
fn sweep_previous(file: Option<&Path>) {
    let Some(file) = file else { return };
    let Ok(previous) = std::fs::read_to_string(file) else {
        return;
    };
    if let Ok(session) = u64::from_str_radix(previous.trim(), 16) {
        tracing::info!("removing the regions of a session that did not end cleanly");
        remove_session(session);
    }
}
