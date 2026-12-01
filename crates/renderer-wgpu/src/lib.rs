#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

mod atlas;
mod hover;
mod mipmaps;
mod upload_budget;

pub use atlas::{AtlasAllocation, DynamicAtlasAllocator};
pub use hover::{HOVER_FALL_RATE, HOVER_LIFT_PX, HOVER_RISE_RATE, HoverState};
pub use mipmaps::{ATLAS_BLOCK_ALIGNMENT, ATLAS_MIP_LEVELS, MipRegion, edge_extended_block};
pub use upload_budget::{UploadBudget, UploadBudgetSnapshot};

use std::collections::{HashMap, HashSet, VecDeque};
use std::mem;
use std::time::{Duration, Instant};

use bytemuck::{Pod, Zeroable};
use viewport_engine::{
    COMPARE_MAX_ITEMS, Camera, LayoutMode, SceneNode, SpatialHash, WorldRect, compare_layout_rect,
};
use wgpu::util::DeviceExt;

pub const SYNTHETIC_INSTANCE_COUNT: u32 = 50_000;
const FRAME_LATENCY_WINDOW_SIZE: usize = 2_048;
const FRAME_LATENCY_BIN_US: usize = 50;
const FRAME_LATENCY_MAX_US: usize = 100_000;
const FRAME_LATENCY_BUCKET_COUNT: usize = FRAME_LATENCY_MAX_US / FRAME_LATENCY_BIN_US + 1;
pub const GRID_COLUMNS: usize = 12;
pub const GRID_CELL_HEIGHT: f64 = 196.0;
const CANVAS_GOLDEN_ANGLE: f32 = 2.399_963_1;
const CANVAS_RADIUS_SCALE: f64 = 92.0;
const CANVAS_RADIUS_OFFSET: f64 = 60.0;
const VERTICES_PER_INSTANCE: u32 = 6;
const ATLAS_PAGE_SIZE: [u32; 2] = [2_048, 2_048];
/// Edge-repeated margin around each preview: one texel at the smallest mip.
const ATLAS_PADDING: u32 = ATLAS_BLOCK_ALIGNMENT;
const ATLAS_MAX_PAGES: u32 = 8;
const MAX_UPLOAD_BYTES_PER_FRAME: u64 = 8 * 1_024 * 1_024;
const MAX_UPLOADS_PER_FRAME: u32 = 2;
pub const BROWSE_PREVIEW_LOD: u16 = 160;
pub const FOCUS_PREVIEW_LOD: u16 = 640;
/// Exponential rate (1/s) at which a newly arrived preview replaces its placeholder.
///
/// 95% after about 210 ms, the element-entry timing of the Presse motion guide.
/// Opacity only, so it is kept under reduced motion.
pub const PREVIEW_REVEAL_RATE: f32 = 14.0;
const PREVIEW_REVEAL_SETTLED: f32 = 0.004;
/// Reveal start for previews that should simply be shown.
const PREVIEW_ALREADY_REVEALED: f32 = -1.0e9;
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x4,
    1 => Float32x4,
    2 => Float32x4,
    3 => Uint32x2,
    4 => Float32x4,
    5 => Float32x4
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneVisibility {
    pub visible_asset_keys: Vec<u128>,
    pub overscan_asset_keys: Vec<u128>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridPageWindow {
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "residency, crop interaction, selection, and focus are independent renderer flags"
)]
pub struct SceneAsset {
    pub asset_key: u128,
    pub layout_index: usize,
    pub resident: bool,
    pub aspect_ratio: f32,
    pub color_seed: u32,
    pub quarter_turns: u8,
    pub straighten_degrees: f32,
    pub crop_rect: [f32; 4],
    pub crop_editing: bool,
    pub canvas_rect: Option<[f32; 4]>,
    pub selected: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PreviewKey {
    asset_key: u128,
    lod: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewUpload {
    key: PreviewKey,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct RenderInstance {
    rect: [f32; 4],
    color: [f32; 4],
    uv_rect: [f32; 4],
    texture_info: [u32; 2],
    crop_rect: [f32; 4],
    geometry_info: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CameraUniform {
    world_center: [f32; 2],
    viewport_size: [f32; 2],
    viewport_origin: [f32; 2],
    window_size: [f32; 2],
    zoom: f32,
    dpi_scale: f32,
    surface_style: [f32; 2],
    time_seconds: f32,
    reveal_rate: f32,
    _padding: [f32; 2],
    /// Instance index and start time of the hovered tile, then of the one
    /// settling back down; -1 means none.
    hover: [f32; 4],
    /// Level of the settling tile when it was left, rise and fall rates, lift
    /// in logical pixels (0 under reduced motion: the shadow alone changes).
    hover_motion: [f32; 4],
}

/// How tiles sit on the background: a soft drop shadow and rounded corners.
/// Both fade out automatically as tiles get small on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceStyle {
    pub shadow_opacity: f32,
    pub corner_radius_px: f32,
}

impl SurfaceStyle {
    /// Dark backgrounds need a denser shadow for the same perceived lift.
    pub const DARK: Self = Self {
        shadow_opacity: 0.55,
        corner_radius_px: 6.0,
    };
    pub const LIGHT: Self = Self {
        shadow_opacity: 0.16,
        corner_radius_px: 6.0,
    };
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        Self::DARK
    }
}

impl CameraUniform {
    #[must_use]
    pub const fn with_surface_style(mut self, style: SurfaceStyle) -> Self {
        self.surface_style = [style.shadow_opacity, style.corner_radius_px];
        self
    }

    #[must_use]
    pub fn from_camera(camera: Camera, viewport_origin: [f32; 2], window_size: [f32; 2]) -> Self {
        Self {
            world_center: [camera.world_center.x as f32, camera.world_center.y as f32],
            viewport_size: camera.viewport_px.to_array(),
            viewport_origin,
            window_size,
            zoom: camera.zoom() as f32,
            dpi_scale: camera.dpi_scale,
            surface_style: [
                SurfaceStyle::DARK.shadow_opacity,
                SurfaceStyle::DARK.corner_radius_px,
            ],
            time_seconds: 0.0,
            reveal_rate: PREVIEW_REVEAL_RATE,
            _padding: [0.0; 2],
            hover: [-1.0, 0.0, -1.0, 0.0],
            hover_motion: [0.0, HOVER_RISE_RATE, HOVER_FALL_RATE, HOVER_LIFT_PX],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderStats {
    pub instance_count: u32,
    pub frame_index: u64,
    pub upload_bytes: u64,
    pub last_frame_cpu_ms: f64,
    pub frame_sample_count: u32,
    pub frame_cpu_p50_ms: f64,
    pub frame_cpu_p95_ms: f64,
    pub frame_cpu_p99_ms: f64,
    pub frame_cpu_max_ms: f64,
    pub atlas_pages: u32,
    pub textured_assets: u32,
    pub deferred_uploads: u64,
}

impl Default for RenderStats {
    fn default() -> Self {
        Self {
            instance_count: SYNTHETIC_INSTANCE_COUNT,
            frame_index: 0,
            upload_bytes: 0,
            last_frame_cpu_ms: 0.0,
            frame_sample_count: 0,
            frame_cpu_p50_ms: 0.0,
            frame_cpu_p95_ms: 0.0,
            frame_cpu_p99_ms: 0.0,
            frame_cpu_max_ms: 0.0,
            atlas_pages: 1,
            textured_assets: 0,
            deferred_uploads: 0,
        }
    }
}

#[derive(Debug)]
struct FrameLatencyWindow {
    buckets: [u16; FRAME_LATENCY_BUCKET_COUNT],
    ring: [u16; FRAME_LATENCY_WINDOW_SIZE],
    len: usize,
    cursor: usize,
}

impl Default for FrameLatencyWindow {
    fn default() -> Self {
        Self {
            buckets: [0; FRAME_LATENCY_BUCKET_COUNT],
            ring: [0; FRAME_LATENCY_WINDOW_SIZE],
            len: 0,
            cursor: 0,
        }
    }
}

impl FrameLatencyWindow {
    fn observe(&mut self, elapsed: Duration) {
        let latency_us = elapsed.as_secs_f64() * 1_000_000.0;
        let bucket = if latency_us.is_finite() {
            ((latency_us.max(0.0) / FRAME_LATENCY_BIN_US as f64).floor() as usize)
                .min(FRAME_LATENCY_BUCKET_COUNT - 1)
        } else {
            FRAME_LATENCY_BUCKET_COUNT - 1
        };
        if self.len == FRAME_LATENCY_WINDOW_SIZE {
            let previous = usize::from(self.ring[self.cursor]);
            self.buckets[previous] = self.buckets[previous].saturating_sub(1);
        } else {
            self.len += 1;
        }
        self.ring[self.cursor] = bucket as u16;
        self.buckets[bucket] = self.buckets[bucket].saturating_add(1);
        self.cursor = (self.cursor + 1) % FRAME_LATENCY_WINDOW_SIZE;
    }

    fn percentile_ms(&self, quantile: f64) -> f64 {
        if self.len == 0 {
            return 0.0;
        }
        let rank = (quantile.clamp(0.0, 1.0) * self.len as f64).ceil().max(1.0) as u64;
        let mut cumulative = 0_u64;
        for (index, count) in self.buckets.iter().enumerate() {
            cumulative = cumulative.saturating_add(u64::from(*count));
            if cumulative >= rank {
                return index as f64 * FRAME_LATENCY_BIN_US as f64 / 1_000.0;
            }
        }
        FRAME_LATENCY_MAX_US as f64 / 1_000.0
    }

    fn maximum_ms(&self) -> f64 {
        self.buckets
            .iter()
            .rposition(|count| *count > 0)
            .map_or(0.0, |index| index as f64 * FRAME_LATENCY_BIN_US as f64 / 1_000.0)
    }
}

pub struct SyntheticRenderer {
    pipeline: wgpu::RenderPipeline,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    atlas_texture: wgpu::Texture,
    atlas_bind_group: wgpu::BindGroup,
    atlas_allocator: DynamicAtlasAllocator,
    atlas_allocations: HashMap<PreviewKey, AtlasAllocation>,
    pending_uploads: VecDeque<PreviewUpload>,
    upload_budget: UploadBudget,
    instance_buffer: wgpu::Buffer,
    capacity: u32,
    layout_mode: LayoutMode,
    scene_assets: Vec<SceneAsset>,
    scene_nodes: Vec<SceneNode>,
    scene_node_asset_indices: Vec<usize>,
    spatial_hash: SpatialHash,
    visible_indices: Vec<usize>,
    overscan_indices: Vec<usize>,
    frame_latency: FrameLatencyWindow,
    stats: RenderStats,
    clock_origin: Instant,
    reveal_started: HashMap<u128, f32>,
    mip_generator: mipmaps::MipGenerator,
    pending_mip_regions: Vec<MipRegion>,
    hover: HoverState,
    instance_index_by_asset: HashMap<u128, u32>,
    reduced_motion: bool,
}

/// Fraction of the preview shown `elapsed` seconds after it arrived.
#[must_use]
pub fn preview_reveal_progress(elapsed_seconds: f32, rate: f32) -> f32 {
    if rate <= 0.0 {
        return 1.0;
    }
    (1.0 - (-rate * elapsed_seconds.max(0.0)).exp()).clamp(0.0, 1.0)
}

/// A preview reveals only when the asset had no texture at all; a sharper
/// level of detail replacing a softer one must not flash the placeholder.
fn preview_starts_reveal(allocations: &HashMap<PreviewKey, AtlasAllocation>, asset_key: u128) -> bool {
    !allocations.keys().any(|key| key.asset_key == asset_key)
}

impl SyntheticRenderer {
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "GPU resources are constructed together so their layouts and ownership remain visibly consistent"
    )]
    pub fn new(device: &wgpu::Device, surface_format: wgpu::TextureFormat, capacity: u32) -> Self {
        let capacity = capacity.max(1);
        let instances = generate_instances(LayoutMode::Grid, capacity);
        let instance_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Atlas viewport instances"),
            contents: bytemuck::cast_slice(&instances),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        let camera = CameraUniform {
            world_center: [0.0; 2],
            viewport_size: [1.0; 2],
            viewport_origin: [0.0; 2],
            window_size: [1.0; 2],
            zoom: 1.0,
            dpi_scale: 1.0,
            surface_style: [0.0; 2],
            time_seconds: 0.0,
            reveal_rate: PREVIEW_REVEAL_RATE,
            _padding: [0.0; 2],
            hover: [-1.0, 0.0, -1.0, 0.0],
            hover_motion: [0.0, HOVER_RISE_RATE, HOVER_FALL_RATE, HOVER_LIFT_PX],
        };
        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Atlas camera uniform"),
            contents: bytemuck::bytes_of(&camera),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Atlas camera bind group layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Atlas camera bind group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let atlas_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Atlas preview texture array"),
            size: wgpu::Extent3d {
                width: ATLAS_PAGE_SIZE[0],
                height: ATLAS_PAGE_SIZE[1],
                depth_or_array_layers: ATLAS_MAX_PAGES,
            },
            mip_level_count: ATLAS_MIP_LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let mip_generator = mipmaps::MipGenerator::new(device, &atlas_texture, ATLAS_MAX_PAGES);
        let atlas_view = atlas_texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Atlas preview texture array view"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_array_layer: 0,
            array_layer_count: Some(ATLAS_MAX_PAGES),
            ..Default::default()
        });
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Atlas preview sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Atlas preview bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let atlas_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Atlas preview bind group"),
            layout: &atlas_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&atlas_sampler),
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/synthetic.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Atlas viewport pipeline layout"),
            bind_group_layouts: &[Some(&camera_layout), Some(&atlas_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Atlas viewport pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: mem::size_of::<RenderInstance>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &INSTANCE_ATTRIBUTES,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            camera_buffer,
            camera_bind_group,
            atlas_texture,
            atlas_bind_group,
            atlas_allocator: DynamicAtlasAllocator::with_alignment(
                ATLAS_PAGE_SIZE,
                ATLAS_PADDING,
                ATLAS_BLOCK_ALIGNMENT,
                ATLAS_MAX_PAGES,
            ),
            atlas_allocations: HashMap::new(),
            pending_uploads: VecDeque::new(),
            upload_budget: UploadBudget::new(MAX_UPLOAD_BYTES_PER_FRAME, MAX_UPLOADS_PER_FRAME),
            instance_buffer,
            capacity,
            layout_mode: LayoutMode::Grid,
            scene_assets: Vec::new(),
            scene_nodes: Vec::new(),
            scene_node_asset_indices: Vec::new(),
            spatial_hash: SpatialHash::new(256.0),
            visible_indices: Vec::with_capacity(512),
            overscan_indices: Vec::with_capacity(1_024),
            frame_latency: FrameLatencyWindow::default(),
            stats: RenderStats {
                instance_count: capacity,
                upload_bytes: instances.len() as u64 * mem::size_of::<RenderInstance>() as u64,
                ..RenderStats::default()
            },
            clock_origin: Instant::now(),
            reveal_started: HashMap::new(),
            mip_generator,
            pending_mip_regions: Vec::new(),
            hover: HoverState::default(),
            instance_index_by_asset: HashMap::new(),
            reduced_motion: false,
        }
    }

    fn clock_seconds(&self) -> f32 {
        self.clock_origin.elapsed().as_secs_f32()
    }

    /// Set the tile under a fine pointer. Returns whether it changed.
    pub fn set_hovered(&mut self, asset_key: Option<u128>) -> bool {
        let now = self.clock_seconds();
        self.hover.set(asset_key, now)
    }

    /// Under reduced motion a hovered tile does not move; its shadow still deepens.
    pub const fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
    }

