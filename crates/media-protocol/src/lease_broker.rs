//! Generation-bound host ownership and independent socket/stdout joins.
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::lease_transport::{
    BudgetReservation, HEADER_BYTES, LeaseFrameHeader, LeaseGrant, TransportBudget, TransportError,
    close_socket, configure_socket, read_interruptible,
};
use crate::{LeaseTransport, MediaJob, MediaJobKind, MediaJobResult, WorkerCommand, WorkerEvent};

const MAX_KNOWN_JOBS: usize = 2_048;
const CAPABILITY_TTL: Duration = Duration::from_secs(30);
type EventSink = Arc<dyn Fn(WorkerEvent) + Send + Sync>;
type CommandSink = Arc<dyn Fn(WorkerCommand) -> bool + Send + Sync>;

pub struct HostLeaseBroker {
    session: Uuid,
    generation: u64,
    budget: TransportBudget,
    state: Mutex<BrokerState>,
    socket: Mutex<Option<TcpStream>>,
    mode: AtomicU8, // 0 negotiating, 1 file, 2 binary
    closed: AtomicBool,
    emit: EventSink,
    command: CommandSink,
}

#[derive(Default)]
struct BrokerState {
    known: HashMap<Uuid, MediaJob>,
    requested: VecDeque<Uuid>,
    slots: HashMap<Uuid, Slot>,
    quarantine: Vec<BudgetReservation>,
    file_readers: HashSet<Uuid>,
}

struct Slot {
    grant: LeaseGrant,
    payload: Option<(LeaseFrameHeader, Vec<u8>)>,
    event: Option<WorkerEvent>,
    reading: bool,
    delivered: bool,
    file_len: Option<u64>,
    abandoned_frame: bool,
    created: Instant,
    guard: Option<BudgetReservation>,
}

pub struct OwnedLeaseBytes {
    pub bytes: Vec<u8>,
    pub guard: BudgetReservation,
}

/// A unique File reader owns its credits and prevents deletion until its bytes are dropped.
pub struct FileReadTicket {
    owner: Arc<HostLeaseBroker>,
    lease_id: Uuid,
    reservation: Option<BudgetReservation>,
}

impl FileReadTicket {
    #[must_use]
    pub const fn is_bounded(&self) -> bool {
        self.reservation.is_some()
    }
}

impl Drop for FileReadTicket {
    fn drop(&mut self) {
        if let Ok(mut state) = self.owner.state.lock() {
            state.file_readers.remove(&self.lease_id);
        }
        if !self.owner.failed() {
            let _sent = (self.owner.command)(WorkerCommand::ReleaseLease {
                lease_id: self.lease_id,
            });
        }
    }
}

impl HostLeaseBroker {
    #[must_use]
    pub fn new(
        session: Uuid,
        generation: u64,
        budget: TransportBudget,
        emit: EventSink,
        command: CommandSink,
    ) -> Arc<Self> {
        Arc::new(Self {
            session,
            generation,
            budget,
            state: Mutex::default(),
            socket: Mutex::default(),
            mode: AtomicU8::new(0),
            closed: AtomicBool::new(false),
            emit,
            command,
        })
    }

    #[must_use]
    pub fn failed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn selected(&self) -> Option<LeaseTransport> {
        if self.failed() {
            return None;
        }
        match self.mode.load(Ordering::Acquire) {
            1 => Some(LeaseTransport::File),
            2 => Some(LeaseTransport::BinaryChannel),
            _ => None,
        }
    }

    pub fn select_file(self: &Arc<Self>) {
        self.mode.store(1, Ordering::Release);
        self.start_maintenance();
    }

