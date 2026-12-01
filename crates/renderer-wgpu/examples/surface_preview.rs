//! Renders a small Grid scene offscreen and writes it as a binary PPM image.
//!
//! `cargo run -p infinite-viewer-renderer-wgpu --example surface_preview -- out.ppm [dark|light] [log2-zoom] [ms-after-upload] [hovered-index]`
//!
//! Used to inspect tile surfaces (corners, shadow, selection ring) without
//! launching the desktop shell. Writes only synthetic pixels.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "a developer preview maps small, bounded pixel coordinates"
)]

use std::{env, fs, process::ExitCode};

use atlas_renderer_wgpu::{BROWSE_PREVIEW_LOD, CameraUniform, SceneAsset, SurfaceStyle, SyntheticRenderer};
use glam::{DVec2, Vec2};
use viewport_engine::{Camera, LayoutMode};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 560;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("surface_preview: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let output = args.next().unwrap_or_else(|| "surface-preview.ppm".to_owned());
    let light = args.next().is_some_and(|theme| theme == "light");
    let log2_zoom = args
        .next()
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(0.0);
    let reveal_ms = args
        .next()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(1_000);
    let hovered = args.next().and_then(|value| value.parse::<u128>().ok());

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .map_err(|error| format!("no GPU adapter: {error}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
        .map_err(|error| format!("device request failed: {error}"))?;

    let mut renderer = SyntheticRenderer::new(&device, FORMAT, 64);
    renderer.set_layout(&queue, LayoutMode::Grid, 24);
    let assets = (0..24_u32)
        .map(|index| SceneAsset {
            asset_key: u128::from(index) + 1,
            layout_index: index as usize,
            resident: true,
            aspect_ratio: [1.5, 0.75, 1.0, 1.78][index as usize % 4],
            color_seed: index.wrapping_mul(2_654_435_761),
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            canvas_rect: None,
            selected: index == 3 || index == 4,
            active: index == 4,
        })
        .collect::<Vec<_>>();
    renderer.set_scene(&queue, &assets);
    for asset in assets.iter().filter(|asset| asset.layout_index % 3 != 2) {
        let (width, height) = preview_size(asset.aspect_ratio);
        renderer.queue_preview(
            asset.asset_key,
            BROWSE_PREVIEW_LOD,
            width,
            height,
            gradient(width, height, asset.color_seed),
        )?;
    }
    for _ in 0..32 {
        renderer.process_preview_uploads(&queue);
    }

    renderer.set_hovered(hovered.map(|index| index + 1));
    // Previews fade in from their placeholder; wait to capture a given moment.
    std::thread::sleep(std::time::Duration::from_millis(reveal_ms));

    let mut camera = Camera {
        world_center: DVec2::new(552.0, 290.0),
        log2_zoom,
        ..Camera::default()
    };
    camera.resize(Vec2::new(WIDTH as f32, HEIGHT as f32), 1.0);
    let style = if light {
        SurfaceStyle::LIGHT
    } else {
        SurfaceStyle::DARK
    };
    renderer.update_camera(
        &queue,
        CameraUniform::from_camera(camera, [0.0, 0.0], [WIDTH as f32, HEIGHT as f32])
            .with_surface_style(style),
    );

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("surface preview target"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("surface preview readback"),
        size: u64::from(WIDTH * HEIGHT * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let clear = if light {
        wgpu::Color {
            r: 237.0 / 255.0,
            g: 237.0 / 255.0,
            b: 232.0 / 255.0,
            a: 1.0,
        }
    } else {
        wgpu::Color {
            r: 17.0 / 255.0,
            g: 17.0 / 255.0,
            b: 16.0 / 255.0,
            a: 1.0,
        }
    };
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    renderer.encode(&mut encoder, &view, clear, [0, 0, WIDTH, HEIGHT]);
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WIDTH * 4),
                rows_per_image: Some(HEIGHT),
            },
        },
        wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    readback.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| format!("readback failed: {error}"))?;
    let pixels = readback
        .slice(..)
        .get_mapped_range()
        .map_err(|error| format!("readback mapping failed: {error}"))?;

    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for rgba in pixels.chunks_exact(4) {
        ppm.extend_from_slice(&rgba[..3]);
    }
    fs::write(&output, ppm).map_err(|error| format!("cannot write {output}: {error}"))
}

fn preview_size(aspect_ratio: f32) -> (u32, u32) {
    if aspect_ratio >= 1.0 {
        (160, (160.0 / aspect_ratio) as u32)
    } else {
        ((160.0 * aspect_ratio) as u32, 160)
    }
}

fn gradient(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let hue = [
        (seed & 0xff) as f32,
        ((seed >> 8) & 0xff) as f32,
        ((seed >> 16) & 0xff) as f32,
    ];
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let t = (x + y) as f32 / (width + height) as f32;
            // Fine 1-pixel stripes make minification aliasing visible.
            let stripe = if (x / 2 + y / 2) % 2 == 0 { 1.0 } else { 0.55 };
            for channel in hue {
                rgba.push(((channel * 0.6).mul_add(1.0 - t, 255.0 * 0.35 * t) * stripe) as u8);
            }
            rgba.push(255);
        }
    }
    rgba
}