    /// Whether a preview fade or a hover lift is still moving, so the frame
    /// loop must keep running.
    #[must_use]
    pub fn is_revealing(&self) -> bool {
        let now = self.clock_seconds();
        self.hover.is_animating(now)
            || self.reveal_started.values().any(|started| {
                preview_reveal_progress(now - started, PREVIEW_REVEAL_RATE) < 1.0 - PREVIEW_REVEAL_SETTLED
            })
    }

    pub fn set_layout(&mut self, queue: &wgpu::Queue, layout_mode: LayoutMode, instance_count: u32) {
        let instance_count = instance_count.clamp(1, self.capacity);
        let layout_changed = self.layout_mode != layout_mode;
        if !layout_changed && (!self.scene_assets.is_empty() || self.stats.instance_count == instance_count) {
            return;
        }

        self.layout_mode = layout_mode;
        self.rebuild_instances(queue, instance_count);
        self.rebuild_spatial_index();
    }

    pub fn set_scene(&mut self, queue: &wgpu::Queue, assets: &[SceneAsset]) {
        let active_keys = assets
            .iter()
            .take(self.capacity as usize)
            .filter(|asset| asset.resident)
            .map(|asset| asset.asset_key)
            .collect::<HashSet<_>>();
        let detail_keys = match self.layout_mode {
            LayoutMode::Focus => assets
                .iter()
                .find(|asset| asset.active)
                .map(|asset| asset.asset_key)
                .into_iter()
                .collect::<HashSet<_>>(),
            LayoutMode::Compare => assets
                .iter()
                .filter(|asset| asset.selected)
                .take(COMPARE_MAX_ITEMS)
                .map(|asset| asset.asset_key)
                .collect(),
            LayoutMode::Grid | LayoutMode::Canvas => HashSet::new(),
        };
        self.pending_uploads.retain(|upload| {
            active_keys.contains(&upload.key.asset_key)
                && (upload.key.lod <= BROWSE_PREVIEW_LOD || detail_keys.contains(&upload.key.asset_key))
        });
        let evicted = self
            .atlas_allocations
            .keys()
            .copied()
            .filter(|key| {
                !active_keys.contains(&key.asset_key)
                    || (key.lod > BROWSE_PREVIEW_LOD && !detail_keys.contains(&key.asset_key))
            })
            .collect::<Vec<_>>();
        for key in evicted {
            if let Some(allocation) = self.atlas_allocations.remove(&key) {
                self.atlas_allocator.deallocate(allocation);
            }
        }

        self.scene_assets.clear();
        self.scene_assets
            .extend(assets.iter().copied().take(self.capacity as usize));
        self.rebuild_instances(queue, self.stats.instance_count.max(1));
        self.rebuild_spatial_index();
        self.update_textured_asset_count();
    }