    fn start_maintenance(self: &Arc<Self>) {
        let maintenance = Arc::clone(self);
        thread::spawn(move || {
            let mut last_evidence = Instant::now();
            while !maintenance.failed() {
                maintenance.pump();
                if last_evidence.elapsed() >= Duration::from_secs(1) {
                    if let Some(snapshot) = maintenance.budget.snapshot() {
                        crate::lease_metrics::transport_budget(
                            maintenance.session,
                            maintenance.generation,
                            snapshot,
                        );
                    }
                    last_evidence = Instant::now();
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
    }

    /// Starts independent ingress and credit maintenance after authentication.
    /// # Errors
    /// Returns an error if the socket cannot be configured or cloned.
    pub fn select_binary(self: &Arc<Self>, stream: TcpStream) -> Result<(), TransportError> {
        configure_socket(&stream)?;
        let close = stream.try_clone()?;
        *self.socket.lock().map_err(|_| TransportError::Closed)? = Some(close);
        self.mode.store(2, Ordering::Release);
        let reader = Arc::clone(self);
        thread::spawn(move || {
            if reader.receive(stream).is_err() {
                reader.close();
            }
        });
        self.start_maintenance();
        Ok(())
    }

    /// Registers authority before the Submit frame can be observed by the child.
    /// # Errors
    /// Returns an error for duplicate IDs or a saturated bounded registry.
    pub fn register(&self, job: &MediaJob) -> Result<(), TransportError> {
        validate_preview_kind(&job.kind)?;
        if preview_edge(&job.kind).is_none() {
            return Ok(());
        }
        if self.selected().is_none() {
            return Err(TransportError::Closed);
        }
        let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
        if state.known.contains_key(&job.id) {
            return Err(TransportError::InvalidFrame);
        }
        // A newer Submit cannot prove whether an older job already requested credit.
        // Retire authority only after its worker terminal event or complete publication.
        if state.known.len() >= MAX_KNOWN_JOBS {
            return Err(TransportError::ReservationMismatch);
        }
        state.known.insert(job.id, job.clone());
        drop(state);
        Ok(())
    }

    /// Consumes private controls and joins binary results before public delivery.
    /// # Errors
    /// Returns an error for forged, duplicate or inconsistent metadata.
    pub fn event(&self, event: WorkerEvent) -> Result<(), TransportError> {
        match event {
            WorkerEvent::LeaseRequested { job_id } => {
                let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
                if self.selected().is_none()
                    || !state.known.contains_key(&job_id)
                    || state.requested.contains(&job_id)
                    || state.slots.values().any(|slot| slot.grant.job_id == job_id)
                {
                    return Err(TransportError::InvalidFrame);
                }
                state.requested.push_back(job_id);
                drop(state);
                self.pump();
            }
            WorkerEvent::LeaseAbandoned {
                lease_id,
                transferred,
            } => {
                let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
                let Some(slot) = state.slots.get_mut(&lease_id) else {
                    return Ok(());
                };
                if transferred {
                    slot.abandoned_frame = true;
                    if slot.payload.is_some() {
                        state.slots.remove(&lease_id);
                    }
                } else {
                    if slot.reading || slot.payload.is_some() {
                        return Err(TransportError::InvalidFrame);
                    }
                    state.slots.remove(&lease_id);
                }
            }
            WorkerEvent::JobFinished {
                job_id, ref result, ..
            } if result_lease(result).is_some_and(|lease| lease.transport == LeaseTransport::File) => {
                let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
                if state.known.contains_key(&job_id) {
                    if self.selected() != Some(LeaseTransport::File) {
                        return Err(TransportError::InvalidFrame);
                    }
                    let lease = result_lease(result).ok_or(TransportError::InvalidFrame)?;
                    let slot = state
                        .slots
                        .get_mut(&lease.lease_id)
                        .ok_or(TransportError::ReservationMismatch)?;
                    if slot.delivered || slot.reading || slot.abandoned_frame {
                        return Err(TransportError::InvalidFrame);
                    }
                    validate_event(&event, slot)?;
                    slot.guard
                        .as_mut()
                        .ok_or(TransportError::InvalidFrame)?
                        .retain_host_buffer(lease.byte_len)?;
                    slot.file_len = Some(lease.byte_len);
                    slot.delivered = true;
                    slot.created = Instant::now();
                    state.known.remove(&job_id);
                } else if state
                    .slots
                    .contains_key(&result_lease(result).ok_or(TransportError::InvalidFrame)?.lease_id)
                {
                    return Err(TransportError::InvalidFrame);
                }
                drop(state);
                (self.emit)(event);
            }
            WorkerEvent::JobFinished { ref result, .. }
                if result_lease(result)
                    .is_some_and(|lease| lease.transport == LeaseTransport::BinaryChannel) =>
            {
                let lease = result_lease(result).ok_or(TransportError::InvalidFrame)?;
                let lease_id = lease.lease_id;
                let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
                let slot = state
                    .slots
                    .get_mut(&lease_id)
                    .ok_or(TransportError::InvalidFrame)?;
                if slot.event.is_some() || slot.delivered || slot.abandoned_frame {
                    return Err(TransportError::InvalidFrame);
                }
                if self.selected() != Some(LeaseTransport::BinaryChannel) {
                    return Err(TransportError::InvalidFrame);
                }
                validate_event(&event, slot)?;
                slot.event = Some(event);
                let ready = complete(slot)?;
                if let Some(WorkerEvent::JobFinished { job_id, .. }) = &ready {
                    state.known.remove(job_id);
                }
                drop(state);
                if let Some(ready) = ready {
                    (self.emit)(ready);
                }
            }
            terminal @ (WorkerEvent::JobCancelled { .. } | WorkerEvent::JobFailed { .. }) => {
                let job_id = match &terminal {
                    WorkerEvent::JobCancelled { job_id } | WorkerEvent::JobFailed { job_id, .. } => *job_id,
                    _ => return Err(TransportError::InvalidFrame),
                };
                let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
                state.known.remove(&job_id);
                state.requested.retain(|id| *id != job_id);
                // A cancelled writer reports LeaseAbandoned first. A completed frame must
                // still be drained, even when stdout overtakes its last socket bytes.
                state
                    .slots
                    .retain(|_, slot| slot.grant.job_id != job_id || slot.abandoned_frame);
                drop(state);
                (self.emit)(terminal);
            }
            other => {
                if let WorkerEvent::JobFinished { job_id, .. } = &other {
                    let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
                    if state.known.remove(job_id).is_some() {
                        return Err(TransportError::InvalidFrame);
                    }
                }
                (self.emit)(other);
            }
        }
        Ok(())
    }

    /// Transfers a complete buffer and its credits exactly once to the native consumer.
    /// # Errors
    /// Returns an error for stale, incomplete, cancelled or already consumed capabilities.
    pub fn take(&self, lease_id: Uuid, expected: u64) -> Result<OwnedLeaseBytes, TransportError> {
        if self.failed() {
            return Err(TransportError::Closed);
        }
        let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
        let slot = state
            .slots
            .get(&lease_id)
            .ok_or(TransportError::ReservationMismatch)?;
        if !slot.delivered
            || slot.abandoned_frame
            || slot.grant.generation != self.generation
            || slot
                .payload
                .as_ref()
                .is_none_or(|(header, _)| header.byte_len != expected)
        {
            return Err(TransportError::ReservationMismatch);
        }
        let mut slot = state
            .slots
            .remove(&lease_id)
            .ok_or(TransportError::ReservationMismatch)?;
        drop(state);
        let (_, bytes) = slot.payload.take().ok_or(TransportError::ReservationMismatch)?;
        let guard = slot.guard.take().ok_or(TransportError::ReservationMismatch)?;
        Ok(OwnedLeaseBytes { bytes, guard })
    }

    /// Claims File before allocation; legacy full images carry no preview reservation.
    /// # Errors
    /// Rejects duplicate, stale, missing or incorrectly classified preview capabilities.
    pub fn take_file(
        self: &Arc<Self>,
        lease_id: Uuid,
        expected: u64,
        bounded: bool,
    ) -> Result<FileReadTicket, TransportError> {
        if self.failed() {
            return Err(TransportError::Closed);
        }
        let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
        if state.file_readers.contains(&lease_id) {
            return Err(TransportError::ReservationMismatch);
        }
        let reservation = if bounded {
            let slot = state
                .slots
                .get(&lease_id)
                .ok_or(TransportError::ReservationMismatch)?;
            if !slot.delivered || slot.file_len != Some(expected) || slot.grant.generation != self.generation
            {
                return Err(TransportError::ReservationMismatch);
            }
            state
                .slots
                .remove(&lease_id)
                .and_then(|mut slot| slot.guard.take())
                .ok_or(TransportError::ReservationMismatch)
                .map(Some)?
        } else {
            if state.slots.contains_key(&lease_id) {
                return Err(TransportError::ReservationMismatch);
            }
            None
        };
        state.file_readers.insert(lease_id);
        drop(state);
        Ok(FileReadTicket {
            owner: Arc::clone(self),
            lease_id,
            reservation,
        })
    }

    pub fn release(&self, lease_id: Uuid) {
        if let Ok(mut state) = self.state.lock() {
            if state.file_readers.contains(&lease_id) {
                return;
            }
            if state.slots.get(&lease_id).is_some_and(|slot| !slot.delivered) {
                return;
            }
            state.slots.remove(&lease_id);
        }
        if !self.failed() {
            let _sent = (self.command)(WorkerCommand::ReleaseLease { lease_id });
        }
    }

    /// Invalidates ingress immediately; credits remain quarantined until child reaping.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        if let Ok(socket) = self.socket.lock()
            && let Some(socket) = socket.as_ref()
        {
            close_socket(socket);
        }
    }

    /// Call only after kill/wait proves the child no longer owns decoded buffers.
    pub fn child_reaped(&self) {
        self.close();
        if let Ok(mut state) = self.state.lock() {
            state.known.clear();
            state.requested.clear();
            state.slots.clear();
            state.quarantine.clear();
        }
    }

    fn pump(&self) {
        if self.failed() {
            return;
        }
        let mut commands = Vec::new();
        if let Ok(mut state) = self.state.lock() {
            let expired: Vec<_> = state
                .slots
                .iter()
                .filter(|(_, slot)| slot.created.elapsed() >= CAPABILITY_TTL)
                .map(|(id, slot)| (*id, slot.delivered))
                .collect();
            for (id, delivered) in expired {
                if delivered {
                    state.slots.remove(&id);
                    commands.push(WorkerCommand::ReleaseLease { lease_id: id });
                } else {
                    drop(state);
                    self.close();
                    return;
                }
            }
            while let Some(job_id) = state.requested.front().copied() {
                let Some(job) = state.known.get(&job_id) else {
                    state.requested.pop_front();
                    continue;
                };
                let Some(edge) = preview_edge(&job.kind) else {
                    drop(state);
                    self.close();
                    return;
                };
                let max_byte_len = u64::from(edge) * u64::from(edge) * 4;
                let Some(guard) = self.budget.try_reserve(max_byte_len) else {
                    break;
                };
                let grant = LeaseGrant {
                    session_id: self.session,
                    generation: self.generation,
                    job_id,
                    asset_id: job.asset_id,
                    lease_id: Uuid::new_v4(),
                    reservation_id: Uuid::new_v4(),
                    max_byte_len,
                    max_edge: edge,
                };
                state.requested.pop_front();
                state.slots.insert(
                    grant.lease_id,
                    Slot {
                        grant: grant.clone(),
                        guard: Some(guard),
                        payload: None,
                        event: None,
                        reading: false,
                        delivered: false,
                        file_len: None,
                        abandoned_frame: false,
                        created: Instant::now(),
                    },
                );
                commands.push(WorkerCommand::GrantLease { grant });
            }
        } else {
            self.close();
            return;
        }
        for command in commands {
            if !(self.command)(command) {
                self.close();
                return;
            }
        }
    }

    fn receive(&self, mut stream: TcpStream) -> Result<(), TransportError> {
        loop {
            let mut encoded = [0; HEADER_BYTES];
            read_interruptible(&mut stream, &mut encoded, &self.closed, true)?;
            let header = LeaseFrameHeader::decode(&encoded)?;
            let guard = {
                let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
                let slot = state
                    .slots
                    .get_mut(&header.lease_id)
                    .ok_or(TransportError::ReservationMismatch)?;
                header.validate_grant(&slot.grant)?;
                if slot.reading || slot.payload.is_some() {
                    return Err(TransportError::InvalidFrame);
                }
                slot.reading = true;
                let guard = slot.guard.take().ok_or(TransportError::ReservationMismatch)?;
                drop(state);
                guard
            };
            let mut bytes = Vec::new();
            let length = usize::try_from(header.byte_len).map_err(|_| TransportError::Allocation)?;
            let received = bytes
                .try_reserve_exact(length)
                .map_err(|_| TransportError::Allocation)
                .and_then(|()| {
                    bytes.resize(length, 0);
                    read_interruptible(&mut stream, &mut bytes, &self.closed, false)
                });
            if let Err(error) = received {
                drop(bytes);
                // The worker can still be alive. Do not credit memory before the supervisor reaps it.
                if let Ok(mut state) = self.state.lock() {
                    state.quarantine.push(guard);
                }
                return Err(error);
            }
            let mut state = self.state.lock().map_err(|_| TransportError::Closed)?;
            if self.failed() {
                drop(bytes);
                // After reaping, there are no worker owners; otherwise keep the in-flight charge.
                if state.slots.contains_key(&header.lease_id) {
                    state.quarantine.push(guard);
                }
                return Err(TransportError::Closed);
            }
            let slot = state
                .slots
                .get_mut(&header.lease_id)
                .ok_or(TransportError::ReservationMismatch)?;
            if slot.abandoned_frame {
                drop(bytes);
                state.slots.remove(&header.lease_id);
                drop(guard);
                continue;
            }
            slot.guard = Some(guard);
            slot.payload = Some((header, bytes));
            let ready = complete(slot)?;
            if let Some(WorkerEvent::JobFinished { job_id, .. }) = &ready {
                state.known.remove(job_id);
            }
            drop(state);
            if let Some(ready) = ready {
                (self.emit)(ready);
            }
        }
    }
}

/// # Errors
/// Invalid bounded requests cannot escape into the legacy image category.
pub fn validate_preview_kind(kind: &MediaJobKind) -> Result<(), TransportError> {
    if matches!(
        kind,
        MediaJobKind::DecodePreview { .. }
            | MediaJobKind::ExtractEmbeddedPreview { .. }
            | MediaJobKind::BuildLod { .. }
    ) && preview_edge(kind).is_none()
    {
        return Err(TransportError::InvalidFrame);
    }
    Ok(())
}

#[must_use]
pub fn preview_edge(kind: &MediaJobKind) -> Option<u16> {
    match kind {
        MediaJobKind::DecodePreview { max_edge } | MediaJobKind::ExtractEmbeddedPreview { max_edge }
            if (1..=4096).contains(max_edge) =>
        {
            Some(*max_edge)
        }
        MediaJobKind::BuildLod { edge } if (1..=4096).contains(edge) => Some(*edge),
        _ => None,
    }
}

const fn result_lease(result: &MediaJobResult) -> Option<&crate::BufferLease> {
    match result {
        MediaJobResult::Preview { lease, .. } => Some(lease),
        _ => None,
    }
}

fn validate_event(event: &WorkerEvent, slot: &Slot) -> Result<(), TransportError> {
    let WorkerEvent::JobFinished {
        job_id,
        asset_id,
        result: MediaJobResult::Preview { image, lease, .. },
    } = event
    else {
        return Err(TransportError::InvalidFrame);
    };
    if *job_id != slot.grant.job_id
        || *asset_id != slot.grant.asset_id
        || lease.lease_id != slot.grant.lease_id
        || lease.byte_len > slot.grant.max_byte_len
        || crate::lease_transport::preview_byte_len(image.width, image.height, image.stride_bytes)?
            != lease.byte_len
        || image.width > u32::from(slot.grant.max_edge)
        || image.height > u32::from(slot.grant.max_edge)
    {
        return Err(TransportError::ReservationMismatch);
    }
    if let Some((header, _)) = &slot.payload
        && (header.width != image.width
            || header.height != image.height
            || header.stride_bytes != image.stride_bytes
            || header.byte_len != lease.byte_len)
    {
        return Err(TransportError::ReservationMismatch);
    }
    Ok(())
}

fn complete(slot: &mut Slot) -> Result<Option<WorkerEvent>, TransportError> {
    if slot.delivered || slot.event.is_none() || slot.payload.is_none() {
        return Ok(None);
    }
    let event = slot.event.as_ref().ok_or(TransportError::InvalidFrame)?;
    validate_event(event, slot)?;
    let bytes = slot
        .payload
        .as_ref()
        .ok_or(TransportError::InvalidFrame)?
        .1
        .capacity();
    let bytes = u64::try_from(bytes).map_err(|_| TransportError::Allocation)?;
    slot.guard
        .as_mut()
        .ok_or(TransportError::InvalidFrame)?
        .retain_host_buffer(bytes)?;
    slot.delivered = true;
    slot.created = Instant::now();
    Ok(slot.event.take())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BufferLease, ColorSpace, ImageBufferDescriptor, ImageMetadata, JobPriority, MediaSource, PixelFormat,
    };
    use std::io::Write;
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::mpsc::{self, Receiver};

    struct Fixture {
        broker: Arc<HostLeaseBroker>,
        worker: TcpStream,
        events: Receiver<WorkerEvent>,
        commands: Receiver<WorkerCommand>,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            self.broker.child_reaped();
        }
    }
    fn fixture(budget: TransportBudget) -> Result<Fixture, Box<dyn std::error::Error>> {
        let (emit, events) = mpsc::channel();
        let (send, commands) = mpsc::channel();
        let broker = HostLeaseBroker::new(
            Uuid::new_v4(),
            1,
            budget,
            Arc::new(move |event| {
                let _sent = emit.send(event);
            }),
            Arc::new(move |command| send.send(command).is_ok()),
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let worker = TcpStream::connect(listener.local_addr()?)?;
        let (host, _) = listener.accept()?;
        broker.select_binary(host)?;
        Ok(Fixture {
            broker,
            worker,
            events,
            commands,
        })
    }
    fn job(edge: u16) -> Result<MediaJob, Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join("synthetic-source.png");
        Ok(MediaJob {
            id: Uuid::new_v4(),
            asset_id: Uuid::new_v4(),
            geometry_revision: 0,
            source: MediaSource::from_absolute_path(&path, None, None, None)?,
            priority: JobPriority::Visible,
            kind: MediaJobKind::DecodePreview { max_edge: edge },
        })
    }
    fn reserve(f: &Fixture, edge: u16) -> Result<LeaseGrant, Box<dyn std::error::Error>> {
        let job = job(edge)?;
        f.broker.register(&job)?;
        f.broker.event(WorkerEvent::LeaseRequested { job_id: job.id })?;
        match f.commands.recv_timeout(Duration::from_secs(2))? {
            WorkerCommand::GrantLease { grant } => Ok(grant),
            _ => Err("expected a lease grant".into()),
        }
    }
    fn header(grant: &LeaseGrant) -> LeaseFrameHeader {
        LeaseFrameHeader {
            session_id: grant.session_id,
            generation: grant.generation,
            job_id: grant.job_id,
            asset_id: grant.asset_id,
            lease_id: grant.lease_id,
            reservation_id: grant.reservation_id,
            byte_len: 16,
            width: 2,
            height: 2,
            stride_bytes: 8,
            started_us: 1,
        }
    }
    fn metadata(grant: &LeaseGrant) -> WorkerEvent {
        WorkerEvent::JobFinished {
            job_id: grant.job_id,
            asset_id: grant.asset_id,
            result: MediaJobResult::Preview {
                metadata: ImageMetadata {
                    media_type: "image/png".to_owned(),
                    source_width: 2,
                    source_height: 2,
                    display_width: 2,
                    display_height: 2,
                    orientation: 1,
                    byte_size: 100,
                    modified_at_ms: None,
                },
                image: ImageBufferDescriptor {
                    width: 2,
                    height: 2,
                    stride_bytes: 8,
                    pixel_format: PixelFormat::Rgba8Unorm,
                    color_space: ColorSpace::Srgb,
                    content_hash: "content-identity".to_owned(),
                },
                lease: BufferLease {
                    lease_id: grant.lease_id,
                    byte_len: 16,
                    mapping_name: String::new(),
                    transport: LeaseTransport::BinaryChannel,
                },
            },
        }
    }
    fn send_frame(f: &mut Fixture, grant: &LeaseGrant) -> Result<(), Box<dyn std::error::Error>> {
        f.worker.write_all(&header(grant).encode())?;
        f.worker.write_all(&[7; 16])?;
        Ok(())
    }
    fn wait_for(mut condition: impl FnMut() -> bool) -> Result<(), Box<dyn std::error::Error>> {
        let started = Instant::now();
        while !condition() {
            if started.elapsed() > Duration::from_secs(2) {
                return Err("condition did not complete".into());
            }
            thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
    #[test]
    fn joins_both_arrival_orders_and_keeps_credits_with_the_consumer()
    -> Result<(), Box<dyn std::error::Error>> {
        for metadata_first in [true, false] {
            let budget = TransportBudget::default();
            let mut f = fixture(budget.clone())?;
            let grant = reserve(&f, 2)?;
            if metadata_first {
                f.broker.event(metadata(&grant))?;
            } else {
                send_frame(&mut f, &grant)?;
                wait_for(|| {
                    f.broker
                        .state
                        .lock()
                        .is_ok_and(|s| s.slots.get(&grant.lease_id).is_some_and(|s| s.payload.is_some()))
                })?;
            }
            assert!(f.events.try_recv().is_err());
            if metadata_first {
                send_frame(&mut f, &grant)?;
            } else {
                f.broker.event(metadata(&grant))?;
            }
            assert!(matches!(
                f.events.recv_timeout(Duration::from_secs(2))?,
                WorkerEvent::JobFinished { .. }
            ));
            let owned = f.broker.take(grant.lease_id, 16)?;
            assert_eq!(owned.bytes, vec![7; 16]);
            assert!(f.broker.take(grant.lease_id, 16).is_err());
            f.broker.release(grant.lease_id);
            f.broker.child_reaped();
            assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((16, 1)));
            drop(owned);
            assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((0, 0)));
        }
        Ok(())
    }
    #[test]
    fn truncated_payload_quarantines_credits_until_child_reaping() -> Result<(), Box<dyn std::error::Error>> {
        let budget = TransportBudget::default();
        let mut f = fixture(budget.clone())?;
        let grant = reserve(&f, 2)?;
        f.broker.event(metadata(&grant))?;
        f.worker.write_all(&header(&grant).encode())?;
        f.worker.write_all(&[7; 3])?;
        close_socket(&f.worker);
        wait_for(|| f.broker.failed())?;
        assert!(f.events.try_recv().is_err());
        assert!(f.broker.take(grant.lease_id, 16).is_err());
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((32, 1)));
        f.broker.child_reaped();
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((0, 0)));
        Ok(())
    }
    #[test]
    fn rejects_stale_or_cross_instance_headers_without_allocation() -> Result<(), Box<dyn std::error::Error>>
    {
        for cross_instance in [false, true] {
            let mut f = fixture(TransportBudget::default())?;
            let grant = reserve(&f, 2)?;
            let mut stale = header(&grant);
            if cross_instance {
                stale.session_id = Uuid::new_v4();
            } else {
                stale.generation += 1;
            }
            f.worker.write_all(&stale.encode())?;
            wait_for(|| f.broker.failed())?;
            assert!(f.events.try_recv().is_err());
            assert!(f.broker.take(grant.lease_id, 16).is_err());
        }
        Ok(())
    }
    #[test]
    fn cancellation_drains_an_already_transmitted_frame_before_releasing_memory()
    -> Result<(), Box<dyn std::error::Error>> {
        let budget = TransportBudget::default();
        let mut f = fixture(budget.clone())?;
        let grant = reserve(&f, 2)?;
        f.broker.event(WorkerEvent::LeaseAbandoned {
            lease_id: grant.lease_id,
            transferred: true,
        })?;
        f.broker
            .event(WorkerEvent::JobCancelled { job_id: grant.job_id })?;
        assert_eq!(budget.snapshot().map(|s| s.0), Some(32));
        send_frame(&mut f, &grant)?;
        wait_for(|| budget.snapshot().is_some_and(|s| s.0 == 0))?;
        assert!(!f.broker.failed());
        assert!(matches!(f.events.try_recv()?, WorkerEvent::JobCancelled { .. }));
        assert!(f.events.try_recv().is_err());
        Ok(())
    }
    #[test]
    fn pressure_waits_without_blocking_controls_and_resumes_after_credit_release()
    -> Result<(), Box<dyn std::error::Error>> {
        let budget = TransportBudget::default();
        let old = budget
            .try_reserve(crate::lease_transport::MAX_LEASE_BYTES)
            .ok_or("missing credit")?;
        let old2 = budget
            .try_reserve(crate::lease_transport::MAX_LEASE_BYTES)
            .ok_or("missing credit")?;
        let f = fixture(budget)?;
        let queued = job(2)?;
        f.broker.register(&queued)?;
        f.broker
            .event(WorkerEvent::LeaseRequested { job_id: queued.id })?;
        assert!(f.commands.try_recv().is_err());
        f.broker.event(WorkerEvent::Pong { nonce: 99 })?;
        assert!(matches!(
            f.events.recv_timeout(Duration::from_secs(1))?,
            WorkerEvent::Pong { nonce: 99 }
        ));
        drop(old);
        assert!(matches!(
            f.commands.recv_timeout(Duration::from_secs(1))?,
            WorkerCommand::GrantLease { .. }
        ));
        drop(old2);
        Ok(())
    }
    #[test]
    fn cancelled_request_tolerates_a_late_grant_abandonment() -> Result<(), Box<dyn std::error::Error>> {
        let budget = TransportBudget::default();
        let f = fixture(budget.clone())?;
        let grant = reserve(&f, 2)?;
        f.broker
            .event(WorkerEvent::JobCancelled { job_id: grant.job_id })?;
        f.broker.event(WorkerEvent::LeaseAbandoned {
            lease_id: grant.lease_id,
            transferred: false,
        })?;
        assert!(!f.broker.failed());
        assert_eq!(budget.snapshot().map(|snapshot| snapshot.0), Some(0));
        Ok(())
    }

    #[test]
    fn refuses_silent_file_substitution_for_an_issued_binary_job() -> Result<(), Box<dyn std::error::Error>> {
        let f = fixture(TransportBudget::default())?;
        let grant = reserve(&f, 2)?;
        let mut event = metadata(&grant);
        if let WorkerEvent::JobFinished {
            result: MediaJobResult::Preview { lease, .. },
            ..
        } = &mut event
        {
            lease.transport = LeaseTransport::File;
        }
        assert!(f.broker.event(event).is_err());
        assert!(f.events.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn partial_frame_child_process_helper() -> Result<(), Box<dyn std::error::Error>> {
        let Ok(configuration) = std::env::var("IV_LEASE_TEST_CHILD_GRANT") else {
            return Ok(());
        };
        let grant: LeaseGrant = serde_json::from_str(&configuration)?;
        let port: u16 = std::env::var("IV_LEASE_TEST_CHILD_PORT")?.parse()?;
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        stream.write_all(&header(&grant).encode())?;
        stream.write_all(&[7; 3])?;
        println!("IV_PARTIAL_FRAME_READY");
        std::io::stdout().flush()?;
        loop {
            thread::park_timeout(Duration::from_secs(1));
        }
    }

    #[test]
    fn child_process_crash_with_an_open_partial_lease_never_publishes_pixels()
    -> Result<(), Box<dyn std::error::Error>> {
        struct ReapedChild {
            child: std::process::Child,
            broker: Arc<HostLeaseBroker>,
        }
        impl Drop for ReapedChild {
            fn drop(&mut self) {
                let _kill = self.child.kill();
                let _wait = self.child.wait();
                self.broker.child_reaped();
            }
        }
        let budget = TransportBudget::default();
        let (emit, events) = mpsc::channel();
        let (send, commands) = mpsc::channel();
        let broker = HostLeaseBroker::new(
            Uuid::new_v4(),
            1,
            budget.clone(),
            Arc::new(move |event| {
                let _sent = emit.send(event);
            }),
            Arc::new(move |command| send.send(command).is_ok()),
        );
        broker.mode.store(2, Ordering::Release);
        let job = job(2)?;
        broker.register(&job)?;
        broker.event(WorkerEvent::LeaseRequested { job_id: job.id })?;
        let WorkerCommand::GrantLease { grant } = commands.recv_timeout(Duration::from_secs(2))? else {
            return Err("expected grant".into());
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let child = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "lease_broker::tests::partial_frame_child_process_helper",
                "--nocapture",
            ])
            .env("IV_LEASE_TEST_CHILD_GRANT", serde_json::to_string(&grant)?)
            .env(
                "IV_LEASE_TEST_CHILD_PORT",
                listener.local_addr()?.port().to_string(),
            )
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let mut owned = ReapedChild {
            child,
            broker: Arc::clone(&broker),
        };
        let stdout = owned.child.stdout.take().ok_or("missing child stdout")?;
        let (ready, observed) = mpsc::channel();
        thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(stdout).lines() {
                if line.is_ok_and(|line| line.contains("IV_PARTIAL_FRAME_READY")) {
                    let _ready = ready.send(());
                    break;
                }
            }
        });
        observed.recv_timeout(Duration::from_secs(5))?;
        let (socket, _) = listener.accept()?;
        broker.select_binary(socket)?;
        broker.event(metadata(&grant))?;
        owned.child.kill()?;
        owned.child.wait()?;
        wait_for(|| broker.failed())?;
        assert!(events.try_recv().is_err());
        assert_eq!(budget.snapshot().map(|snapshot| snapshot.0), Some(32));
        broker.child_reaped();
        assert_eq!(budget.snapshot().map(|snapshot| snapshot.0), Some(0));
        Ok(())
    }

    #[test]
    fn replacement_keeps_ungranted_authority_until_worker_acknowledges_cancel()
    -> Result<(), Box<dyn std::error::Error>> {
        let budget = TransportBudget::default();
        let occupied = budget
            .try_reserve(crate::lease_transport::MAX_LEASE_BYTES)
            .ok_or("missing credit")?;
        let occupied2 = budget
            .try_reserve(crate::lease_transport::MAX_LEASE_BYTES)
            .ok_or("missing credit")?;
        let f = fixture(budget)?;
        let original = job(2)?;
        let mut replacement = original.clone();
        replacement.id = Uuid::new_v4();
        f.broker.register(&original)?;
        f.broker
            .event(WorkerEvent::LeaseRequested { job_id: original.id })?;
        f.broker.register(&replacement)?;
        {
            let state = f.broker.state.lock().map_err(|_| "poisoned test state")?;
            assert!(state.known.contains_key(&original.id));
            assert!(state.requested.contains(&original.id));
            drop(state);
        }
        f.broker
            .event(WorkerEvent::JobCancelled { job_id: original.id })?;
        f.broker.event(WorkerEvent::LeaseRequested {
            job_id: replacement.id,
        })?;
        drop(occupied);
        let WorkerCommand::GrantLease { grant } = f.commands.recv_timeout(Duration::from_secs(2))? else {
            return Err("expected replacement grant".into());
        };
        assert_eq!(grant.job_id, replacement.id);
        drop(occupied2);
        Ok(())
    }

    #[test]
    fn full_image_and_animation_are_not_preview_reservations() {
        assert!(preview_edge(&MediaJobKind::DecodeImage).is_none());
        assert!(preview_edge(&MediaJobKind::DecodeAnimation { max_edge: 4096 }).is_none());
        assert!(preview_edge(&MediaJobKind::DecodePreview { max_edge: 4097 }).is_none());
    }
    #[test]
    fn expires_only_unconsumed_buffers_and_refuses_old_capabilities() -> Result<(), Box<dyn std::error::Error>>
    {
        let budget = TransportBudget::default();
        let mut f = fixture(budget.clone())?;
        let grant = reserve(&f, 2)?;
        send_frame(&mut f, &grant)?;
        f.broker.event(metadata(&grant))?;
        let _complete = f.events.recv_timeout(Duration::from_secs(2))?;
        if let Ok(mut state) = f.broker.state.lock()
            && let Some(slot) = state.slots.get_mut(&grant.lease_id)
        {
            slot.created = Instant::now().checked_sub(CAPABILITY_TTL).ok_or("clock range")?;
        }
        f.broker.pump();
        assert!(f.broker.take(grant.lease_id, 16).is_err());
        assert_eq!(budget.snapshot().map(|s| s.0), Some(0));
        Ok(())
    }
    struct FileFixture {
        broker: Arc<HostLeaseBroker>,
        events: Receiver<WorkerEvent>,
        commands: Receiver<WorkerCommand>,
    }
    impl Drop for FileFixture {
        fn drop(&mut self) {
            self.broker.child_reaped();
        }
    }
    fn file_fixture(budget: TransportBudget) -> FileFixture {
        let (emit, events) = mpsc::channel();
        let (send, commands) = mpsc::channel();
        let broker = HostLeaseBroker::new(
            Uuid::new_v4(),
            2,
            budget,
            Arc::new(move |event| {
                let _sent = emit.send(event);
            }),
            Arc::new(move |command| send.send(command).is_ok()),
        );
        broker.select_file();
        FileFixture {
            broker,
            events,
            commands,
        }
    }
    fn file_grant(f: &FileFixture, edge: u16) -> Result<LeaseGrant, Box<dyn std::error::Error>> {
        let job = job(edge)?;
        f.broker.register(&job)?;
        f.broker.event(WorkerEvent::LeaseRequested { job_id: job.id })?;
        match f.commands.recv_timeout(Duration::from_secs(2))? {
            WorkerCommand::GrantLease { grant } => Ok(grant),
            _ => Err("expected File grant".into()),
        }
    }
    fn file_metadata(grant: &LeaseGrant) -> WorkerEvent {
        let mut event = metadata(grant);
        if let WorkerEvent::JobFinished {
            result: MediaJobResult::Preview { lease, .. },
            ..
        } = &mut event
        {
            lease.transport = LeaseTransport::File;
        }
        event
    }

    #[test]
    fn file_claim_keeps_credits_and_defers_deletion_through_release_and_reaping()
    -> Result<(), Box<dyn std::error::Error>> {
        let budget = TransportBudget::default();
        let f = file_fixture(budget.clone());
        let grant = file_grant(&f, 2)?;
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((32, 1)));
        assert!(f.broker.take_file(grant.lease_id, 16, true).is_err());
        f.broker.event(file_metadata(&grant))?;
        let _event = f.events.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((16, 1)));
        let reader = f.broker.take_file(grant.lease_id, 16, true)?;
        assert!(reader.is_bounded());
        assert!(f.broker.take_file(grant.lease_id, 16, true).is_err());
        f.broker.release(grant.lease_id);
        assert!(f.commands.try_recv().is_err());
        f.broker.child_reaped();
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((16, 1)));
        drop(reader);
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((0, 0)));
        assert!(f.commands.try_recv().is_err()); // Never send an old release to a new process.
        Ok(())
    }

    #[test]
    fn old_binary_consumer_and_new_file_generation_share_the_same_byte_budget()
    -> Result<(), Box<dyn std::error::Error>> {
        let budget = TransportBudget::default();
        let mut old = fixture(budget.clone())?;
        let old_grant = reserve(&old, 4096)?;
        send_frame(&mut old, &old_grant)?;
        old.broker.event(metadata(&old_grant))?;
        let _event = old.events.recv_timeout(Duration::from_secs(2))?;
        let consumer = old.broker.take(old_grant.lease_id, 16)?;
        old.broker.child_reaped();
        let f = file_fixture(budget.clone());
        let _first = file_grant(&f, 4096)?;
        let pending = job(4096)?;
        f.broker.register(&pending)?;
        f.broker
            .event(WorkerEvent::LeaseRequested { job_id: pending.id })?;
        assert!(f.commands.try_recv().is_err());
        assert_eq!(budget.snapshot().map(|s| s.0), Some(128 * 1024 * 1024 + 16));
        drop(consumer);
        let command = f.commands.recv_timeout(Duration::from_secs(2))?;
        assert!(matches!(command, WorkerCommand::GrantLease { .. }));
        assert_eq!(
            budget.snapshot().map(|s| (s.0, s.2)),
            Some((256 * 1024 * 1024, 256 * 1024 * 1024))
        );
        Ok(())
    }

    #[test]
    fn file_reservations_are_count_bounded_and_invalid_preview_kinds_cannot_escape()
    -> Result<(), Box<dyn std::error::Error>> {
        let budget = TransportBudget::default();
        let f = file_fixture(budget.clone());
        for _ in 0..256 {
            let _grant = file_grant(&f, 2)?;
        }
        let pending = job(2)?;
        f.broker.register(&pending)?;
        f.broker
            .event(WorkerEvent::LeaseRequested { job_id: pending.id })?;
        assert!(f.commands.try_recv().is_err());
        assert_eq!(budget.snapshot().map(|s| s.1), Some(256));
        assert!(f.broker.register(&job(0)?).is_err());
        assert!(f.broker.register(&job(4097)?).is_err());
        f.broker.child_reaped();
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((0, 0)));
        Ok(())
    }
}
