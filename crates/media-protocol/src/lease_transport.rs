//! Bounded binary lease framing and ownership, independent of Tauri.
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

pub const MAX_LEASE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_TRANSPORT_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_RESERVATIONS: usize = 256;
pub const HEADER_BYTES: usize = 128;
const FRAME_MAGIC: &[u8; 8] = b"IVLEASE1";
const AUTH_MAGIC: &[u8; 8] = b"IVAUTH01";
const IO_TICK: Duration = Duration::from_millis(100);
const STALLED_IO: Duration = Duration::from_secs(5);

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("binary lease frame is invalid")]
    InvalidFrame,
    #[error("binary lease exceeds its reservation")]
    ReservationMismatch,
    #[error("binary lease I/O is unavailable")]
    Io(#[from] io::Error),
    #[error("binary lease allocation is unavailable")]
    Allocation,
    #[error("binary lease session is closed")]
    Closed,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BinaryEndpoint {
    pub port: u16,
    pub secret: [u8; 32],
}

impl std::fmt::Debug for BinaryEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BinaryEndpoint([private])")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransportConfiguration {
    pub session_id: Uuid,
    pub generation: u64,
    pub endpoint: Option<BinaryEndpoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LeaseGrant {
    pub session_id: Uuid,
    pub generation: u64,
    pub job_id: Uuid,
    pub asset_id: Uuid,
    pub lease_id: Uuid,
    pub reservation_id: Uuid,
    pub max_byte_len: u64,
    pub max_edge: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseFrameHeader {
    pub session_id: Uuid,
    pub generation: u64,
    pub job_id: Uuid,
    pub asset_id: Uuid,
    pub lease_id: Uuid,
    pub reservation_id: Uuid,
    pub byte_len: u64,
    pub width: u32,
    pub height: u32,
    pub stride_bytes: u32,
    pub started_us: u64,
}

/// # Errors
///
/// Rejects empty, non-compact, overflowing or oversized RGBA dimensions.
pub fn preview_byte_len(width: u32, height: u32, stride: u32) -> Result<u64, TransportError> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 || width.checked_mul(4) != Some(stride) {
        return Err(TransportError::InvalidFrame);
    }
    let bytes = u64::from(stride)
        .checked_mul(u64::from(height))
        .ok_or(TransportError::InvalidFrame)?;
    if bytes > MAX_LEASE_BYTES {
        return Err(TransportError::InvalidFrame);
    }
    Ok(bytes)
}

impl LeaseFrameHeader {
    #[must_use]
    pub fn encode(&self) -> [u8; HEADER_BYTES] {
        let mut output = [0; HEADER_BYTES];
        output[..8].copy_from_slice(FRAME_MAGIC);
        output[8..24].copy_from_slice(self.session_id.as_bytes());
        output[24..32].copy_from_slice(&self.generation.to_le_bytes());
        output[32..48].copy_from_slice(self.job_id.as_bytes());
        output[48..64].copy_from_slice(self.asset_id.as_bytes());
        output[64..80].copy_from_slice(self.lease_id.as_bytes());
        output[80..96].copy_from_slice(self.reservation_id.as_bytes());
        output[96..104].copy_from_slice(&self.byte_len.to_le_bytes());
        output[104..108].copy_from_slice(&self.width.to_le_bytes());
        output[108..112].copy_from_slice(&self.height.to_le_bytes());
        output[112..116].copy_from_slice(&self.stride_bytes.to_le_bytes());
        output[116..124].copy_from_slice(&self.started_us.to_le_bytes());
        output[124..].copy_from_slice(&1_u32.to_le_bytes()); // compact sRGB RGBA8
        output
    }

    /// # Errors
    ///
    /// Rejects unknown framing versions, malformed identifiers and invalid RGBA shapes.
    pub fn decode(input: &[u8; HEADER_BYTES]) -> Result<Self, TransportError> {
        fn u64_at(input: &[u8], at: usize) -> Result<u64, TransportError> {
            Ok(u64::from_le_bytes(
                input[at..at + 8]
                    .try_into()
                    .map_err(|_| TransportError::InvalidFrame)?,
            ))
        }
        fn u32_at(input: &[u8], at: usize) -> Result<u32, TransportError> {
            Ok(u32::from_le_bytes(
                input[at..at + 4]
                    .try_into()
                    .map_err(|_| TransportError::InvalidFrame)?,
            ))
        }
        fn id_at(input: &[u8], at: usize) -> Result<Uuid, TransportError> {
            Uuid::from_slice(&input[at..at + 16]).map_err(|_| TransportError::InvalidFrame)
        }
        if &input[..8] != FRAME_MAGIC || u32_at(input, 124)? != 1 {
            return Err(TransportError::InvalidFrame);
        }
        let result = Self {
            session_id: id_at(input, 8)?,
            generation: u64_at(input, 24)?,
            job_id: id_at(input, 32)?,
            asset_id: id_at(input, 48)?,
            lease_id: id_at(input, 64)?,
            reservation_id: id_at(input, 80)?,
            byte_len: u64_at(input, 96)?,
            width: u32_at(input, 104)?,
            height: u32_at(input, 108)?,
            stride_bytes: u32_at(input, 112)?,
            started_us: u64_at(input, 116)?,
        };
        if preview_byte_len(result.width, result.height, result.stride_bytes)? != result.byte_len {
            return Err(TransportError::InvalidFrame);
        }
        Ok(result)
    }

    /// # Errors
    ///
    /// Rejects a frame outside its exact host-issued identity, shape or capacity.
    pub fn validate_grant(&self, grant: &LeaseGrant) -> Result<(), TransportError> {
        let fits_capacity = self.byte_len <= grant.max_byte_len;
        if self.session_id != grant.session_id
            || self.generation != grant.generation
            || self.job_id != grant.job_id
            || self.asset_id != grant.asset_id
            || self.lease_id != grant.lease_id
            || self.reservation_id != grant.reservation_id
            || !fits_capacity
            || self.width > u32::from(grant.max_edge)
            || self.height > u32::from(grant.max_edge)
            || preview_byte_len(self.width, self.height, self.stride_bytes)? != self.byte_len
        {
            return Err(TransportError::ReservationMismatch);
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone)]
pub struct TransportBudget(Arc<Mutex<BudgetState>>);
#[derive(Debug, Default)]
struct BudgetState {
    used_bytes: u64,
    reservations: usize,
    peak_bytes: u64,
    peak_reservations: usize,
}

#[derive(Debug)]
pub struct BudgetReservation {
    budget: TransportBudget,
    bytes: u64,
}

impl TransportBudget {
    #[must_use]
    pub fn try_reserve(&self, payload_limit: u64) -> Option<BudgetReservation> {
        if payload_limit == 0 || payload_limit > MAX_LEASE_BYTES {
            return None;
        }
        let bytes = payload_limit.checked_mul(2)?;
        let mut state = self.0.lock().ok()?;
        if state.reservations >= MAX_RESERVATIONS
            || state.used_bytes.checked_add(bytes)? > MAX_TRANSPORT_BYTES
        {
            return None;
        }
        state.used_bytes += bytes;
        state.reservations += 1;
        state.peak_bytes = state.peak_bytes.max(state.used_bytes);
        state.peak_reservations = state.peak_reservations.max(state.reservations);
        drop(state);
        Some(BudgetReservation {
            budget: self.clone(),
            bytes,
        })
    }

    #[must_use]
    pub fn snapshot(&self) -> Option<(u64, usize, u64, usize)> {
        let state = self.0.lock().ok()?;
        Some((
            state.used_bytes,
            state.reservations,
            state.peak_bytes,
            state.peak_reservations,
        ))
    }
}

impl BudgetReservation {
    /// Shrinks only after completion proves the worker dropped its buffer.
    /// For File this retains capacity for a future native read, before that read allocates.
    /// For binary ingress this retains the actual capacity of the host Vec.
    /// # Errors
    ///
    /// Rejects a growing charge or a poisoned budget lock.
    pub fn retain_host_buffer(&mut self, byte_len: u64) -> Result<(), TransportError> {
        if byte_len > self.bytes {
            return Err(TransportError::ReservationMismatch);
        }
        let mut state = self.budget.0.lock().map_err(|_| TransportError::Closed)?;
        state.used_bytes -= self.bytes - byte_len;
        drop(state);
        self.bytes = byte_len;
        Ok(())
    }
}

impl Drop for BudgetReservation {
    fn drop(&mut self) {
        if let Ok(mut state) = self.budget.0.lock() {
            state.used_bytes = state.used_bytes.saturating_sub(self.bytes);
            state.reservations = state.reservations.saturating_sub(1);
        }
    }
}

/// # Errors
///
/// Returns an I/O error if bounded socket timeouts cannot be installed.
pub fn configure_socket(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(IO_TICK))?;
    stream.set_write_timeout(Some(IO_TICK))
}

/// # Errors
///
/// Returns an error on closure, failed I/O or five seconds without progress.
pub fn write_interruptible(
    stream: &mut TcpStream,
    mut bytes: &[u8],
    closed: &AtomicBool,
) -> Result<(), TransportError> {
    let mut progress = Instant::now();
    while !bytes.is_empty() {
        if closed.load(Ordering::Acquire) {
            return Err(TransportError::Closed);
        }
        match stream.write(bytes) {
            Ok(0) => return Err(TransportError::Closed),
            Ok(count) => {
                bytes = &bytes[count..];
                progress = Instant::now();
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                ) =>
            {
                if progress.elapsed() >= STALLED_IO {
                    return Err(TransportError::Closed);
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// # Errors
///
/// Returns an error on closure, failed I/O or a partially started transfer without progress.
pub fn read_interruptible(
    stream: &mut TcpStream,
    mut bytes: &mut [u8],
    closed: &AtomicBool,
    idle_header: bool,
) -> Result<(), TransportError> {
    let mut progress = Instant::now();
    let mut started = !idle_header;
    while !bytes.is_empty() {
        if closed.load(Ordering::Acquire) {
            return Err(TransportError::Closed);
        }
        match stream.read(bytes) {
            Ok(0) => return Err(TransportError::Closed),
            Ok(count) => {
                bytes = &mut bytes[count..];
                progress = Instant::now();
                started = true;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                ) =>
            {
                if started && progress.elapsed() >= STALLED_IO {
                    return Err(TransportError::Closed);
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// # Errors
///
/// Rejects a configuration without a binary endpoint.
pub fn authentication(configuration: &TransportConfiguration) -> Result<[u8; 64], TransportError> {
    let endpoint = configuration
        .endpoint
        .as_ref()
        .ok_or(TransportError::InvalidFrame)?;
    let mut result = [0; 64];
    result[..8].copy_from_slice(AUTH_MAGIC);
    result[8..40].copy_from_slice(&endpoint.secret);
    result[40..56].copy_from_slice(configuration.session_id.as_bytes());
    result[56..].copy_from_slice(&configuration.generation.to_le_bytes());
    Ok(result)
}

#[must_use]
pub fn authenticate_equal(left: &[u8; 64], right: &[u8; 64]) -> bool {
    left.iter()
        .zip(right)
        .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

pub fn close_socket(stream: &TcpStream) {
    let _closed = stream.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant() -> LeaseGrant {
        LeaseGrant {
            session_id: Uuid::new_v4(),
            generation: 1,
            job_id: Uuid::new_v4(),
            asset_id: Uuid::new_v4(),
            lease_id: Uuid::new_v4(),
            reservation_id: Uuid::new_v4(),
            max_byte_len: 16,
            max_edge: 2,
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
            started_us: 42,
        }
    }

    #[test]
    fn frame_round_trip_is_fixed_size_and_bound_to_the_host_grant() -> Result<(), TransportError> {
        let grant = grant();
        let frame = header(&grant);
        assert_eq!(frame.encode().len(), HEADER_BYTES);
        let decoded = LeaseFrameHeader::decode(&frame.encode())?;
        assert_eq!(decoded, frame);
        decoded.validate_grant(&grant)
    }

    #[test]
    fn rejects_other_sessions_generations_and_reservations() {
        let grant = grant();
        let mut frame = header(&grant);
        frame.generation += 1;
        assert!(frame.validate_grant(&grant).is_err());
        frame.generation = grant.generation;
        frame.session_id = Uuid::new_v4();
        assert!(frame.validate_grant(&grant).is_err());
        frame.session_id = grant.session_id;
        frame.reservation_id = Uuid::new_v4();
        assert!(frame.validate_grant(&grant).is_err());
    }

    #[test]
    fn rejects_invalid_shapes_before_any_payload_allocation() {
        assert!(preview_byte_len(0, 10, 0).is_err());
        assert!(preview_byte_len(4097, 1, 16388).is_err());
        assert!(preview_byte_len(u32::MAX, u32::MAX, u32::MAX).is_err());
        assert!(preview_byte_len(2, 2, 9).is_err());
        assert_eq!(preview_byte_len(4096, 4096, 16384).ok(), Some(MAX_LEASE_BYTES));
    }

    #[test]
    fn rejects_unknown_versions_and_lengths_before_reading_pixels() {
        let frame = header(&grant());
        let mut encoded = frame.encode();
        encoded[0] ^= 1;
        assert!(LeaseFrameHeader::decode(&encoded).is_err());
        let mut encoded = frame.encode();
        encoded[124] = 2;
        assert!(LeaseFrameHeader::decode(&encoded).is_err());
        let mut encoded = frame.encode();
        encoded[96..104].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(LeaseFrameHeader::decode(&encoded).is_err());
    }

    #[test]
    fn charges_both_process_buffers_until_worker_ownership_is_gone() {
        let budget = TransportBudget::default();
        let first = budget.try_reserve(MAX_LEASE_BYTES);
        let mut second = budget.try_reserve(MAX_LEASE_BYTES);
        assert!(first.is_some() && second.is_some());
        assert!(budget.try_reserve(4).is_none());
        if let Some(owned) = second.as_mut() {
            assert!(owned.retain_host_buffer(MAX_LEASE_BYTES).is_ok());
        }
        assert_eq!(budget.snapshot().map(|s| s.0), Some(3 * MAX_LEASE_BYTES));
        drop(first);
        drop(second);
        assert_eq!(budget.snapshot().map(|s| (s.0, s.1)), Some((0, 0)));
    }

    #[test]
    fn consumed_old_generation_buffers_still_constrain_the_next_generation() {
        let instance = TransportBudget::default();
        let old_consumer = instance.try_reserve(MAX_LEASE_BYTES);
        let next_generation = instance.clone();
        let new_consumer = next_generation.try_reserve(MAX_LEASE_BYTES);
        assert_eq!(instance.snapshot(), next_generation.snapshot());
        assert!(next_generation.try_reserve(MAX_LEASE_BYTES).is_none());
        drop(old_consumer);
        assert!(next_generation.try_reserve(MAX_LEASE_BYTES).is_some());
        drop(new_consumer);
    }

    #[test]
    fn limits_descriptor_count_even_for_tiny_buffers() {
        let budget = TransportBudget::default();
        let owned: Vec<_> = (0..MAX_RESERVATIONS)
            .filter_map(|_| budget.try_reserve(4))
            .collect();
        assert_eq!(owned.len(), MAX_RESERVATIONS);
        assert!(budget.try_reserve(4).is_none());
        drop(owned);
        assert_eq!(budget.snapshot().map(|s| s.1), Some(0));
    }

    #[test]
    fn authentication_is_private_and_cannot_cross_instances() -> Result<(), TransportError> {
        let config = TransportConfiguration {
            session_id: Uuid::new_v4(),
            generation: 1,
            endpoint: Some(BinaryEndpoint {
                port: 12345,
                secret: [9; 32],
            }),
        };
        let actual = authentication(&config)?;
        let mut other = config.clone();
        other.session_id = Uuid::new_v4();
        assert!(!authenticate_equal(&actual, &authentication(&other)?));
        let debug = format!("{:?}", config.endpoint);
        assert!(!debug.contains("12345"));
        assert!(!debug.contains("9, 9"));
        assert!(authenticate_equal(&actual, &actual));
        Ok(())
    }

    #[test]
    fn partial_header_followed_by_process_exit_never_becomes_a_payload()
    -> Result<(), Box<dyn std::error::Error>> {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let writer = std::thread::spawn(move || -> io::Result<()> {
            let mut stream = TcpStream::connect(address)?;
            stream.write_all(b"IVLEASE1")?;
            stream.shutdown(Shutdown::Both)
        });
        let (mut reader, _) = listener.accept()?;
        configure_socket(&reader)?;
        let mut frame = [0; HEADER_BYTES];
        assert!(read_interruptible(&mut reader, &mut frame, &AtomicBool::new(false), true).is_err());
        writer.join().map_err(|_| "writer panicked")??;
        Ok(())
    }

    #[test]
    fn invalidated_generation_does_not_wait_for_missing_bytes() -> Result<(), Box<dyn std::error::Error>> {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let client = TcpStream::connect(listener.local_addr()?)?;
        let (mut reader, _) = listener.accept()?;
        let mut frame = [0; HEADER_BYTES];
        assert!(read_interruptible(&mut reader, &mut frame, &AtomicBool::new(true), true).is_err());
        close_socket(&client);
        Ok(())
    }
}