    /// Update the crop overlay for a resident scene asset without replacing
    /// the complete scene payload. Crop editing keeps the asset's outer
    /// bounds stable, so rebuilding the spatial index is unnecessary while
    /// the drag is active.
    #[allow(
        clippy::float_cmp,
        reason = "only a bit-identical crop may skip the corresponding GPU instance-buffer update"
    )]
    pub fn update_asset_crop(&mut self, queue: &wgpu::Queue, asset_key: u128, crop_rect: [f32; 4]) -> bool {
        let Some(asset) = self
            .scene_assets
            .iter_mut()
            .find(|asset| asset.asset_key == asset_key && asset.crop_editing)
        else {
            return false;
        };

        if asset.crop_rect == crop_rect {
            return true;
        }

        asset.crop_rect = crop_rect;
        self.rebuild_instances(queue, self.stats.instance_count.max(1));
        true
    }

    /// Moves one scene asset directly in Canvas space and refreshes both GPU instances and the
    /// CPU spatial index. Other layouts never consult this freeform rectangle.
    pub fn update_asset_canvas_rect(
        &mut self,
        queue: &wgpu::Queue,
        asset_key: u128,
        canvas_rect: [f32; 4],
    ) -> bool {
        if self.layout_mode != LayoutMode::Canvas
            || !canvas_rect.into_iter().all(f32::is_finite)
            || canvas_rect[2] <= 0.0
            || canvas_rect[3] <= 0.0
        {
            return false;
        }
        let Some(asset) = self
            .scene_assets
            .iter_mut()
            .find(|asset| asset.asset_key == asset_key)
        else {
            return false;
        };
        asset.canvas_rect = Some(canvas_rect);
        self.rebuild_instances(queue, self.stats.instance_count.max(1));
        self.rebuild_spatial_index();
        true
    }

    /// Queues an RGBA8 preview upload for a resident asset.
    ///
    /// # Errors
    ///
    /// Returns `Ok(false)` when the asset left the resident scene before the upload reached the
    /// renderer. Returns an error when the LOD or dimensions are zero, the preview exceeds an atlas
    /// page, or the byte length does not match the declared dimensions.
    pub fn queue_preview(
        &mut self,
        asset_key: u128,
        lod: u16,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<bool, String> {
        if !is_resident_preview_target(&self.scene_assets, asset_key) {
            return Ok(false);
        }
        if lod == 0 {
            return Err("preview LOD must be greater than zero".to_owned());
        }
        if width == 0 || height == 0 {
            return Err("preview dimensions must be greater than zero".to_owned());
        }
        if width > ATLAS_PAGE_SIZE[0] || height > ATLAS_PAGE_SIZE[1] {
            return Err(format!(
                "preview {width}x{height} exceeds atlas page {}x{}",
                ATLAS_PAGE_SIZE[0], ATLAS_PAGE_SIZE[1]
            ));
        }
        let expected_len = u64::from(width)
            .saturating_mul(u64::from(height))
            .saturating_mul(4);
        if u64::try_from(rgba.len()).unwrap_or(u64::MAX) != expected_len {
            return Err(format!(
                "preview byte length mismatch: expected {expected_len}, got {}",
                rgba.len()
            ));
        }
        let key = PreviewKey { asset_key, lod };
        self.pending_uploads.retain(|pending| pending.key != key);
        self.pending_uploads.push_back(PreviewUpload {
            key,
            width,
            height,
            rgba,
        });
        Ok(true)
    }

    pub fn process_preview_uploads(&mut self, queue: &wgpu::Queue) {
        self.upload_budget.begin_frame();
        let mut scene_changed = false;
        while let Some(front) = self.pending_uploads.front() {
            let byte_len = u64::try_from(front.rgba.len()).unwrap_or(u64::MAX);
            if !self.upload_budget.try_reserve(byte_len) {
                break;
            }
            let Some(upload) = self.pending_uploads.pop_front() else {
                break;
            };
            let allocation = match self.atlas_allocations.get(&upload.key).copied() {
                Some(existing) if existing.width == upload.width && existing.height == upload.height => {
                    existing
                }
                existing => {
                    if let Some(existing) = existing {
                        self.atlas_allocations.remove(&upload.key);
                        self.atlas_allocator.deallocate(existing);
                        scene_changed = true;
                    }
                    let Some(created) = self.atlas_allocator.allocate([upload.width, upload.height]) else {
                        continue;
                    };
                    if preview_starts_reveal(&self.atlas_allocations, upload.key.asset_key) {
                        let now = self.clock_seconds();
                        self.reveal_started.insert(upload.key.asset_key, now);
                    }
                    self.atlas_allocations.insert(upload.key, created);
                    scene_changed = true;
                    created
                }
            };
            // Write the whole aligned block, padding filled with repeated edge
            // pixels, so every mip level of this preview is self-contained.
            let block = allocation.padded_block(ATLAS_PADDING, ATLAS_BLOCK_ALIGNMENT);
            let pixels = edge_extended_block(
                &upload.rgba,
                [upload.width, upload.height],
                [block[2], block[3]],
                [allocation.x - block[0], allocation.y - block[1]],
            );
            if pixels.is_empty() {
                continue;
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atlas_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: block[0],
                        y: block[1],
                        z: allocation.page,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(block[2].saturating_mul(4)),
                    rows_per_image: Some(block[3]),
                },
                wgpu::Extent3d {
                    width: block[2],
                    height: block[3],
                    depth_or_array_layers: 1,
                },
            );
            self.pending_mip_regions.push(MipRegion {
                page: allocation.page,
                block,
            });
            self.stats.upload_bytes = self.stats.upload_bytes.saturating_add(byte_len);
        }

        let budget = self.upload_budget.snapshot();
        self.stats.atlas_pages = self.atlas_allocator.page_count();
        self.stats.deferred_uploads = budget.deferred_uploads;
        if scene_changed {
            self.update_textured_asset_count();
            self.rebuild_instances(queue, self.stats.instance_count.max(1));
        }
    }

    pub fn update_camera(&mut self, queue: &wgpu::Queue, mut camera: CameraUniform) {
        let now = self.clock_seconds();
        camera.time_seconds = now;
        let instance_index = |key: Option<u128>| {
            key.and_then(|key| self.instance_index_by_asset.get(&key))
                .map_or(-1.0, |index| *index as f32)
        };
        camera.hover = [
            instance_index(self.hover.current()),
            self.hover.current_since(),
            instance_index(self.hover.previous()),
            self.hover.previous_since(),
        ];
        camera.hover_motion = [
            self.hover.previous_level(),
            HOVER_RISE_RATE,
            HOVER_FALL_RATE,
            if self.reduced_motion { 0.0 } else { HOVER_LIFT_PX },
        ];
        // Forget reveals that have finished so the map stays small.
        self.reveal_started.retain(|_, started| {
            preview_reveal_progress(now - *started, PREVIEW_REVEAL_RATE) < 1.0 - PREVIEW_REVEAL_SETTLED
        });
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
    }

    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clear_color: wgpu::Color,
        scissor: [u32; 4],
    ) {
        if !self.pending_mip_regions.is_empty() {
            self.mip_generator.encode(encoder, &self.pending_mip_regions);
            self.pending_mip_regions.clear();
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Atlas viewport pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear_color),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        if scissor[2] > 0 && scissor[3] > 0 {
            pass.set_scissor_rect(scissor[0], scissor[1], scissor[2], scissor[3]);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(1, &self.atlas_bind_group, &[]);
            pass.set_vertex_buffer(0, self.instance_buffer.slice(..));
            pass.draw(0..VERTICES_PER_INSTANCE, 0..self.stats.instance_count);
        }

        self.stats.frame_index = self.stats.frame_index.saturating_add(1);
    }

    pub fn record_frame_time(&mut self, elapsed: Duration) {
        self.stats.last_frame_cpu_ms = elapsed.as_secs_f64() * 1_000.0;
        self.frame_latency.observe(elapsed);
        self.stats.frame_sample_count = self.frame_latency.len as u32;
        self.stats.frame_cpu_p50_ms = self.frame_latency.percentile_ms(0.50);
        self.stats.frame_cpu_p95_ms = self.frame_latency.percentile_ms(0.95);
        self.stats.frame_cpu_p99_ms = self.frame_latency.percentile_ms(0.99);
        self.stats.frame_cpu_max_ms = self.frame_latency.maximum_ms();
    }

    #[must_use]
    pub const fn stats(&self) -> RenderStats {
        self.stats
    }

    #[must_use]
    pub fn hit_test(&self, world_point: [f64; 2]) -> Option<u128> {
        hit_test_scene(self.layout_mode, &self.scene_assets, world_point)
    }

    #[must_use]
    pub fn asset_rect(&self, asset_key: u128) -> Option<[f64; 4]> {
        scene_asset_rect(self.layout_mode, &self.scene_assets, asset_key)
    }

    pub fn visibility(&mut self, camera: Camera, overscan_scale: f64) -> SceneVisibility {
        query_scene_visibility(
            &mut self.spatial_hash,
            &self.scene_nodes,
            camera,
            overscan_scale,
            &mut self.visible_indices,
            &mut self.overscan_indices,
        );
        SceneVisibility {
            visible_asset_keys: self
                .visible_indices
                .iter()
                .filter_map(|&node_index| {
                    let asset_index = *self.scene_node_asset_indices.get(node_index)?;
                    self.scene_assets.get(asset_index).map(|asset| asset.asset_key)
                })
                .collect(),
            overscan_asset_keys: self
                .overscan_indices
                .iter()
                .filter_map(|&node_index| {
                    let asset_index = *self.scene_node_asset_indices.get(node_index)?;
                    self.scene_assets.get(asset_index).map(|asset| asset.asset_key)
                })
                .collect(),
        }
    }

    fn rebuild_spatial_index(&mut self) {
        let (nodes, asset_indices) = build_scene_nodes(self.layout_mode, &self.scene_assets);
        self.scene_nodes = nodes;
        self.scene_node_asset_indices = asset_indices;
        self.spatial_hash.rebuild(&self.scene_nodes);
        self.visible_indices.clear();
        self.overscan_indices.clear();
    }

    fn update_textured_asset_count(&mut self) {
        let unique_assets = self
            .atlas_allocations
            .keys()
            .map(|key| key.asset_key)
            .collect::<HashSet<_>>()
            .len();
        self.stats.textured_assets = u32::try_from(unique_assets).unwrap_or(u32::MAX);
    }

    fn rebuild_instances(&mut self, queue: &wgpu::Queue, fallback_instance_count: u32) {
        self.instance_index_by_asset.clear();
        let instances = if self.scene_assets.is_empty() {
            generate_instances(self.layout_mode, fallback_instance_count.clamp(1, self.capacity))
        } else {
            let (instances, keys) = generate_scene_instances_with_keys(
                self.layout_mode,
                &self.scene_assets,
                &self.atlas_allocations,
                &self.reveal_started,
            );
            self.instance_index_by_asset.extend(
                keys.into_iter()
                    .enumerate()
                    .map(|(index, key)| (key, u32::try_from(index).unwrap_or(u32::MAX))),
            );
            instances
        };
        queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&instances));
        self.stats.instance_count = u32::try_from(instances.len()).unwrap_or(self.capacity);
        self.stats.upload_bytes = self
            .stats
            .upload_bytes
            .saturating_add(instances.len() as u64 * mem::size_of::<RenderInstance>() as u64);
    }
}

