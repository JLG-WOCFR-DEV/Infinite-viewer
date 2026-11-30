//! Frame latency from encoding to GPU completion, without a drawable, readback or texture upload.
//! Run with `cargo run --release -p infinite-viewer-viewport-renderer --example bench_photo_surface`.

use std::error::Error;
use std::sync::Arc;
use std::time::Instant;

use decoded_image::{AssumedColor, ColorSignal, DecodedImage, SourceEncoding, f16};
use viewport_renderer::{ImagePass, Limits, PhotoSurface, SceneTile, prepare};
use viewport_surface::{FrameTarget, wgpu};

fn main() -> Result<(), Box<dyn Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let source = SourceEncoding::new(
        "benchmark",
        16,
        true,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        None,
    )?;
    let image = Arc::new(DecodedImage::new(
        1024,
        1024,
        [4.0, 2.0, 1.0, 1.0].map(f16::from_f32).repeat(1024 * 1024),
        source,
        DecodedImage::working_description(4.0)?,
        None,
    )?);
    let mut pass = ImagePass::new(&device, &queue);
    pass.set_image(
        &device,
        &queue,
        &prepare(&image, 4.0, Limits::of_device(&device))?,
    );
    let target = FrameTarget {
        width: 1920,
        height: 1080,
        format: wgpu::TextureFormat::Rgba16Float,
        color_space: wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
        headroom: 4.0,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("HDR benchmark"),
        size: wgpu::Extent3d {
            width: target.width,
            height: target.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: target.format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let surface = PhotoSurface {
        scale: 2.0,
        shadow_opacity: 0.55,
        hover: 0.75,
        lift: true,
        focused: true,
        focus_srgb: [0.9, 0.85, 0.45],
    };
    println!("adapter\t{}", adapter.get_info().name);
    for (case, style, opacity) in [
        ("exact", PhotoSurface::default(), 1.0),
        ("framed", surface, 0.75),
        ("gallery24", surface, 1.0),
        ("gallery24-drag", surface, 1.0),
    ] {
        let texture = pass.current_texture().ok_or("missing benchmark texture")?;
        let tiles = |offset: f32| {
            (0..24_u16)
                .map(|index| SceneTile {
                    texture: Some(texture.clone()),
                    rect: [
                        f32::from(index % 6).mul_add(314.0, if index == 12 { offset } else { 0.0 }),
                        f32::from(index / 6) * 264.0,
                        324.0,
                        274.0,
                    ],
                    opacity: 0.8,
                    active: index == 12,
                })
                .collect()
        };
        if case.starts_with("gallery24") {
            pass.set_scene(Some(tiles(0.0)));
        }
        pass.set_surface(style, opacity);
        for index in 0..140_u16 {
            let start = Instant::now();
            if case == "gallery24-drag" {
                pass.set_scene(Some(tiles(f32::from(index))));
            }
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            pass.draw(&device, &queue, &mut encoder, &view, target);
            queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely())?;
            if index >= 20 {
                println!("{case}\t{:.6}", start.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
    Ok(())
}
