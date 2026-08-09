#![allow(clippy::cast_precision_loss)]

use std::error::Error;
use std::path::PathBuf;

use atlas_capture_core::{
    CapturedFrameDescriptor, DisplayDescriptor, DisplayId, FrameStorageDescriptor, PixelPoint, PixelRect,
    PixelSize,
};
use atlas_color_core::{ColorDescription, PixelFormat, ToneMapParameters, linear_to_srgb, tone_map_channel};
use atlas_delivery_core::{ArtifactKind, ArtifactSet, DeliveryArtifact};
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HdrLabReport {
    display: DisplayDescriptor,
    frame: CapturedFrameDescriptor,
    extended_linear_samples: Vec<f32>,
    tone_mapped_srgb_samples: Vec<f32>,
    samples_above_sdr_white: usize,
    estimated_frame_mib: f64,
    delivery_artifacts: usize,
    platform_capture_status: &'static str,
}

fn synthetic_report() -> Result<HdrLabReport, Box<dyn Error>> {
    let color = ColorDescription::extended_srgb_linear(80.0, 4.0).validate()?;
    let size = PixelSize {
        width: 3_840,
        height: 2_160,
    }
    .validate()?;
    let bytes_per_row = u64::from(size.width) * 8;
    let byte_len = bytes_per_row * u64::from(size.height);
    let display = DisplayDescriptor {
        id: DisplayId("synthetic-hdr-display".to_owned()),
        name: "Synthetic HDR Reference".to_owned(),
        desktop_bounds_px: PixelRect {
            origin: PixelPoint { x: 0, y: 0 },
            size,
        },
        scale_factor: 2.0,
        hdr_available: true,
        color,
    }
    .validate()?;
    let frame = CapturedFrameDescriptor {
        frame_id: Uuid::new_v4(),
        display_id: display.id.clone(),
        desktop_origin_px: display.desktop_bounds_px.origin,
        size_px: size,
        scale_factor: display.scale_factor,
        pixel_format: PixelFormat::Rgba16Float,
        color,
        bytes_per_row,
        storage: FrameStorageDescriptor::CpuBuffer { byte_len },
    }
    .validate()?;

    let extended_linear_samples = vec![0.0, 0.18, 1.0, 1.5, 2.0, 4.0, 8.0];
    let parameters = ToneMapParameters::default().validate()?;
    let tone_mapped_srgb_samples = extended_linear_samples
        .iter()
        .copied()
        .map(|value| linear_to_srgb(tone_map_channel(value, parameters)).min(1.0))
        .collect::<Vec<_>>();
    let samples_above_sdr_white = extended_linear_samples
        .iter()
        .filter(|value| **value > 1.0)
        .count();

    let delivery = ArtifactSet {
        preview_sdr: Some(DeliveryArtifact {
            id: Uuid::new_v4(),
            kind: ArtifactKind::PreviewSdr,
            local_path: PathBuf::from("capture-preview.png"),
            file_name: "capture-preview.png".to_owned(),
            content_type: "image/png".to_owned(),
            size_bytes: 2_048,
        }),
        master_hdr: Some(DeliveryArtifact {
            id: Uuid::new_v4(),
            kind: ArtifactKind::MasterHdr,
            local_path: PathBuf::from("capture-master.hdr"),
            file_name: "capture-master.hdr".to_owned(),
            content_type: "application/octet-stream".to_owned(),
            size_bytes: byte_len,
        }),
        editable_project: None,
    };
    delivery.validate()?;

    Ok(HdrLabReport {
        display,
        frame,
        extended_linear_samples,
        tone_mapped_srgb_samples,
        samples_above_sdr_white,
        estimated_frame_mib: byte_len as f64 / (1024.0 * 1024.0),
        delivery_artifacts: delivery.artifacts().len(),
        platform_capture_status: "contracts only; ScreenCaptureKit and Windows Graphics Capture are not wired yet",
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let command = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "inspect-synthetic".to_owned());
    match command.as_str() {
        "inspect-synthetic" | "tone-map-ramp" => {
            println!("{}", serde_json::to_string_pretty(&synthetic_report()?)?);
            Ok(())
        }
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("unsupported hdr-lab command: {command}; use inspect-synthetic or tone-map-ramp"),
        )
        .into()),
    }
}