fn is_resident_preview_target(scene_assets: &[SceneAsset], asset_key: u128) -> bool {
    scene_assets
        .iter()
        .any(|asset| asset.asset_key == asset_key && asset.resident)
}

fn build_scene_nodes(layout_mode: LayoutMode, assets: &[SceneAsset]) -> (Vec<SceneNode>, Vec<usize>) {
    let capacity = if layout_mode == LayoutMode::Compare {
        COMPARE_MAX_ITEMS.min(assets.len())
    } else {
        assets.len()
    };
    let mut nodes = Vec::with_capacity(capacity);
    let mut asset_indices = Vec::with_capacity(capacity);
    let compare_count = assets
        .iter()
        .filter(|asset| asset.selected)
        .take(COMPARE_MAX_ITEMS)
        .count();
    let mut compare_index = 0;
    for (asset_index, asset) in assets.iter().enumerate() {
        let layout_index = match layout_mode {
            LayoutMode::Focus if !asset.active => continue,
            LayoutMode::Compare if !asset.selected || compare_index >= COMPARE_MAX_ITEMS => continue,
            LayoutMode::Compare => {
                let index = compare_index;
                compare_index += 1;
                index
            }
            LayoutMode::Grid | LayoutMode::Canvas | LayoutMode::Focus => asset.layout_index,
        };
        let rect = scene_rect_for_asset(layout_mode, asset, layout_index, compare_count);
        nodes.push(SceneNode {
            id: u64::try_from(asset_index).unwrap_or(u64::MAX),
            bounds: world_rect_from_scene_rect(rect),
            z_index: asset_index as f32,
        });
        asset_indices.push(asset_index);
    }
    (nodes, asset_indices)
}

fn query_scene_visibility(
    spatial_hash: &mut SpatialHash,
    nodes: &[SceneNode],
    camera: Camera,
    overscan_scale: f64,
    visible: &mut Vec<usize>,
    overscan: &mut Vec<usize>,
) {
    spatial_hash.query_into(nodes, camera.world_bounds(), visible);
    spatial_hash.query_into(nodes, camera.overscan_world_bounds(overscan_scale), overscan);

    sort_indices_by_camera_distance(visible, nodes, camera);
    let visible_set = visible.iter().copied().collect::<HashSet<_>>();
    overscan.retain(|index| !visible_set.contains(index));
    sort_indices_by_camera_distance(overscan, nodes, camera);
}

fn sort_indices_by_camera_distance(indices: &mut [usize], nodes: &[SceneNode], camera: Camera) {
    indices.sort_by(|left, right| {
        let left_distance = node_center_distance_squared(nodes[*left], camera);
        let right_distance = node_center_distance_squared(nodes[*right], camera);
        left_distance
            .total_cmp(&right_distance)
            .then_with(|| left.cmp(right))
    });
}

fn node_center_distance_squared(node: SceneNode, camera: Camera) -> f64 {
    let center_x = (node.bounds.min_x + node.bounds.max_x) * 0.5;
    let center_y = (node.bounds.min_y + node.bounds.max_y) * 0.5;
    let delta_x = center_x - camera.world_center.x;
    let delta_y = center_y - camera.world_center.y;
    delta_x.mul_add(delta_x, delta_y * delta_y)
}

fn world_rect_from_scene_rect(rect: [f32; 4]) -> WorldRect {
    WorldRect {
        min_x: f64::from(rect[0]),
        min_y: f64::from(rect[1]),
        max_x: f64::from(rect[0] + rect[2]),
        max_y: f64::from(rect[1] + rect[3]),
    }
}

#[cfg(test)]
fn generate_scene_instances(
    layout_mode: LayoutMode,
    assets: &[SceneAsset],
    allocations: &HashMap<PreviewKey, AtlasAllocation>,
    reveal_started: &HashMap<u128, f32>,
) -> Vec<RenderInstance> {
    generate_scene_instances_with_keys(layout_mode, assets, allocations, reveal_started).0
}

