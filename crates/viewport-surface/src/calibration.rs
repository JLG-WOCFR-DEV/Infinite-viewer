//! The HDR calibration pattern: a luminance ramp up to and past the display headroom, stepped patches, Display P3
//! and Rec.2020 primaries split against their sRGB clip, a banding ramp (8-bit half against f16 half), a flicker
//! probe and a 2 px magenta edge. It is computed in linear extended BT.709 and encoded for the surface colour space
//! at the end, so the same pattern checks every negotiated output (manual checks M1–M7).

use std::collections::HashMap;
use std::time::Instant;

use serde::Serialize;

use crate::surface::{FrameTarget, ReadbackError, Snapshot};
use crate::wgpu;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 2],
    headroom: f32,
    ramp_max: f32,
    mode: u32,
    frame: u32,
    time: f32,
    animate: u32,
}

/// Shader encoding mode for a surface colour space; see `calibration_pattern.wgsl`.
#[must_use]
pub const fn shader_mode(color_space: wgpu::SurfaceColorSpace) -> u32 {
    match color_space {
        wgpu::SurfaceColorSpace::ExtendedSrgbLinear => 0,
        wgpu::SurfaceColorSpace::ExtendedSrgb => 1,
        wgpu::SurfaceColorSpace::ExtendedDisplayP3 => 2,
        wgpu::SurfaceColorSpace::Bt2100Pq => 3,
        wgpu::SurfaceColorSpace::DisplayP3 => 5,
        _ => 4,
    }
}

/// Values read back from a rendered pattern, proving that values above 1.0 and outside sRGB survive.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ReadbackReport {
    pub source: String,
    pub width: u32,
    pub height: u32,
    pub ramp_max_value: f32,
    pub ramp_first_value: f32,
    pub step_patch_values: Vec<f32>,
    pub p3_green_wide: [f32; 3],
    pub p3_green_clipped: [f32; 3],
    pub rec2020_green_wide: [f32; 3],
    pub rec2020_green_clipped: [f32; 3],
    /// Distinct values across the banding row: 8-bit quantised half against f16 half.
    pub banding_unique_8bit: usize,
    pub banding_unique_f16: usize,
}

/// Renders the calibration pattern into any [`FrameTarget`].
pub struct CalibrationPattern {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    bind_group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    started: Instant,
    frame: u32,
    /// Sweeps the flicker probe. While animating, the caller presents every frame.
    pub animate: bool,
}

impl CalibrationPattern {
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("calibration_pattern.wgsl"));
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("calibration uniforms"),
            size: size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("calibration"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("calibration"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("calibration"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        Self {
            shader,
            layout,
            bind_group,
            uniforms,
            pipelines: HashMap::new(),
            started: Instant::now(),
            frame: 0,
            animate: false,
        }
    }

    fn pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        self.pipelines.entry(format).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("calibration"),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// Records the pattern into `view`. Uniforms are written through `queue` before the caller submits.
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        target: FrameTarget,
    ) {
        #[allow(
            clippy::cast_precision_loss,
            reason = "swap-chain edges are at most 16384, exact in f32"
        )]
        let size = [target.width as f32, target.height as f32];
        let uniforms = Uniforms {
            size,
            headroom: target.headroom,
            ramp_max: (target.headroom * 1.25).max(4.0),
            mode: shader_mode(target.color_space),
            frame: self.frame,
            time: self.started.elapsed().as_secs_f32(),
            animate: u32::from(self.animate),
        };
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));
        self.frame = self.frame.wrapping_add(1);
        let bind_group = self.bind_group.clone();
        let pipeline = self.pipeline(device, target.format);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("calibration"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..wgpu::RenderPassDescriptor::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Renders the pattern into an offscreen `Rgba16Float` texture in linear extended sRGB and reads it back.
    ///
    /// # Errors
    ///
    /// Fails when the readback buffer cannot be mapped or read; see [`ReadbackError`].
    pub fn render_offscreen(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        headroom: f32,
    ) -> Result<Snapshot, ReadbackError> {
        let (width, height) = (width.max(64), height.max(64));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("calibration offscreen"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let target = FrameTarget {
            format: wgpu::TextureFormat::Rgba16Float,
            color_space: wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
            width,
            height,
            headroom,
        };
        self.draw(device, queue, &mut encoder, &view, target);
        let staging = crate::surface::copy_to_buffer(device, &mut encoder, &texture);
        queue.submit([encoder.finish()]);
        crate::surface::read_staging(device, &staging, width, height)
    }
}

/// Measures a pattern snapshot at the positions the shader draws its bands.
#[must_use]
pub fn analyse(snapshot: &Snapshot, source: &str) -> ReadbackReport {
    let (width, height) = (snapshot.width, snapshot.height);
    if width < 8 || height < 8 {
        return ReadbackReport {
            source: format!("{source} (too small)"),
            width,
            height,
            ..ReadbackReport::default()
        };
    }
    let at = |u: f32, v: f32| snapshot.rgb(fraction(u, width), fraction(v, height));
    let ramp_y = fraction(0.05, height);
    let ramp_max_value = (3..width - 3)
        .map(|x| snapshot.rgb(x, ramp_y)[0])
        .fold(f32::MIN, f32::max);
    let unique = |v: f32| {
        let y = fraction(v, height);
        let mut values: Vec<u16> = (3..width - 3)
            .map(|x| half::f16::from_f32(snapshot.rgb(x, y)[0]).to_bits())
            .collect();
        values.sort_unstable();
        values.dedup();
        values.len()
    };
    ReadbackReport {
        source: source.to_owned(),
        width,
        height,
        ramp_max_value,
        ramp_first_value: snapshot.rgb(3, ramp_y)[0],
        step_patch_values: (0..10u8)
            .map(|index| at((f32::from(index) + 0.5) / 10.0, 0.28)[0])
            .collect(),
        p3_green_wide: at(0.5 - 0.08, 0.43),
        p3_green_clipped: at(0.5 + 0.08, 0.43),
        rec2020_green_wide: at(0.5 - 0.08, 0.61),
        rec2020_green_clipped: at(0.5 + 0.08, 0.61),
        banding_unique_8bit: unique(0.76),
        banding_unique_f16: unique(0.88),
    }
}

/// Pixel index at `fraction` of `extent`, clamped inside the image.
fn fraction(fraction: f32, extent: u32) -> u32 {
    let last = extent.saturating_sub(1);
    #[allow(
        clippy::cast_precision_loss,
        reason = "extents are at most 16384, exact in f32"
    )]
    let position = (fraction * extent as f32).floor();
    if !position.is_finite() || position <= 0.0 {
        return 0;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite, positive and below 16384 after the check above"
    )]
    let index = position.min(16_384.0) as u32;
    index.min(last)
}
