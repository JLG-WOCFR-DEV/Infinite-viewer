//! Platform-independent half of the HDR viewport: a wgpu 30 surface created on a native layer the
//! spike owns, an HDR colour-space negotiation, the test pattern and GPU readback.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{Driver, NativeLayer, layer_events};
#[cfg(target_os = "macos")]
pub use macos::{Driver, NativeLayer, display_inventory, layer_events};
#[cfg(windows)]
pub use windows::{Driver, NativeLayer, layer_events};

use std::time::Instant;

use serde::Serialize;

/// A rectangle in the GPUI window's logical (point) space, origin top-left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct LogicalRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What the platform layer reports after a frame-sync.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct NativeSyncInfo {
    /// The host (GPUI) layer presents inside the current CA transaction (macOS). When true our
    /// transactional present lands in the very same compositor commit as the chrome.
    pub host_presents_with_transaction: Option<bool>,
    /// `-[NSView inLiveResize]` or the platform equivalent.
    pub in_live_resize: bool,
    /// The host window's content size in device pixels, as the native layer sees it.
    pub host_device_size: [u32; 2],
}

/// Preference order for surface colour spaces on `Rgba16Float`. The first entry the surface
/// advertises in `format_capabilities` wins.
const PREFERRED_COLOR_SPACES: &[wgpu::SurfaceColorSpace] = &[
    wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
    wgpu::SurfaceColorSpace::ExtendedDisplayP3,
    wgpu::SurfaceColorSpace::ExtendedSrgb,
    wgpu::SurfaceColorSpace::Bt2100Pq,
];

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