/// Scene instances and, at the same index, the asset each one draws.
fn generate_scene_instances_with_keys(
    layout_mode: LayoutMode,
    assets: &[SceneAsset],
    allocations: &HashMap<PreviewKey, AtlasAllocation>,
    reveal_started: &HashMap<u128, f32>,
) -> (Vec<RenderInstance>, Vec<u128>) {
    let compare_count = assets
        .iter()
        .filter(|asset| asset.selected)
        .take(COMPARE_MAX_ITEMS)
        .count();
    let mut compare_index = 0;
    assets
        .iter()
        .filter_map(|asset| {
            let layout_index = match layout_mode {
                LayoutMode::Focus if !asset.active => return None,
                LayoutMode::Compare if !asset.selected || compare_index >= COMPARE_MAX_ITEMS => return None,
                LayoutMode::Compare => {
                    let index = compare_index;
                    compare_index += 1;
                    index
                }
                LayoutMode::Grid | LayoutMode::Canvas | LayoutMode::Focus => asset.layout_index,
            };
            let oriented_aspect = oriented_aspect_ratio(asset.aspect_ratio, asset.quarter_turns);
            let rect = scene_rect_for_asset(layout_mode, asset, layout_index, compare_count);
            let allocation =
                allocation_for_asset(allocations, asset.asset_key, desired_preview_lod(layout_mode));
            // A textured tile fades in from its neutral placeholder, never from
            // the selection colour.
            let color = if asset.selected && allocation.is_none() {
                [0.91, 0.85, 0.47, 1.0]
            } else {
                seeded_color(asset.color_seed)
            };
            let mut instance = instance_from_parts(
                rect,
                color,
                allocation,
                asset.selected,
                asset.active,
                asset.quarter_turns,
                asset.straighten_degrees,
                oriented_aspect,
                asset.crop_rect,
                asset.crop_editing,
            );
            instance.geometry_info[2] = reveal_started
                .get(&asset.asset_key)
                .copied()
                .unwrap_or(PREVIEW_ALREADY_REVEALED);
            Some((instance, asset.asset_key))
        })
        .unzip()
}

const fn desired_preview_lod(layout_mode: LayoutMode) -> u16 {
    match layout_mode {
        LayoutMode::Compare | LayoutMode::Focus => FOCUS_PREVIEW_LOD,
        LayoutMode::Grid | LayoutMode::Canvas => BROWSE_PREVIEW_LOD,
    }
}

fn scene_rect_for_asset(
    layout_mode: LayoutMode,
    asset: &SceneAsset,
    layout_index: usize,
    compare_count: usize,
) -> [f32; 4] {
    if layout_mode == LayoutMode::Canvas
        && let Some(canvas_rect) = asset.canvas_rect
    {
        return canvas_rect;
    }
    scene_rect(
        layout_mode,
        layout_index,
        asset.color_seed,
        effective_aspect_ratio(
            asset.aspect_ratio,
            asset.quarter_turns,
            asset.crop_rect,
            asset.crop_editing,
        ),
        compare_count,
    )
}

fn allocation_for_asset(
    allocations: &HashMap<PreviewKey, AtlasAllocation>,
    asset_key: u128,
    desired_lod: u16,
) -> Option<AtlasAllocation> {
    allocations
        .get(&PreviewKey {
            asset_key,
            lod: desired_lod,
        })
        .copied()
        .or_else(|| {
            allocations
                .iter()
                .filter(|(key, _)| key.asset_key == asset_key && key.lod <= desired_lod)
                .max_by_key(|(key, _)| key.lod)
                .map(|(_, allocation)| *allocation)
        })
        .or_else(|| {
            allocations
                .iter()
                .filter(|(key, _)| key.asset_key == asset_key)
                .min_by_key(|(key, _)| key.lod)
                .map(|(_, allocation)| *allocation)
        })
}

fn effective_aspect_ratio(
    aspect_ratio: f32,
    quarter_turns: u8,
    crop_rect: [f32; 4],
    crop_editing: bool,
) -> f32 {
    let oriented = oriented_aspect_ratio(aspect_ratio, quarter_turns);
    if crop_editing {
        return oriented;
    }
    let crop_width = crop_rect[2].clamp(0.000_1, 1.0);
    let crop_height = crop_rect[3].clamp(0.000_1, 1.0);
    (oriented * crop_width / crop_height).clamp(0.1, 10.0)
}

fn oriented_aspect_ratio(aspect_ratio: f32, quarter_turns: u8) -> f32 {
    let base = aspect_ratio.clamp(0.1, 10.0);
    if quarter_turns % 2 == 1 { 1.0 / base } else { base }
}

#[must_use]
pub fn grid_page_window(
    camera: Camera,
    total_assets: usize,
    page_size: usize,
    max_pages: usize,
) -> GridPageWindow {
    if total_assets == 0 {
        return GridPageWindow { offset: 0, limit: 0 };
    }

    let page_size = page_size.max(1);
    let max_pages = max_pages.max(1);
    let bounds = camera.overscan_world_bounds(1.75);
    let first_row = (bounds.min_y / GRID_CELL_HEIGHT).floor().max(0.0) as usize;
    let last_row = (bounds.max_y / GRID_CELL_HEIGHT).ceil().max(0.0) as usize;
    let first_index = first_row.saturating_mul(GRID_COLUMNS);
    let end_index = last_row
        .saturating_add(1)
        .saturating_mul(GRID_COLUMNS)
        .min(total_assets);
    let last_page_offset = ((total_assets - 1) / page_size) * page_size;
    let offset = ((first_index / page_size) * page_size).min(last_page_offset);
    let required = end_index.saturating_sub(offset).max(page_size);
    let page_count = required.div_ceil(page_size).clamp(1, max_pages);
    let limit = page_count
        .saturating_mul(page_size)
        .min(total_assets.saturating_sub(offset));

    GridPageWindow { offset, limit }
}

#[must_use]
pub fn canvas_page_window(
    camera: Camera,
    total_assets: usize,
    page_size: usize,
    max_pages: usize,
) -> GridPageWindow {
    if total_assets == 0 {
        return GridPageWindow { offset: 0, limit: 0 };
    }

    let page_size = page_size.max(1);
    let max_pages = max_pages.max(1);
    let radius = camera.world_center.length();
    let radial_index = ((radius - CANVAS_RADIUS_OFFSET).max(0.0) / CANVAS_RADIUS_SCALE).powi(2);
    let target_index = (radial_index.round() as usize).min(total_assets - 1);
    let target_page = target_index / page_size;
    let last_page = (total_assets - 1) / page_size;
    let first_page = target_page
        .saturating_sub(max_pages / 2)
        .min(last_page.saturating_sub(max_pages - 1));
    let offset = first_page.saturating_mul(page_size);
    let limit = page_size
        .saturating_mul(max_pages)
        .min(total_assets.saturating_sub(offset));

    GridPageWindow { offset, limit }
}

fn scene_rect(
    layout_mode: LayoutMode,
    index: usize,
    color_seed: u32,
    aspect_ratio: f32,
    item_count: usize,
) -> [f32; 4] {
    match layout_mode {
        LayoutMode::Grid => {
            let columns = GRID_COLUMNS;
            let column = index % columns;
            let row = index / columns;
            let cell_width = 184.0_f32;
            let cell_height = GRID_CELL_HEIGHT as f32;
            let max_width = 160.0_f32;
            let max_height = 164.0_f32;
            let (width, height) = if aspect_ratio >= max_width / max_height {
                (max_width, max_width / aspect_ratio)
            } else {
                (max_height * aspect_ratio, max_height)
            };
            [
                (cell_width - width).mul_add(0.5, column as f32 * cell_width),
                (cell_height - height).mul_add(0.5, row as f32 * cell_height),
                width,
                height,
            ]
        }
        LayoutMode::Canvas => {
            let seed = color_seed as f32;
            let width = 170.0 + (seed % 110.0);
            let height = width / aspect_ratio;
            let angle = index as f32 * CANVAS_GOLDEN_ANGLE;
            let radius = (index as f32)
                .sqrt()
                .mul_add(CANVAS_RADIUS_SCALE as f32, CANVAS_RADIUS_OFFSET as f32);
            [
                angle.cos().mul_add(radius, -(width * 0.5)),
                angle.sin().mul_add(radius, -(height * 0.5)),
                width,
                height,
            ]
        }
        LayoutMode::Compare => compare_layout_rect(index, item_count, aspect_ratio),
        LayoutMode::Focus => {
            let (width, height) = if aspect_ratio >= 1.0 {
                (1_024.0, 1_024.0 / aspect_ratio)
            } else {
                (1_024.0 * aspect_ratio, 1_024.0)
            };
            [-width * 0.5, -height * 0.5, width, height]
        }
    }
}

