//! Headless wgpu 30: upload `Rgba16Float`, render one output transform offscreen, read back.

use half::f16;

use crate::color::{self, REFERENCE_WHITE_NITS, HLG_NOMINAL_PEAK_NITS};
use crate::transform::OutputTransform;

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    module: wgpu::ShaderModule,
    pub adapter: String,
    pub bc_supported: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Rgba16Float,
    Rgb10a2Unorm,
    Rgba8Unorm,
}

impl Target {
    const fn format(self) -> wgpu::TextureFormat {
        match self {
            Self::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
            Self::Rgb10a2Unorm => wgpu::TextureFormat::Rgb10a2Unorm,
            Self::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rgba16Float => "Rgba16Float",
            Self::Rgb10a2Unorm => "Rgb10a2Unorm",
            Self::Rgba8Unorm => "Rgba8Unorm",
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    m: [[f32; 4]; 3],
    out_luma: [f32; 4],
    p0: [f32; 4],
    p1: [f32; 4],
}

impl Gpu {
    /// # Errors
    /// Fails when no adapter or device is available.
    pub fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|e| e.to_string())?;
        let info = adapter.get_info();
        let bc_supported = adapter.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let required_features = if bc_supported { wgpu::Features::TEXTURE_COMPRESSION_BC } else { wgpu::Features::empty() };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("hdr-fidelity"),
            required_features,
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("output transforms"),
            source: wgpu::ShaderSource::Wgsl(include_str!("output.wgsl").into()),
        });
        Ok(Self {
            device,
            queue,
            module,
            adapter: format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type),
            bc_supported,
        })
    }

    fn upload(&self, width: u32, height: u32, format: wgpu::TextureFormat, bytes: &[u8], bytes_per_row: u32, rows: u32) -> wgpu::Texture {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("source"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bytes_per_row), rows_per_image: Some(rows) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        texture
    }

    /// Renders `pixels` (RGBA f16, working space) through `transform` into `target`; returns the
    /// readback as normalised floats (RGBA per pixel).
    #[must_use]
    pub fn render(&self, width: u32, height: u32, pixels: &[f16], transform: OutputTransform, target: Target) -> Vec<[f64; 4]> {
        let texture = self.upload(width, height, wgpu::TextureFormat::Rgba16Float, bytemuck::cast_slice(pixels), width * 8, height);
        self.render_texture(&texture, width, height, transform, target)
    }

    /// Same as `render` for a BC6H-compressed source (block-compressed, 16 bytes per 4x4 block).
    #[must_use]
    pub fn render_bc6h(&self, width: u32, height: u32, blocks: &[u8], transform: OutputTransform, target: Target) -> Vec<[f64; 4]> {
        let texture = self.upload(width, height, wgpu::TextureFormat::Bc6hRgbUfloat, blocks, width.div_ceil(4) * 16, height.div_ceil(4));
        self.render_texture(&texture, width, height, transform, target)
    }

    fn render_texture(&self, source: &wgpu::Texture, width: u32, height: u32, transform: OutputTransform, target: Target) -> Vec<[f64; 4]> {
        let (mode, scale, tone_map) = transform.shader_params();
        let m = color::conversion(color::Primaries::Rec2020, transform.output_primaries());
        let luma = transform.output_primaries().to_xyz()[1];
        let (src_peak, tgt_peak) = tone_map.map_or((1.0, 1.0), |t| {
            (color::pq_inverse_eotf(t.source_peak_nits), color::pq_inverse_eotf(t.target_peak_nits))
        });
        let params = Params {
            m: m.map(|row| [row[0] as f32, row[1] as f32, row[2] as f32, 0.0]),
            out_luma: [luma[0] as f32, luma[1] as f32, luma[2] as f32, 0.0],
            p0: [mode as f32, scale as f32, src_peak as f32, tgt_peak as f32],
            p1: [
                if tone_map.is_some() { 1.0 } else { 0.0 },
                HLG_NOMINAL_PEAK_NITS as f32,
                REFERENCE_WHITE_NITS as f32,
                0.0,
            ],
        };
        let uniform = wgpu::util::DeviceExt::create_buffer_init(&self.device, &wgpu::util::BufferInitDescriptor {
            label: Some("params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let pipeline_layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("output"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: target.format(), blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let view = source.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: uniform.as_entire_binding() },
            ],
        });
        let output = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("output"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: target.format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());
        let bpp = if target == Target::Rgba16Float { 8 } else { 4 };
        let row = (width * bpp).div_ceil(256) * 256;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(row * height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &output_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &output, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(height) },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range().expect("mapped");
        let mut out = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            let line = &data[(y * row) as usize..(y * row + width * bpp) as usize];
            match target {
                Target::Rgba16Float => {
                    for px in line.chunks_exact(8) {
                        let v: [f16; 4] = bytemuck::pod_read_unaligned(px);
                        out.push(v.map(f16::to_f64));
                    }
                }
                Target::Rgb10a2Unorm => {
                    for px in line.chunks_exact(4) {
                        let v = u32::from_le_bytes([px[0], px[1], px[2], px[3]]);
                        out.push([
                            f64::from(v & 0x3ff) / 1023.0,
                            f64::from((v >> 10) & 0x3ff) / 1023.0,
                            f64::from((v >> 20) & 0x3ff) / 1023.0,
                            f64::from(v >> 30) / 3.0,
                        ]);
                    }
                }
                Target::Rgba8Unorm => {
                    for px in line.chunks_exact(4) {
                        out.push([px[0], px[1], px[2], px[3]].map(|v| f64::from(v) / 255.0));
                    }
                }
            }
        }
        out
    }
}
