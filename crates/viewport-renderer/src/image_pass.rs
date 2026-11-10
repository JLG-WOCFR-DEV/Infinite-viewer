//! The GPU side: the image's texture with its mipmaps, and the pass that draws it for a surface.

use std::collections::HashMap;

use atlas_color_core::matrix::Mat3;
use atlas_color_core::primaries::{Primaries, conversion};
use atlas_color_core::transfer::srgb_eotf;
use viewport_surface::{FrameTarget, ReadbackError, Snapshot, copy_to_buffer, read_staging, wgpu};

use crate::{PreparedImage, output_mode};

const TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Bytes of an `Rgba16Float` pixel.
const PIXEL_BYTES: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    /// Columns of the Rec.2020 → output primaries matrix, each padded to 16 bytes as WGSL lays a `mat3x3` out.
    to_output: [[f32; 4]; 3],
    rect: [f32; 4],
    background: [f32; 4],
    headroom: f32,
    source_peak: f32,
    mode: u32,
    padding: u32,
}

/// The primaries a surface colour space shows, which the pass converts to before it encodes.
const fn output_primaries(color_space: wgpu::SurfaceColorSpace) -> Primaries {
    match color_space {
        wgpu::SurfaceColorSpace::ExtendedDisplayP3 | wgpu::SurfaceColorSpace::DisplayP3 => {
            Primaries::DisplayP3
        }
        wgpu::SurfaceColorSpace::Bt2100Pq => Primaries::Rec2020,
        _ => Primaries::Srgb,
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "matrix entries and colours are of order 1: f32 holds them"
)]
fn columns(matrix: &Mat3) -> [[f32; 4]; 3] {
    std::array::from_fn(|column| {
        [
            matrix[0][column] as f32,
            matrix[1][column] as f32,
            matrix[2][column] as f32,
            0.0,
        ]
    })
}

/// Where an image of `image` pixels sits in a target of `target` pixels: whole, centred, never enlarged, on whole
/// pixels. `[x, y, width, height]`, all zero when either size is empty.
#[must_use]
pub fn fit_rect(image: (u32, u32), target: (u32, u32)) -> [u32; 4] {
    let ((width, height), (target_width, target_height)) = (image, target);
    if width == 0 || height == 0 || target_width == 0 || target_height == 0 {
        return [0; 4];
    }
    let scale = (f64::from(target_width) / f64::from(width))
        .min(f64::from(target_height) / f64::from(height))
        .min(1.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between 1 and the target's side"
    )]
    let side = |edge: u32, limit: u32| ((f64::from(edge) * scale).round() as u32).clamp(1, limit);
    let (fitted_width, fitted_height) = (side(width, target_width), side(height, target_height));
    [
        (target_width - fitted_width) / 2,
        (target_height - fitted_height) / 2,
        fitted_width,
        fitted_height,
    ]
}

/// The texture on the GPU and what the pass needs to know of it.
struct Loaded {
    bind_group: wgpu::BindGroup,
    size: (u32, u32),
    source_peak: f32,
}

/// What every texture of the pass is bound with.
struct Bindings {
    layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    sampler: wgpu::Sampler,
    mipmaps: Mipmaps,
}

/// Draws one image, fitted in the target, over a background.
pub struct ImagePass {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    bindings: Bindings,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    /// What is drawn when no image is set: a transparent pixel, so the pass shows its background.
    empty: Loaded,
    image: Option<Loaded>,
    /// sRGB-encoded, as a theme gives it.
    background: [f32; 3],
    /// Where the camera puts the image, in target pixels; fitted when there is none.
    placement: Option<[f32; 4]>,
}