fn hit_test_scene(layout_mode: LayoutMode, assets: &[SceneAsset], world_point: [f64; 2]) -> Option<u128> {
    if layout_mode == LayoutMode::Compare {
        let compared = assets
            .iter()
            .filter(|asset| asset.selected)
            .take(COMPARE_MAX_ITEMS)
            .collect::<Vec<_>>();
        let item_count = compared.len();
        return compared.iter().enumerate().rev().find_map(|(index, asset)| {
            let rect = scene_rect_for_asset(layout_mode, asset, index, item_count);
            point_in_rect(world_point, rect).then_some(asset.asset_key)
        });
    }

    assets.iter().rev().find_map(|asset| {
        if layout_mode == LayoutMode::Focus && !asset.active {
            return None;
        }
        let rect = scene_rect_for_asset(layout_mode, asset, asset.layout_index, 0);
        point_in_rect(world_point, rect).then_some(asset.asset_key)
    })
}

fn scene_asset_rect(layout_mode: LayoutMode, assets: &[SceneAsset], asset_key: u128) -> Option<[f64; 4]> {
    if layout_mode == LayoutMode::Compare {
        let compared = assets
            .iter()
            .filter(|asset| asset.selected)
            .take(COMPARE_MAX_ITEMS)
            .collect::<Vec<_>>();
        let item_count = compared.len();
        return compared
            .iter()
            .enumerate()
            .find(|(_, asset)| asset.asset_key == asset_key)
            .map(|(index, asset)| {
                scene_rect_for_asset(layout_mode, asset, index, item_count).map(f64::from)
            });
    }

    assets
        .iter()
        .find(|asset| asset.asset_key == asset_key && (layout_mode != LayoutMode::Focus || asset.active))
        .map(|asset| scene_rect_for_asset(layout_mode, asset, asset.layout_index, 0).map(f64::from))
}

fn point_in_rect(point: [f64; 2], rect: [f32; 4]) -> bool {
    let min_x = f64::from(rect[0]);
    let min_y = f64::from(rect[1]);
    let max_x = min_x + f64::from(rect[2]);
    let max_y = min_y + f64::from(rect[3]);
    point[0] >= min_x && point[0] <= max_x && point[1] >= min_y && point[1] <= max_y
}

#[allow(
    clippy::too_many_arguments,
    reason = "this leaf constructor maps independent hot-path values directly into one GPU instance"
)]
fn instance_from_parts(
    rect: [f32; 4],
    color: [f32; 4],
    allocation: Option<AtlasAllocation>,
    selected: bool,
    active: bool,
    quarter_turns: u8,
    straighten_degrees: f32,
    oriented_aspect: f32,
    crop_rect: [f32; 4],
    crop_editing: bool,
) -> RenderInstance {
    let mut flags = (u32::from(quarter_turns % 4) << 2)
        | (u32::from(selected) << 1)
        | (u32::from(crop_editing) << 4)
        | (u32::from(active) << 5);
    let (uv_rect, layer) = allocation.map_or(([0.0, 0.0, 1.0, 1.0], 0), |slot| {
        flags |= 1;
        (
            [
                slot.x as f32 / ATLAS_PAGE_SIZE[0] as f32,
                slot.y as f32 / ATLAS_PAGE_SIZE[1] as f32,
                slot.width as f32 / ATLAS_PAGE_SIZE[0] as f32,
                slot.height as f32 / ATLAS_PAGE_SIZE[1] as f32,
            ],
            slot.page,
        )
    });
    RenderInstance {
        rect,
        color,
        uv_rect,
        texture_info: [layer, flags],
        crop_rect,
        geometry_info: [
            straighten_degrees.to_radians(),
            oriented_aspect.clamp(0.1, 10.0),
            PREVIEW_ALREADY_REVEALED,
            0.0,
        ],
    }
}

fn seeded_color(seed: u32) -> [f32; 4] {
    let red = ((seed & 0xff) as f32 / 255.0).mul_add(0.16, 0.18);
    let green = (((seed >> 8) & 0xff) as f32 / 255.0).mul_add(0.15, 0.18);
    let blue = (((seed >> 16) & 0xff) as f32 / 255.0).mul_add(0.14, 0.17);
    [red, green, blue, 1.0]
}

fn generate_instances(layout_mode: LayoutMode, instance_count: u32) -> Vec<RenderInstance> {
    match layout_mode {
        LayoutMode::Grid => generate_grid(instance_count),
        LayoutMode::Canvas => generate_canvas(instance_count),
        LayoutMode::Compare => generate_compare(instance_count.min(COMPARE_MAX_ITEMS as u32)),
        LayoutMode::Focus => generate_grid(1),
    }
}

fn generate_compare(instance_count: u32) -> Vec<RenderInstance> {
    let instance_count = instance_count.max(1);
    (0..instance_count)
        .map(|index| {
            let aspect_ratio = match index % 3 {
                0 => 4.0 / 3.0,
                1 => 3.0 / 4.0,
                _ => 1.0,
            };
            instance_from_parts(
                compare_layout_rect(index as usize, instance_count as usize, aspect_ratio),
                card_color(index),
                None,
                false,
                false,
                0,
                0.0,
                aspect_ratio,
                [0.0, 0.0, 1.0, 1.0],
                false,
            )
        })
        .collect()
}

fn generate_grid(instance_count: u32) -> Vec<RenderInstance> {
    let columns = ((instance_count as f32 * 1.35).sqrt().ceil() as u32).max(1);
    let rows = instance_count.div_ceil(columns);
    let card_width = 124.0;
    let card_height = 88.0;
    let gap = 14.0;
    let total_width = (columns as f32).mul_add(card_width + gap, -gap);
    let total_height = (rows as f32).mul_add(card_height + gap, -gap);

    (0..instance_count)
        .map(|index| {
            let column = index % columns;
            let row = index / columns;
            let x = (column as f32).mul_add(card_width + gap, -(total_width * 0.5));
            let y = (row as f32).mul_add(card_height + gap, -(total_height * 0.5));
            instance_from_parts(
                [x, y, card_width, card_height],
                card_color(index),
                None,
                false,
                false,
                0,
                0.0,
                card_width / card_height,
                [0.0, 0.0, 1.0, 1.0],
                false,
            )
        })
        .collect()
}

fn generate_canvas(instance_count: u32) -> Vec<RenderInstance> {
    const GOLDEN_ANGLE: f32 = 2.399_963_1;

    (0..instance_count)
        .map(|index| {
            let value = index as f32 + 1.0;
            let radius = value.sqrt() * 164.0;
            let angle = value * GOLDEN_ANGLE;
            let width = ((index % 7) as f32).mul_add(9.0, 92.0);
            let height = ((index % 5) as f32).mul_add(10.0, 68.0);
            instance_from_parts(
                [angle.cos() * radius, angle.sin() * radius, width, height],
                card_color(index.wrapping_mul(17)),
                None,
                false,
                false,
                0,
                0.0,
                width / height,
                [0.0, 0.0, 1.0, 1.0],
                false,
            )
        })
        .collect()
}