const fn shader_mode(color_space: wgpu::SurfaceColorSpace) -> u32 {
    match color_space {
        wgpu::SurfaceColorSpace::ExtendedSrgbLinear => 0,
        wgpu::SurfaceColorSpace::ExtendedSrgb => 1,
        wgpu::SurfaceColorSpace::ExtendedDisplayP3 => 2,
        wgpu::SurfaceColorSpace::Bt2100Pq => 3,
        wgpu::SurfaceColorSpace::DisplayP3 => 5,
        _ => 4,
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SurfaceReport {
    pub adapter: String,
    pub backend: String,
    pub format: String,
    pub color_space: String,
    pub is_hdr: bool,
    pub alpha_mode: String,
    pub present_mode: String,
    pub copy_src_supported: bool,
    /// Every (format, colour spaces) pair the surface advertised.
    pub format_capabilities: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct HdrInfoReport {
    pub tone_map_headroom: Option<f32>,
    pub headroom_current: Option<f32>,
    pub headroom_potential: Option<f32>,
    pub headroom_reference: Option<f32>,
    pub max_nits: Option<f32>,
    pub sdr_white_nits: Option<f32>,
    pub high_dynamic_range: Option<bool>,
}

impl HdrInfoReport {
    fn from_info(info: &wgpu::DisplayHdrInfo) -> Self {
        Self {
            tone_map_headroom: info.tone_map_headroom(),
            headroom_current: info.headroom.and_then(|h| h.current),
            headroom_potential: info.headroom.and_then(|h| h.potential),
            headroom_reference: info.headroom.and_then(|h| h.reference),
            max_nits: info.luminance.and_then(|l| l.max_nits),
            sdr_white_nits: info.luminance.and_then(|l| l.sdr_white_nits),
            high_dynamic_range: info.coarse.and_then(|c| c.high_dynamic_range),
        }
    }
}

/// One record per viewport sync (one per GPUI frame that painted the viewport).
#[derive(Clone, Debug, Serialize)]
pub struct FrameRecord {
    pub t_us: u64,
    pub frame: u32,
    pub logical: LogicalRect,
    pub scale: f32,
    /// What GPUI's layout asked for, in device pixels.
    pub expected_px: [u32; 2],
    /// What the swap chain was configured to when we presented.
    pub drawable_px: [u32; 2],
    pub reconfigured: bool,
    pub presented: bool,
    pub sync_us: u64,
    pub native: NativeSyncInfo,
    pub headroom: Option<f32>,
}

/// Values read back from the GPU, used to prove that > 1.0 and out-of-gamut values survive.
#[derive(Clone, Debug, Default, Serialize)]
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
    /// Distinct values across the banding row, quantised half vs f16 half.
    pub banding_unique_8bit: usize,
    pub banding_unique_f16: usize,
}

pub struct HdrViewport {
    native: NativeLayer,
    _instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    offscreen_pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    report: SurfaceReport,
    frame: u32,
    start: Instant,
    last_rect: Option<(LogicalRect, f32)>,
    pub animate: bool,
    /// The last present failed (occluded window, lost surface): re-render on the next poll.
    pub needs_retry: bool,
    hdr_info: HdrInfoReport,
}

impl HdrViewport {
    pub fn new(native: NativeLayer) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        // SAFETY: the native layer owns the target and outlives the surface (field order).
        let surface = unsafe { instance.create_surface_unsafe(native.surface_target()) }
            .map_err(|error| format!("create_surface_unsafe: {error}"))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|error| format!("request_adapter: {error}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("hdr-surface-spike"),
            ..Default::default()
        }))
        .map_err(|error| format!("request_device: {error}"))?;

        let caps = surface.get_capabilities(&adapter);
        let format_capabilities = caps
            .format_capabilities
            .iter()
            .map(|fc| (format!("{:?}", fc.format), format!("{:?}", fc.color_spaces)))
            .collect();

        // Rgba16Float + the best HDR colour space it advertises, else the best SDR config.
        let f16_spaces = caps.color_spaces(wgpu::TextureFormat::Rgba16Float);
        let hdr_choice = PREFERRED_COLOR_SPACES
            .iter()
            .copied()
            .find(|cs| cs.to_color_spaces().is_some_and(|flag| f16_spaces.contains(flag)));
        let pq_choice = caps
            .color_spaces(wgpu::TextureFormat::Rgb10a2Unorm)
            .contains(wgpu::SurfaceColorSpaces::BT2100_PQ)
            .then_some((wgpu::TextureFormat::Rgb10a2Unorm, wgpu::SurfaceColorSpace::Bt2100Pq));
        let (format, color_space) = hdr_choice
            .map(|cs| (wgpu::TextureFormat::Rgba16Float, cs))
            .or(pq_choice)
            .unwrap_or_else(|| {
                let format = caps
                    .formats
                    .iter()
                    .copied()
                    .find(|f| !f.is_srgb())
                    .unwrap_or(wgpu::TextureFormat::Bgra8Unorm);
                (format, wgpu::SurfaceColorSpace::Srgb)
            });
        let copy_src_supported = caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        let alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            caps.alpha_modes[0]
        };
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if copy_src_supported {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }
        let config = wgpu::SurfaceConfiguration {
            usage,
            format,
            color_space,
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        };

        let shader = device.create_shader_module(wgpu::include_wgsl!("../pattern.wgsl"));
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pattern uniforms"),
            size: size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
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
            label: None,
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let make_pipeline = |format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("pattern"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make_pipeline(format);
        let offscreen_pipeline = make_pipeline(wgpu::TextureFormat::Rgba16Float);

        let info = adapter.get_info();
        let report = SurfaceReport {
            adapter: info.name,
            backend: format!("{:?}", info.backend),
            format: format!("{format:?}"),
            color_space: format!("{color_space:?}"),
            is_hdr: color_space.is_hdr(),
            alpha_mode: format!("{alpha_mode:?}"),
            present_mode: "Fifo".to_owned(),
            copy_src_supported,
            format_capabilities,
        };
        let mut viewport = Self {
            native,
            _instance: instance,
            adapter,
            device,
            queue,
            surface,
            config,
            pipeline,
            offscreen_pipeline,
            uniforms,
            bind_group,
            report,
            frame: 0,
            start: Instant::now(),
            last_rect: None,
            animate: false,
            needs_retry: false,
            hdr_info: HdrInfoReport::default(),
        };
        viewport.refresh_hdr_info();
        Ok(viewport)
    }

    pub const fn report(&self) -> &SurfaceReport {
        &self.report
    }

    pub const fn hdr_info(&self) -> &HdrInfoReport {
        &self.hdr_info
    }

    pub const fn native(&self) -> &NativeLayer {
        &self.native
    }

    /// Re-query the display headroom (the window may have moved to another display, or the
    /// brightness / ambient-light state changed). Returns true when the value changed.
    pub fn refresh_hdr_info(&mut self) -> bool {
        let fresh = HdrInfoReport::from_info(&self.surface.display_hdr_info(&self.adapter));
        let changed = fresh.tone_map_headroom != self.hdr_info.tone_map_headroom
            || fresh.headroom_potential != self.hdr_info.headroom_potential;
        self.hdr_info = fresh;
        changed
    }

    fn headroom(&self) -> f32 {
        self.hdr_info.tone_map_headroom.unwrap_or(1.0).max(1.0)
    }

    fn uniforms_for(&self, width: u32, height: u32, mode: u32) -> Uniforms {
        let headroom = self.headroom();
        Uniforms {
            size: [width as f32, height as f32],
            headroom,
            ramp_max: (headroom * 1.25).max(4.0),
            mode,
            frame: self.frame,
            time: self.start.elapsed().as_secs_f32(),
            animate: u32::from(self.animate),
        }
    }

    /// Called from GPUI's paint phase, on the main thread, inside the frame that laid out the
    /// viewport. Moves the native layer to the viewport rect and presents a frame of that size.
    /// `force` re-renders even when nothing changed (animation, headroom change).
    pub fn sync(&mut self, rect: LogicalRect, scale: f32, force: bool) -> FrameRecord {
        let started = Instant::now();
        let expected = [
            ((rect.width * scale).round() as u32).max(1),
            ((rect.height * scale).round() as u32).max(1),
        ];
        let changed = self.last_rect != Some((rect, scale));
        let native = self.native.sync_frame(rect, scale);
        let mut reconfigured = false;
        if self.config.width != expected[0] || self.config.height != expected[1] {
            self.config.width = expected[0];
            self.config.height = expected[1];
            self.surface.configure(&self.device, &self.config);
            self.native.after_present();
            reconfigured = true;
        }
        let mut presented = false;
        if changed || force || reconfigured {
            presented = self.render_and_present(None).is_some();
            self.needs_retry = !presented;
            self.frame = self.frame.wrapping_add(1);
        }
        self.last_rect = Some((rect, scale));
        FrameRecord {
            t_us: self.start.elapsed().as_micros() as u64,
            frame: self.frame,
            logical: rect,
            scale,
            expected_px: expected,
            drawable_px: [self.config.width, self.config.height],
            reconfigured,
            presented,
            sync_us: started.elapsed().as_micros() as u64,
            native,
            headroom: self.hdr_info.tone_map_headroom,
        }
    }

    /// Renders a frame at the current geometry without any GPUI involvement (the chrome stays
    /// idle). Used with transactional presents off, as an engine-owned render loop would.
    pub fn render_independent(&mut self) -> FrameRecord {
        let started = Instant::now();
        let presented = self.render_and_present(None).is_some();
        self.frame = self.frame.wrapping_add(1);
        let (rect, scale) = self.last_rect.unwrap_or_default();
        FrameRecord {
            t_us: self.start.elapsed().as_micros() as u64,
            frame: self.frame,
            logical: rect,
            scale,
            expected_px: [self.config.width, self.config.height],
            drawable_px: [self.config.width, self.config.height],
            reconfigured: false,
            presented,
            sync_us: started.elapsed().as_micros() as u64,
            native: NativeSyncInfo::default(),
            headroom: self.hdr_info.tone_map_headroom,
        }
    }

    /// Renders one frame to the surface. With `readback`, the surface texture itself is copied
    /// back before presenting (requires COPY_SRC support).
    fn render_and_present(&mut self, readback: Option<&mut Option<ReadbackReport>>) -> Option<()> {
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return None;
            }
            other => {
                eprintln!("get_current_texture: {other:?}");
                return None;
            }
        };
        let (width, height) = (texture.texture.width(), texture.texture.height());
        let uniforms = self.uniforms_for(width, height, shader_mode(self.config.color_space));
        self.queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));
        let view = texture.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        draw(&mut encoder, &view, &self.pipeline, &self.bind_group);
        let staging = readback.is_some().then(|| copy_to_buffer(&self.device, &mut encoder, &texture.texture));
        self.queue.submit([encoder.finish()]);
        if let (Some(slot), Some(staging)) = (readback, staging) {
            if texture.texture.format() == wgpu::TextureFormat::Rgba16Float {
                *slot = Some(analyse(&self.device, &staging, width, height, "surface texture (pre-present)"));
            }
        }
        self.queue.present(texture);
        self.native.after_present();
        Some(())
    }

    /// Reads the presented surface texture back (if the surface allows COPY_SRC) and also renders
    /// the same pattern into an offscreen Rgba16Float target, in linear scRGB, for comparison.
    pub fn readback(&mut self) -> (Option<ReadbackReport>, ReadbackReport) {
        let mut surface_report = None;
        if self.report.copy_src_supported {
            let _presented = self.render_and_present(Some(&mut surface_report));
        }
        let (width, height) = (self.config.width.max(64), self.config.height.max(64));
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen readback"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let uniforms = self.uniforms_for(width, height, 0);
        self.queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));
        let view = target.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        draw(&mut encoder, &view, &self.offscreen_pipeline, &self.bind_group);
        let staging = copy_to_buffer(&self.device, &mut encoder, &target);
        self.queue.submit([encoder.finish()]);
        let offscreen = analyse(&self.device, &staging, width, height, "offscreen Rgba16Float (linear scRGB)");
        (surface_report, offscreen)
    }
}

