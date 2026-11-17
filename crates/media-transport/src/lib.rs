//! v2 decoded-image transport (phase 2, P2.4; ADR 0035).
//!
//! The decode worker is a separate process: a codec that crashes takes only the worker with it. Pixels cross the
//! boundary in shared memory, and only leases cross it in messages:
//!
//! - the host grants a [`Lease`]: one of [`SLOTS`] named slots, with a generation that never repeats in a session;
//! - the worker creates the slot's region, writes a versioned header, the image description, the f16 pixels and the
//!   gain map, seals them with a CRC-32 and marks the region complete, then names the lease on stdout;
//! - the host maps the region, removes its name at once, checks everything against its lease, and hands out a
//!   [`DecodedImage`](decoded_image::DecodedImage) that reads the mapping directly.
//!
//! The host may give a decode up ([`Cancellation`]). Its call answers at once; the slot stays taken until the worker
//! has answered for that job, so that a decode given up never writes under a name that already serves another
//! lease.
//!
//! Slot names are few and known, so whatever is left behind by a crash can be removed: by the host when the worker
//! dies, by the worker when the host dies, and at the next start when both did. Generations reject what a stale
//! lease left in a recycled slot.
//!
//! This crate links no codec, so the app never loads one. Shared memory is POSIX on macOS and Linux; Windows waits
//! for its session and answers [`TransportError::Unsupported`].

mod client;
mod description;
mod protocol;
mod region;

pub use client::{Cancellation, ClientOptions, DecodeClient, GivenUp};
pub use description::ImageDescription;
pub use protocol::{Command, Event, Lease, PROTOCOL_VERSION};
pub use region::{
    ImageRegion, Publication, RegionName, RegionWriter, SLOTS, Stage, publish, region_exists, remove_session,
};

use thiserror::Error;

/// A transport failure. Messages never quote a path.
#[derive(Debug, Error)]
pub enum TransportError {
    #[error("shared memory is not available on this platform yet")]
    Unsupported,
    #[error("shared memory: {0}")]
    Memory(#[source] std::io::Error),
    #[error("the region is {found} bytes, its header says {declared}")]
    Truncated { declared: u64, found: u64 },
    #[error("the region's header is invalid: {0}")]
    InvalidHeader(&'static str),
    #[error("the region belongs to another session")]
    ForeignSession,
    #[error("the region holds generation {found}, the lease is for generation {expected}")]
    StaleGeneration { expected: u64, found: u64 },
    #[error("the worker never finished writing the region")]
    Incomplete,
    #[error("the region's checksum does not match")]
    Corrupted,
    #[error("the region's image description is invalid: {0}")]
    InvalidDescription(String),
    #[error(transparent)]
    Contract(#[from] decoded_image::ContractError),
    #[error("the worker could not be started: {0}")]
    Spawn(#[source] std::io::Error),
    #[error("the worker broke the protocol: {0}")]
    Protocol(String),
    #[error("the worker exited")]
    WorkerExited,
    #[error("the lease expired before the worker answered")]
    LeaseExpired,
    #[error("no lease came free in time")]
    NoFreeSlot,
    #[error("the decode failed: {0}")]
    Decode(String),
    #[error("the decode was given up")]
    Cancelled,
    #[error("the host stopped the worker to end a decode that was given up")]
    WorkerStopped,
}
