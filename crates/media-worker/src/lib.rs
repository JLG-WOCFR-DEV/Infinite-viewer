mod cli;
mod codec;
mod color_convert;
mod embedded_preview;
mod lease;
mod photo_export;
mod runtime;
mod scheduler;

pub use cli::run_cli;
pub use codec::{
    CodecError, DecodedAnimation, DecodedPreview, decode_animation_with_cancel, decode_image_with_cancel,
    decode_preview, decode_preview_with_cancel, extract_embedded_preview, inspect_source,
};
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
                "lease-binary-channel-v1".to_owned(),
                "lease-file-fallback".to_owned(),
                "scan-metadata".to_owned(),
                "decode-avif".to_owned(),
                "decode-bmp".to_owned(),
                "decode-dds".to_owned(),
                "decode-exr".to_owned(),
                "decode-gif".to_owned(),
                "decode-hdr".to_owned(),
                "decode-ico".to_owned(),
                "decode-jpeg".to_owned(),
                "decode-jpeg2000".to_owned(),
                "decode-jpeg-xl".to_owned(),
                "decode-png".to_owned(),
                "decode-pnm".to_owned(),
                "decode-photoshop-composite".to_owned(),
                "decode-qoi".to_owned(),
                "decode-raw-embedded-preview".to_owned(),
                "extract-embedded-preview".to_owned(),
                "decode-svg".to_owned(),
                "decode-svgz".to_owned(),
                "decode-tga".to_owned(),
                "decode-tiff".to_owned(),
                "decode-webp".to_owned(),
                "decode-preview".to_owned(),
                "decode-image".to_owned(),
                "decode-animation".to_owned(),
                "decode-edited-image".to_owned(),
                "build-lod".to_owned(),
                "file-backed-leases".to_owned(),
                "latest-wins".to_owned(),
                "heartbeat".to_owned(),
            ],
            max_parallel_decodes: max_parallel_decodes.max(1),
        },
    }
}
