mod cli;
mod codec;
mod lease;
mod runtime;
mod scheduler;

pub use cli::run_cli;
pub use codec::{CodecError, DecodedPreview, decode_preview, inspect_source};
pub use lease::{LeaseError, LeaseManager};
pub use runtime::{RuntimeError, WorkerRuntime, default_lease_directory};
pub use scheduler::{MediaScheduler, SchedulerError, SchedulerSnapshot};

use atlas_media_protocol::{PROTOCOL_VERSION, WorkerCapabilities, WorkerEvent, WorkerHealth};

#[must_use]
pub fn hello_event(max_parallel_decodes: u16) -> WorkerEvent {
    WorkerEvent::Hello {
        health: WorkerHealth::Ready,
        capabilities: WorkerCapabilities {
            protocol_version: PROTOCOL_VERSION,
            capabilities: vec![
                "scan-metadata".to_owned(),
                "decode-jpeg".to_owned(),
                "decode-png".to_owned(),
                "decode-preview".to_owned(),
                "build-lod".to_owned(),
                "file-backed-leases".to_owned(),
                "latest-wins".to_owned(),
                "heartbeat".to_owned(),
            ],
            max_parallel_decodes: max_parallel_decodes.max(1),
        },
    }
}