impl ImagePass {
    #[must_use]
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("image_pass.wgsl"));
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("image pass uniforms"),
            size: size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("image pass"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                sampler_entry(2),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("image pass"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("image pass"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        let bindings = Bindings {
            layout: bind_group_layout,
            uniforms,
            sampler,
            mipmaps: Mipmaps::new(device),
        };
        // One transparent pixel with an empty size: the pass then draws its background alone.
        let empty = Loaded {
            size: (0, 0),
            ..bindings.load(device, queue, (1, 1), &[0; PIXEL_BYTES as usize], 1.0)
        };
        Self {
            shader,
            layout,
            bindings,
            pipelines: HashMap::new(),
            empty,
            image: None,
            background: [0.0; 3],
            placement: None,
        }
    }

    /// Where the image is drawn, in target pixels from the top-left corner: `[x, y, width, height]`. It may be
    /// larger than the target or partly outside it. `None` fits the image in the target ([`fit_rect`]).
    pub const fn set_placement(&mut self, rect: Option<[f32; 4]>) {
        self.placement = rect;
    }

    /// Uploads `prepared` with its mipmaps; it is what the next frames draw.
    pub fn set_image(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, prepared: &PreparedImage) {
        self.image = Some(self.bindings.load(
            device,
            queue,
            (prepared.width(), prepared.height()),
            prepared.bytes(),
            prepared.source_peak(),
        ));
    }

    /// Frees the image: the next frames draw the background alone.
    pub fn clear_image(&mut self) {
        self.image = None;
    }

    #[must_use]
    pub const fn has_image(&self) -> bool {
        self.image.is_some()
    }

    /// The colour around the image, sRGB-encoded as a theme gives it.
    pub const fn set_background(&mut self, srgb: [f32; 3]) {
        self.background = srgb;
    }

    fn pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        self.pipelines.entry(format).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("image pass"),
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

    /// Records the image, fitted in `target`, into `view`. Uniforms are written through `queue` before the
    /// caller submits.
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        target: FrameTarget,
    ) {
        let loaded = self.image.as_ref().unwrap_or(&self.empty);
        let primaries = output_primaries(target.color_space);
        #[allow(
            clippy::cast_precision_loss,
            reason = "texture and swap-chain edges are at most 16384, exact in f32"
        )]
        let fitted = fit_rect(loaded.size, (target.width, target.height)).map(|edge| edge as f32);
        // The camera's placement applies to an image only: without one, the empty rectangle draws nothing.
        let rect = self
            .placement
            .filter(|rect| self.image.is_some() && rect.iter().all(|edge| edge.is_finite()))
            .unwrap_or(fitted);
        let linear = self.background.map(|channel| srgb_eotf(f64::from(channel)));
        let background = atlas_color_core::matrix::mul_vec(&conversion(Primaries::Srgb, primaries), linear);
        #[allow(clippy::cast_possible_truncation, reason = "a colour of order 1")]
        let background = background.map(|channel| channel as f32);
        let uniforms = Uniforms {
            to_output: columns(&conversion(Primaries::Rec2020, primaries)),
            rect,
            background: [background[0], background[1], background[2], 1.0],
            headroom: if target.headroom.is_finite() {
                target.headroom.max(1.0)
            } else {
                1.0
            },
            source_peak: loaded.source_peak,
            mode: output_mode(target.color_space),
            padding: 0,
        };
        queue.write_buffer(&self.bindings.uniforms, 0, bytemuck::bytes_of(&uniforms));
        let bind_group = loaded.bind_group.clone();
        let pipeline = self.pipeline(device, target.format);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("image pass"),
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

    /// Renders into an offscreen `Rgba16Float` texture of `width` × `height`, encoded for `color_space` on a
    /// display of `headroom`, and reads it back: the measure the pass is tested with.
    ///
    /// # Errors
    ///
    /// Fails when the readback buffer cannot be mapped or read; see [`ReadbackError`].
    pub fn render_offscreen(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (width, height): (u32, u32),
        color_space: wgpu::SurfaceColorSpace,
        headroom: f32,
    ) -> Result<Snapshot, ReadbackError> {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("image pass offscreen"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TEXTURE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let target = FrameTarget {
            format: TEXTURE_FORMAT,
            color_space,
            width,
            height,
            headroom,
        };
        self.draw(device, queue, &mut encoder, &view, target);
        let staging = copy_to_buffer(device, &mut encoder, &texture);
        queue.submit([encoder.finish()]);
        read_staging(device, &staging, width, height)
    }
}

impl Bindings {
    /// Uploads premultiplied `Rgba16Float` `bytes` of `size` pixels, with their mipmaps.
    fn load(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (width, height): (u32, u32),
        bytes: &[u8],
        source_peak: f32,
    ) -> Loaded {
        let levels = u32::BITS - width.max(height).max(1).leading_zeros();
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("image"),
            size,
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TEXTURE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * PIXEL_BYTES),
                rows_per_image: Some(height),
            },
            size,
        );
        self.mipmaps.generate(device, queue, &texture, levels);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("image pass"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Loaded {
            bind_group,
            size: (width, height),
            source_peak,
        }
    }
}

const fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

const fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

/// Fills a texture's mipmap levels, each from the one above it.
struct Mipmaps {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl Mipmaps {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("mipmap.wgsl"));
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mipmap"),
            entries: &[texture_entry(0), sampler_entry(1)],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mipmap"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mipmap"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(TEXTURE_FORMAT.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mipmap"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        Self {
            pipeline,
            bind_group_layout,
            sampler,
        }
    }

    fn generate(&self, device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture, levels: u32) {
        if levels < 2 {
            return;
        }
        let level_view = |level: u32| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..wgpu::TextureViewDescriptor::default()
            })
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("mipmap"),
        });
        for level in 1..levels {
            let source = level_view(level - 1);
            let target = level_view(level);
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mipmap"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mipmap"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..wgpu::RenderPassDescriptor::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}