fn card_color(index: u32) -> [f32; 4] {
    let lightness = ((index % 11) as f32).mul_add(0.008, 0.14);
    let warm_shift = (index % 5) as f32 * 0.004;
    [
        lightness + warm_shift,
        lightness,
        lightness - warm_shift * 0.5,
        1.0,
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Duration;

    use glam::{DVec2, Vec2};
    use viewport_engine::{Camera, SpatialHash};

    use super::{
        AtlasAllocation, CameraUniform, FRAME_LATENCY_WINDOW_SIZE, FrameLatencyWindow, LayoutMode,
        PreviewKey, SceneAsset, build_scene_nodes, canvas_page_window, generate_instances,
        generate_scene_instances, grid_page_window, hit_test_scene, is_resident_preview_target,
        query_scene_visibility, scene_asset_rect, scene_rect,
    };

    #[test]
    fn synthetic_shader_parses_and_validates_before_native_startup() {
        let parsed = wgpu::naga::front::wgsl::parse_str(include_str!("shaders/synthetic.wgsl"));
        assert!(parsed.is_ok(), "synthetic WGSL parse failed: {parsed:?}");
        if let Ok(module) = parsed {
            let mut validator = wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            );
            let validation = validator.validate(&module);
            assert!(
                validation.is_ok(),
                "synthetic WGSL validation failed: {validation:?}"
            );
        }
    }

    #[test]
    fn frame_latency_window_reports_recent_percentiles_without_unbounded_storage() {
        let mut latency = FrameLatencyWindow::default();
        for _ in 0..FRAME_LATENCY_WINDOW_SIZE {
            latency.observe(Duration::from_millis(1));
        }
        latency.observe(Duration::from_millis(10));

        assert_eq!(latency.len, FRAME_LATENCY_WINDOW_SIZE);
        assert!((latency.percentile_ms(0.95) - 1.0).abs() <= 0.05);
        assert!((latency.maximum_ms() - 10.0).abs() <= 0.05);
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "the uniform conversion must preserve these exactly representable values"
    )]
    fn camera_uniform_keeps_logical_viewport_and_explicit_dpi() {
        let camera = Camera {
            world_center: DVec2::new(120.0, 80.0),
            log2_zoom: 1.0,
            viewport_px: Vec2::new(1_000.0, 800.0),
            dpi_scale: 2.0,
        };
        let uniform = CameraUniform::from_camera(camera, [200.0, 100.0], [2_880.0, 1_800.0]);

        assert_eq!(uniform.viewport_size, [1_000.0, 800.0]);
        assert_eq!(uniform.viewport_origin, [200.0, 100.0]);
        assert_eq!(uniform.window_size, [2_880.0, 1_800.0]);
        assert_eq!(uniform.dpi_scale, 2.0);
        assert_eq!(uniform.zoom, 2.0);
        assert_eq!(uniform.surface_style, [0.55, 6.0]);

        let light = uniform.with_surface_style(super::SurfaceStyle::LIGHT);
        assert_eq!(light.surface_style, [0.16, 6.0]);
        assert_eq!(light.zoom, uniform.zoom);
    }

    #[test]
    fn camera_uniform_layout_matches_the_wgsl_struct() {
        // The WGSL `CameraUniform` is 96 bytes: six vec2, four f32 and two vec4.
        assert_eq!(std::mem::size_of::<CameraUniform>(), 96);
        assert_eq!(std::mem::offset_of!(CameraUniform, hover) % 16, 0);
    }

    #[test]
    fn preview_reveal_is_quick_monotonic_and_complete() {
        let rate = super::PREVIEW_REVEAL_RATE;
        assert!(super::preview_reveal_progress(0.0, rate).abs() < f32::EPSILON);
        assert!(super::preview_reveal_progress(-1.0, rate).abs() < f32::EPSILON);
        let at_entry_timing = super::preview_reveal_progress(0.21, rate);
        assert!(
            (0.93..0.97).contains(&at_entry_timing),
            "95% near 210 ms, got {at_entry_timing}"
        );
        let mut previous = 0.0;
        for step in 1..=60 {
            let progress = super::preview_reveal_progress(step as f32 / 120.0, rate);
            assert!(progress >= previous);
            previous = progress;
        }
        assert!(super::preview_reveal_progress(0.5, rate) > 1.0 - super::PREVIEW_REVEAL_SETTLED);
        assert!((super::preview_reveal_progress(0.1, 0.0) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn only_the_first_texture_of_an_asset_starts_a_reveal() {
        let mut allocations = std::collections::HashMap::new();
        assert!(super::preview_starts_reveal(&allocations, 7));
        allocations.insert(
            super::PreviewKey {
                asset_key: 7,
                lod: super::BROWSE_PREVIEW_LOD,
            },
            AtlasAllocation {
                page: 0,
                x: 0,
                y: 0,
                width: 16,
                height: 16,
            },
        );
        assert!(
            !super::preview_starts_reveal(&allocations, 7),
            "a sharper LOD must not flash the placeholder"
        );
        assert!(super::preview_starts_reveal(&allocations, 8));
    }

    #[test]
    fn scene_layout_preserves_asset_count_and_finite_rects() {
        let assets = (0..128)
            .map(|index| SceneAsset {
                asset_key: index,
                layout_index: index as usize,
                resident: true,
                aspect_ratio: 0.5 + index as f32 / 64.0,
                color_seed: index as u32,
                quarter_turns: (index % 4) as u8,
                straighten_degrees: if index == 3 { 7.5 } else { 0.0 },
                crop_rect: if index == 3 {
                    [0.1, 0.2, 0.6, 0.7]
                } else {
                    [0.0, 0.0, 1.0, 1.0]
                },
                crop_editing: index == 3,
                canvas_rect: None,
                selected: index == 3,
                active: index == 3,
            })
            .collect::<Vec<_>>();
        let mut allocations = HashMap::new();
        allocations.insert(
            PreviewKey {
                asset_key: 3,
                lod: 160,
            },
            AtlasAllocation {
                page: 0,
                x: 2,
                y: 2,
                width: 160,
                height: 120,
            },
        );
        for layout in [LayoutMode::Grid, LayoutMode::Canvas] {
            let instances = generate_scene_instances(layout, &assets, &allocations, &HashMap::new());
            assert_eq!(instances.len(), assets.len());
            assert!(
                instances
                    .iter()
                    .all(|instance| instance.rect.iter().all(|value| value.is_finite()))
            );
            assert_eq!(instances[3].texture_info[1] & 1, 1);
            assert_eq!(instances[3].texture_info[1] & 2, 2);
            assert_eq!(instances[3].texture_info[1] & 32, 32);
            assert_eq!((instances[3].texture_info[1] >> 2) & 3, 3);
        }
    }

    #[test]
    fn preview_target_must_still_be_resident_when_the_upload_arrives() {
        let mut scene_assets = [SceneAsset {
            asset_key: 10,
            layout_index: 0,
            resident: false,
            aspect_ratio: 1.0,
            color_seed: 1,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            canvas_rect: None,
            selected: false,
            active: false,
        }];

        assert!(!is_resident_preview_target(&scene_assets, 10));
        assert!(!is_resident_preview_target(&scene_assets, 99));
        scene_assets[0].resident = true;
        assert!(is_resident_preview_target(&scene_assets, 10));
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "quarter turns produce exact reciprocal aspect ratios for these binary inputs"
    )]
    fn quarter_turns_swap_visual_aspect_ratio() {
        let landscape = super::effective_aspect_ratio(2.0, 0, [0.0, 0.0, 1.0, 1.0], false);
        let portrait = super::effective_aspect_ratio(2.0, 1, [0.0, 0.0, 1.0, 1.0], false);
        assert_eq!(landscape, 2.0);
        assert_eq!(portrait, 0.5);
        let square_crop = super::effective_aspect_ratio(4.0 / 3.0, 0, [0.125, 0.0, 0.75, 1.0], false);
        assert!((square_crop - 1.0).abs() < 1.0e-6);
        let widescreen_crop = super::effective_aspect_ratio(4.0 / 3.0, 0, [0.0, 0.125, 1.0, 0.75], false);
        assert!((widescreen_crop - 16.0 / 9.0).abs() < 1.0e-6);
    }

    #[test]
    fn generates_requested_instance_count_for_every_layout() {
        for layout in [LayoutMode::Grid, LayoutMode::Canvas] {
            let instances = generate_instances(layout, 50_000);
            assert_eq!(instances.len(), 50_000);
            assert!(
                instances
                    .iter()
                    .all(|instance| instance.rect.iter().all(|value| value.is_finite()))
            );
        }
    }

    #[test]
    fn scene_rect_hit_testing_uses_visual_bounds() {
        let rect = scene_rect(LayoutMode::Grid, 0, 42, 4.0 / 3.0, 0);
        let center = [
            f64::from(rect[2].mul_add(0.5, rect[0])),
            f64::from(rect[3].mul_add(0.5, rect[1])),
        ];
        assert!(super::point_in_rect(center, rect));
        assert!(!super::point_in_rect([-10_000.0, -10_000.0], rect));
    }

    #[test]
    fn hit_test_returns_the_asset_under_the_world_point() {
        let assets = vec![
            SceneAsset {
                asset_key: 10,
                layout_index: 0,
                resident: true,
                aspect_ratio: 4.0 / 3.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rect: None,
                selected: false,
                active: false,
            },
            SceneAsset {
                asset_key: 20,
                layout_index: 1,
                resident: true,
                aspect_ratio: 1.0,
                color_seed: 2,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rect: None,
                selected: false,
                active: false,
            },
        ];
        let rect = scene_rect(LayoutMode::Grid, 0, 1, 4.0 / 3.0, 0);
        let point = [
            f64::from(rect[2].mul_add(0.5, rect[0])),
            f64::from(rect[3].mul_add(0.5, rect[1])),
        ];
        assert_eq!(hit_test_scene(LayoutMode::Grid, &assets, point), Some(10));
        assert_eq!(
            hit_test_scene(LayoutMode::Grid, &assets, [-10_000.0, -10_000.0]),
            None
        );
    }

    #[test]
    fn scene_asset_rect_resolves_known_assets() {
        let assets = vec![SceneAsset {
            asset_key: 10,
            layout_index: 0,
            resident: true,
            aspect_ratio: 4.0 / 3.0,
            color_seed: 1,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.125, 0.0, 0.75, 1.0],
            crop_editing: false,
            canvas_rect: None,
            selected: true,
            active: true,
        }];
        let rect = scene_asset_rect(LayoutMode::Grid, &assets, 10);
        assert!(rect.is_some());
        assert_eq!(scene_asset_rect(LayoutMode::Grid, &assets, 99), None);
    }

    #[test]
    fn persisted_canvas_rect_drives_rendering_and_picking_only_in_canvas() {
        let persisted = [-420.0, 175.0, 320.0, 180.0];
        let asset = SceneAsset {
            asset_key: 10,
            layout_index: 0,
            resident: true,
            aspect_ratio: 4.0 / 3.0,
            color_seed: 1,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            canvas_rect: Some(persisted),
            selected: false,
            active: false,
        };

        assert_eq!(
            scene_asset_rect(LayoutMode::Canvas, &[asset], 10),
            Some(persisted.map(f64::from))
        );
        assert_ne!(
            scene_asset_rect(LayoutMode::Grid, &[asset], 10),
            Some(persisted.map(f64::from))
        );
        assert_eq!(
            hit_test_scene(LayoutMode::Canvas, &[asset], [-260.0, 265.0]),
            Some(10)
        );
        assert_eq!(hit_test_scene(LayoutMode::Canvas, &[asset], [0.0, 0.0]), None);
    }

    #[test]
    fn crop_editing_keeps_outer_scene_rect_stable() {
        let full = SceneAsset {
            asset_key: 10,
            layout_index: 0,
            resident: true,
            aspect_ratio: 4.0 / 3.0,
            color_seed: 0,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: true,
            canvas_rect: None,
            selected: true,
            active: true,
        };
        let cropped = SceneAsset {
            crop_rect: [0.2, 0.1, 0.5, 0.7],
            ..full
        };

        assert_eq!(
            scene_asset_rect(LayoutMode::Focus, &[full], 10),
            scene_asset_rect(LayoutMode::Focus, &[cropped], 10),
        );
    }

    #[test]
    fn grid_page_window_is_aligned_bounded_and_camera_driven() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 2.0);
        camera.log2_zoom = 0.0;
        camera.world_center = DVec2::new(0.0, 9_800.0);

        let window = grid_page_window(camera, 10_000, 512, 8);
        assert_eq!(window.offset % 512, 0);
        assert!(window.offset > 0);
        assert!(window.limit > 0);
        assert!(window.limit <= 4_096);
        assert!(window.offset + window.limit <= 10_000);
    }

    #[test]
    fn grid_page_window_clamps_beyond_the_last_asset() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        camera.world_center = DVec2::new(0.0, 1_000_000.0);

        let window = grid_page_window(camera, 1_100, 512, 8);
        assert_eq!(window.offset, 1_024);
        assert_eq!(window.limit, 76);
    }

    #[test]
    fn canvas_page_window_tracks_a_deep_spiral_position_without_unbounding_residency() {
        let target_index = 8_192;
        let target_rect = scene_rect(LayoutMode::Canvas, target_index, 7, 4.0 / 3.0, 0);
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_200.0, 800.0), 2.0);
        camera.world_center = DVec2::new(
            f64::from(target_rect[2].mul_add(0.5, target_rect[0])),
            f64::from(target_rect[3].mul_add(0.5, target_rect[1])),
        );

        let window = canvas_page_window(camera, 10_000, 512, 2);
        assert_eq!(window.offset % 512, 0);
        assert!(window.offset > 0);
        assert!(window.limit <= 1_024);
        assert!(window.offset <= target_index);
        assert!(target_index < window.offset + window.limit);
    }

    #[test]
    fn focus_layout_renders_only_the_active_asset() {
        let assets = vec![
            SceneAsset {
                asset_key: 10,
                layout_index: 0,
                resident: true,
                aspect_ratio: 16.0 / 9.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rect: None,
                selected: false,
                active: false,
            },
            SceneAsset {
                asset_key: 20,
                layout_index: 1,
                resident: true,
                aspect_ratio: 4.0 / 5.0,
                color_seed: 2,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rect: None,
                selected: true,
                active: true,
            },
        ];
        let instances =
            generate_scene_instances(LayoutMode::Focus, &assets, &HashMap::new(), &HashMap::new());
        let (nodes, asset_indices) = build_scene_nodes(LayoutMode::Focus, &assets);

        assert_eq!(instances.len(), 1);
        assert_eq!(nodes.len(), 1);
        assert_eq!(asset_indices, vec![1]);
        assert_eq!(hit_test_scene(LayoutMode::Focus, &assets, [0.0, 0.0]), Some(20));
    }

    #[test]
    fn compare_layout_renders_and_picks_only_the_first_six_selected_assets() {
        let assets = (0..9)
            .map(|index| SceneAsset {
                asset_key: u128::from(index + 10),
                layout_index: index as usize,
                resident: true,
                aspect_ratio: if index % 2 == 0 { 16.0 / 9.0 } else { 4.0 / 5.0 },
                color_seed: index,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rect: None,
                selected: index != 1,
                active: index == 0,
            })
            .collect::<Vec<_>>();
        let instances =
            generate_scene_instances(LayoutMode::Compare, &assets, &HashMap::new(), &HashMap::new());
        let (nodes, asset_indices) = build_scene_nodes(LayoutMode::Compare, &assets);

        assert_eq!(instances.len(), 6);
        assert_eq!(nodes.len(), 6);
        assert_eq!(asset_indices, vec![0, 2, 3, 4, 5, 6]);
        assert_eq!(instances[0].texture_info[1] & 32, 32);
        assert!(
            instances
                .iter()
                .skip(1)
                .all(|instance| instance.texture_info[1] & 32 == 0)
        );
        let third = scene_asset_rect(LayoutMode::Compare, &assets, 13);
        assert!(third.is_some());
        if let Some(third) = third {
            let point = [third[2].mul_add(0.5, third[0]), third[3].mul_add(0.5, third[1])];
            assert_eq!(hit_test_scene(LayoutMode::Compare, &assets, point), Some(13));
        }
        assert_eq!(scene_asset_rect(LayoutMode::Compare, &assets, 11), None);
        assert_eq!(scene_asset_rect(LayoutMode::Compare, &assets, 17), None);
    }

    #[test]
    fn focus_prefers_640_but_falls_back_to_160() {
        let low = AtlasAllocation {
            page: 0,
            x: 2,
            y: 2,
            width: 160,
            height: 90,
        };
        let high = AtlasAllocation {
            page: 1,
            x: 2,
            y: 2,
            width: 640,
            height: 360,
        };
        let mut allocations = HashMap::new();
        allocations.insert(
            PreviewKey {
                asset_key: 42,
                lod: 160,
            },
            low,
        );
        assert_eq!(super::allocation_for_asset(&allocations, 42, 640), Some(low));
        allocations.insert(
            PreviewKey {
                asset_key: 42,
                lod: 640,
            },
            high,
        );
        assert_eq!(super::allocation_for_asset(&allocations, 42, 640), Some(high));
        assert_eq!(super::allocation_for_asset(&allocations, 42, 160), Some(low));
    }

    #[test]
    fn visibility_separates_camera_bounds_from_overscan() {
        let assets = (0..36)
            .map(|index| SceneAsset {
                asset_key: u128::from(index),
                layout_index: index as usize,
                resident: true,
                aspect_ratio: 4.0 / 3.0,
                color_seed: index,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rect: None,
                selected: false,
                active: index == 0,
            })
            .collect::<Vec<_>>();
        let (nodes, asset_indices) = build_scene_nodes(LayoutMode::Grid, &assets);
        assert_eq!(asset_indices.len(), assets.len());
        let mut spatial_hash = SpatialHash::new(256.0);
        spatial_hash.rebuild(&nodes);
        let mut visible = Vec::new();
        let mut overscan = Vec::new();
        let camera = Camera {
            world_center: DVec2::new(276.0, 294.0),
            log2_zoom: 0.0,
            viewport_px: Vec2::new(368.0, 392.0),
            dpi_scale: 1.0,
        };

        query_scene_visibility(
            &mut spatial_hash,
            &nodes,
            camera,
            2.0,
            &mut visible,
            &mut overscan,
        );

        assert!(!visible.is_empty());
        assert!(!overscan.is_empty());
        assert!(visible.iter().all(|index| !overscan.contains(index)));
        assert!(visible.len() < visible.len() + overscan.len());
    }
}