fn draw(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, pipeline: &wgpu::RenderPipeline, bind_group: &wgpu::BindGroup) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("pattern"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    pass.draw(0..3, 0..1);
}

struct Staging {
    buffer: wgpu::Buffer,
    bytes_per_row: u32,
}

fn copy_to_buffer(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) -> Staging {
    let bytes_per_row = (texture.width() * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(bytes_per_row) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    Staging { buffer, bytes_per_row }
}

fn analyse(device: &wgpu::Device, staging: &Staging, width: u32, height: u32, source: &str) -> ReadbackReport {
    let slice = staging.buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _poll = device.poll(wgpu::PollType::wait_indefinitely());
    let Ok(data) = slice.get_mapped_range() else {
        return ReadbackReport { source: format!("{source} (map failed)"), ..Default::default() };
    };
    let texel = |x: u32, y: u32| -> [f32; 3] {
        let offset = (y * staging.bytes_per_row + x * 8) as usize;
        let channel = |i: usize| half::f16::from_le_bytes([data[offset + i * 2], data[offset + i * 2 + 1]]).to_f32();
        [channel(0), channel(1), channel(2)]
    };
    let at = |u: f32, v: f32| texel(((u * width as f32) as u32).min(width - 1), ((v * height as f32) as u32).min(height - 1));
    let ramp_y = (0.05 * height as f32) as u32;
    let ramp_max_value = (3..width - 3).map(|x| texel(x, ramp_y)[0]).fold(f32::MIN, f32::max);
    let step_patch_values = (0..10).map(|i| at((i as f32 + 0.5) / 10.0, 0.28)[0]).collect();
    let unique = |v: f32| {
        let y = (v * height as f32) as u32;
        let mut values: Vec<u16> = (3..width - 3)
            .map(|x| half::f16::from_f32(texel(x, y)[0]).to_bits())
            .collect();
        values.sort_unstable();
        values.dedup();
        values.len()
    };
    let report = ReadbackReport {
        source: source.to_owned(),
        width,
        height,
        ramp_max_value,
        ramp_first_value: texel(3, ramp_y)[0],
        step_patch_values,
        p3_green_wide: at(0.5 - 0.08, 0.43),
        p3_green_clipped: at(0.5 + 0.08, 0.43),
        rec2020_green_wide: at(0.5 - 0.08, 0.61),
        rec2020_green_clipped: at(0.5 + 0.08, 0.61),
        banding_unique_8bit: unique(0.76),
        banding_unique_f16: unique(0.88),
    };
    drop(data);
    staging.buffer.unmap();
    report
}
