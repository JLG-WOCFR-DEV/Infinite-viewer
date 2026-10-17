#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

mod atlas;
#[path = "board-text.rs"]
mod board_text;
pub use board_text::{
    BOARD_TEXT_MAX_TILES, BOARD_TEXT_TILE_EDGE, BoardTextTile, BoardTextUpload, board_text_tiles_fit,
};
#[cfg(test)]
#[path = "board-text-bench.rs"]
mod board_text_bench;
#[path = "board-text-packing.rs"]
mod board_text_packing;
#[cfg(test)]
#[path = "board-text-tests.rs"]
mod board_text_tests;
#[path = "board-visuals.rs"]
mod board_visuals;
pub use board_visuals::BoardVisualKind;
#[cfg(test)]
#[path = "board-visuals-bench.rs"]
mod board_visuals_bench;
#[cfg(test)]
#[path = "board-visuals-tests.rs"]
mod board_visuals_tests;
mod gallery;
mod marquee;
#[cfg(test)]
#[path = "marquee-bench.rs"]
mod marquee_bench;
#[cfg(test)]
#[path = "marquee-tests.rs"]
mod marquee_tests;
pub use gallery::GallerySnapshot;
#[cfg(test)]
mod gallery_tests;
#[cfg(test)]
mod selection_tests;
mod upload_budget;

pub use atlas::{AtlasAllocation, DynamicAtlasAllocator};
pub use upload_budget::{UploadBudget, UploadBudgetSnapshot};

use std::collections::{HashMap, HashSet, VecDeque};
use std::mem;
use std::time::Duration;

use bytemuck::{Pod, Zeroable};
use viewport_engine::{
    CANVAS_FLOW_ROW_WIDTH, CANVAS_GAP, COMPARE_MAX_ITEMS, Camera, CanvasLayoutInput, CompareDetail,
    GridLayout, LayoutMode, SceneNode, SpatialHash, WorldRect, canvas_display_size, compare_displayed_crop,
    compare_layout_rect, layout_canvas_items,
};
use wgpu::util::DeviceExt;

pub const SYNTHETIC_INSTANCE_COUNT: u32 = 50_000;
const FRAME_LATENCY_WINDOW_SIZE: usize = 2_048;
const FRAME_LATENCY_BIN_US: usize = 50;
const FRAME_LATENCY_MAX_US: usize = 100_000;
const FRAME_LATENCY_BUCKET_COUNT: usize = FRAME_LATENCY_MAX_US / FRAME_LATENCY_BIN_US + 1;
pub const GRID_COLUMNS: usize = 12;
pub const GRID_CELL_HEIGHT: f64 = 196.0;
const VERTICES_PER_INSTANCE: u32 = 6;
const ATLAS_PAGE_SIZE: [u32; 2] = [2_048, 2_048];
const ATLAS_PADDING: u32 = 2;
const ATLAS_MAX_PAGES: u32 = 8;
const ATLAS_MIP_LEVELS: u32 = 2;
const MAX_UPLOAD_BYTES_PER_FRAME: u64 = 8 * 1_024 * 1_024;
const MAX_UPLOADS_PER_FRAME: u32 = 2;
pub const BROWSE_PREVIEW_LOD: u16 = 160;
pub const FOCUS_PREVIEW_LOD: u16 = 640;
pub const INSPECT_PREVIEW_LOD: u16 = 1_280;
/// Longest edge accepted on the dedicated photo-detail target. Atlas pages stay 2048².
pub const PHOTO_DETAIL_MAX_EDGE: u16 = 4_096;
const PHOTO_DETAIL_FLAG: u32 = 64;
const MAX_DEFERRED_PREVIEW_UPLOADS: usize = 2;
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
    pub grid_rect: Option<[f64; 4]>,
    /// Logical scene instance: placement, selection, picking and motion.
    pub asset_key: u128,
    /// Validated media identity shared by instances using the same source.
    pub media_key: u128,
    pub layout_index: usize,
    pub resident: bool,
    pub aspect_ratio: f32,
    pub color_seed: u32,
    pub quarter_turns: u8,
    pub straighten_degrees: f32,
    pub crop_rect: [f32; 4],
    pub crop_editing: bool,
    pub canvas_rect: Option<[f64; 4]>,
    pub canvas_rotation_degrees: f64,
    pub selected: bool,
    pub active: bool,
}

pub const MAX_OVERVIEW_MARKS: usize = 2048;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverviewMark {
    pub center: [f64; 2],
    pub maximum_edge: f64,
    pub radius_css: f32,
    pub count: u32,
    pub color: [f32; 4],
    pub force: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewStorage {
    Atlas,
    PhotoDetail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResidentPreview {
    pub lod: u16,
    pub width: u32,
    pub height: u32,
    pub storage: PreviewStorage,
}

/// A textual color readout from the displayed texture, never an image buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewColor {
    pub hex: String,
    pub rgb: String,
    pub opacity_percent: u8,
    pub texel: [u32; 2],
    pub dimensions: [u32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewUploadProgress {
    pub lod: u16,
    pub width: u32,
    pub height: u32,
    pub uploaded_rows: u32,
    pub deferred: bool,
}

#[must_use]
pub const fn atlas_usable_edge() -> u32 {
    ATLAS_PAGE_SIZE[0].saturating_sub(ATLAS_PADDING.saturating_mul(2))
}

/// Routes a decoded preview to the atlas or the dedicated photo-detail target.
///
/// # Errors
///
/// Returns an error when either edge is zero or exceeds [`PHOTO_DETAIL_MAX_EDGE`].
pub fn preview_storage_for_size(width: u32, height: u32) -> Result<PreviewStorage, String> {
    if width == 0 || height == 0 {
        return Err("preview dimensions must be greater than zero".to_owned());
    }
    let max_detail = u32::from(PHOTO_DETAIL_MAX_EDGE);
    if width > max_detail || height > max_detail {
        return Err(format!(
            "preview {width}x{height} exceeds photo-detail {max_detail}x{max_detail}"
        ));
    }
    if width <= atlas_usable_edge() && height <= atlas_usable_edge() {
        Ok(PreviewStorage::Atlas)
    } else {
        Ok(PreviewStorage::PhotoDetail)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PhotoDetailSlot {
    asset_key: u128,
    lod: u16,
    width: u32,
    height: u32,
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
    uploaded_rows: u32,
    storage: PreviewStorage,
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
    inspection: [f32; 2],
    photo_color: [f32; 4],
    selection_color: [f32; 4],
}

impl CameraUniform {
    /// UI colors arrive as sRGB; the render target encodes linear shader output.
    #[must_use]
    pub fn with_selection_color(mut self, srgb: [u8; 3]) -> Self {
        self.selection_color = selection_color_linear(srgb);
        self
    }

    #[must_use]
    pub fn with_photo_color(mut self, color: Option<[i16; 3]>) -> Self {
        if let Some(color) = color.filter(|value| *value != [0, 1000, 1000]) {
            self.photo_color = viewport_engine::photo_color_uniform(color);
        }
        self
    }

    #[must_use]
    pub fn with_pixel_grid(mut self, enabled: bool) -> Self {
        self.inspection[0] = f32::from(u8::from(enabled));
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
            inspection: [0.0; 2],
            photo_color: [1.0, 1.0, 1.0, 0.0],
            selection_color: selection_color_linear([232, 216, 121]),
        }
    }
}

fn selection_color_linear(srgb: [u8; 3]) -> [f32; 4] {
    let rgb = srgb.map(|channel| viewport_engine::srgb_channel_to_linear(f32::from(channel) / 255.0));
    [rgb[0], rgb[1], rgb[2], 1.0]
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

    fn clear(&mut self) {
        *self = Self::default();
    }
}

pub struct SyntheticRenderer {
    pipeline: wgpu::RenderPipeline,
    checker_pipeline: wgpu::RenderPipeline,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    atlas_texture: wgpu::Texture,
    atlas_bind_group: wgpu::BindGroup,
    atlas_allocator: DynamicAtlasAllocator,
    atlas_allocations: HashMap<PreviewKey, AtlasAllocation>,
    detail_texture: wgpu::Texture,
    photo_detail: Option<PhotoDetailSlot>,
    pending_uploads: VecDeque<PreviewUpload>,
    deferred_uploads: VecDeque<PreviewUpload>,
    upload_budget: UploadBudget,
    instance_buffer: wgpu::Buffer,
    draw_instance_count: u32,
    board_text: board_text::BoardText,
    overview_buffer: wgpu::Buffer,
    overview_marks: Vec<OverviewMark>,
    resize_handle_buffer: wgpu::Buffer,
    resize_handles: Vec<[f64; 2]>,
    marquee_buffer: wgpu::Buffer,
    marquee_bounds: Option<[f64; 4]>,
    capacity: u32,
    layout_mode: LayoutMode,
    render_origin: [f64; 2],
    scene_is_explicit: bool,
    scene_assets: Vec<SceneAsset>,
    board_visuals: HashMap<u128, BoardVisualKind>,
    board_light_theme: bool,
    grid_layout: Option<GridLayout>,
    scene_nodes: Vec<SceneNode>,
    scene_node_asset_indices: Vec<usize>,
    spatial_hash: SpatialHash,
    visible_indices: Vec<usize>,
    overscan_indices: Vec<usize>,
    focus_neighbor_opacity: f32,
    gallery: gallery::GalleryPresentation,
    compare_detail: CompareDetail,
    placeholder_colors: HashMap<u128, [f32; 4]>,
    placeholders_dirty: bool,
    frame_latency: FrameLatencyWindow,
    stats: RenderStats,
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
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Atlas viewport instances"),
            size: (u64::from(capacity) + BOARD_TEXT_MAX_TILES as u64)
                * mem::size_of::<RenderInstance>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        instance_buffer
            .slice(..)
            .get_mapped_range_mut()
            .slice(..mem::size_of_val(instances.as_slice()))
            .copy_from_slice(bytemuck::cast_slice(&instances));
        instance_buffer.unmap();
        let overview_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Document overview marks"),
            size: (MAX_OVERVIEW_MARKS * mem::size_of::<RenderInstance>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let resize_handle_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Native selection resize handles"),
            size: (4 * mem::size_of::<RenderInstance>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let marquee_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Native selection marquee"),
            size: mem::size_of::<RenderInstance>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera = CameraUniform {
            world_center: [0.0; 2],
            viewport_size: [1.0; 2],
            viewport_origin: [0.0; 2],
            window_size: [1.0; 2],
            zoom: 1.0,
            dpi_scale: 1.0,
            inspection: [0.0; 2],
            photo_color: [1.0, 1.0, 1.0, 0.0],
            selection_color: selection_color_linear([232, 216, 121]),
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
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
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
        let detail_extent = u32::from(PHOTO_DETAIL_MAX_EDGE);
        let detail_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Photo detail texture"),
            size: wgpu::Extent3d {
                width: detail_extent,
                height: detail_extent,
                depth_or_array_layers: 1,
            },
            mip_level_count: ATLAS_MIP_LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let detail_view = detail_texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Photo detail texture view"),
            dimension: Some(wgpu::TextureViewDimension::D2),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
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
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&detail_view),
                },
            ],
        });

        let board_text = board_text::BoardText::new(device);
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/synthetic.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Atlas viewport pipeline layout"),
            bind_group_layouts: &[
                Some(&camera_layout),
                Some(&atlas_layout),
                Some(&board_text.layout),
            ],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Atlas viewport pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: mem::size_of::<RenderInstance>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &INSTANCE_ATTRIBUTES,
                }],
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
        let checker_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Atlas checker pipeline layout"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let checker_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Atlas checker pipeline"),
            layout: Some(&checker_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_checker"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_checker"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: None,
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
            checker_pipeline,
            camera_buffer,
            camera_bind_group,
            atlas_texture,
            atlas_bind_group,
            atlas_allocator: DynamicAtlasAllocator::new(ATLAS_PAGE_SIZE, ATLAS_PADDING, ATLAS_MAX_PAGES),
            atlas_allocations: HashMap::new(),
            detail_texture,
            photo_detail: None,
            pending_uploads: VecDeque::new(),
            deferred_uploads: VecDeque::new(),
            upload_budget: UploadBudget::new(MAX_UPLOAD_BYTES_PER_FRAME, MAX_UPLOADS_PER_FRAME),
            instance_buffer,
            draw_instance_count: capacity,
            board_text,
            overview_buffer,
            overview_marks: Vec::new(),
            resize_handle_buffer,
            resize_handles: Vec::with_capacity(4),
            marquee_buffer,
            marquee_bounds: None,
            capacity,
            layout_mode: LayoutMode::Grid,
            render_origin: [0.0; 2],
            scene_is_explicit: false,
            scene_assets: Vec::new(),
            board_visuals: HashMap::new(),
            board_light_theme: false,
            grid_layout: None,
            scene_nodes: Vec::new(),
            scene_node_asset_indices: Vec::new(),
            spatial_hash: SpatialHash::new(256.0),
            visible_indices: Vec::with_capacity(512),
            overscan_indices: Vec::with_capacity(1_024),
            focus_neighbor_opacity: 0.0,
            gallery: gallery::GalleryPresentation::default(),
            compare_detail: CompareDetail::default(),
            placeholder_colors: HashMap::new(),
            placeholders_dirty: false,
            frame_latency: FrameLatencyWindow::default(),
            stats: RenderStats {
                instance_count: capacity,
                upload_bytes: instances.len() as u64 * mem::size_of::<RenderInstance>() as u64,
                ..RenderStats::default()
            },
        }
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

    pub fn set_compare_detail(&mut self, queue: &wgpu::Queue, detail: CompareDetail) {
        if compare_detail_matches(self.compare_detail, detail) {
            return;
        }
        self.compare_detail = detail;
        if self.layout_mode == LayoutMode::Compare && !self.scene_assets.is_empty() {
            self.rebuild_instances(queue, self.stats.instance_count.max(1));
        }
    }

    pub fn set_focus_neighbor_opacity(&mut self, queue: &wgpu::Queue, opacity: f32) {
        let opacity = opacity.clamp(0.0, 1.0);
        if (self.focus_neighbor_opacity - opacity).abs() < 0.001 {
            return;
        }
        self.focus_neighbor_opacity = opacity;
        if self.layout_mode == LayoutMode::Focus && !self.scene_assets.is_empty() {
            self.rebuild_instances(queue, self.stats.instance_count.max(1));
        }
    }

    pub fn set_scene(&mut self, queue: &wgpu::Queue, assets: &[SceneAsset]) {
        self.board_visuals.clear();
        self.board_text.clear();
        self.set_scene_content(queue, assets);
    }

    fn set_scene_content(&mut self, queue: &wgpu::Queue, assets: &[SceneAsset]) {
        let mut active_keys = assets
            .iter()
            .take(self.capacity as usize)
            .filter(|asset| asset.resident)
            .map(|asset| asset.media_key)
            .collect::<HashSet<_>>();
        let mut detail_keys = match self.layout_mode {
            LayoutMode::Focus => assets
                .iter()
                .find(|asset| asset.active)
                .map(|asset| asset.media_key)
                .into_iter()
                .collect::<HashSet<_>>(),
            LayoutMode::Compare => assets
                .iter()
                .filter(|asset| asset.selected)
                .take(COMPARE_MAX_ITEMS)
                .map(|asset| asset.media_key)
                .collect(),
            LayoutMode::Grid | LayoutMode::Canvas => HashSet::new(),
        };
        self.retain_gallery_textures(&mut active_keys, &mut detail_keys);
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
        if self
            .photo_detail
            .is_some_and(|slot| !detail_keys.contains(&slot.asset_key))
        {
            self.photo_detail = None;
        }
        self.deferred_uploads.retain(|upload| {
            detail_keys.contains(&upload.key.asset_key) || upload.key.lod <= BROWSE_PREVIEW_LOD
        });

        self.scene_is_explicit = true;
        self.scene_assets.clear();
        self.scene_assets
            .extend(assets.iter().copied().take(self.capacity as usize));
        self.board_text
            .retain_nodes(&self.scene_assets, &self.board_visuals);
        self.promote_deferred_uploads();
        self.assign_grid_rects();
        self.rebuild_instances(queue, self.stats.instance_count.max(1));
        self.rebuild_spatial_index();
        self.update_textured_asset_count();
    }

    #[must_use]
    pub const fn grid_layout(&self) -> Option<&GridLayout> {
        self.grid_layout.as_ref()
    }

    pub fn set_grid_layout(&mut self, queue: &wgpu::Queue, layout: GridLayout) {
        self.grid_layout = Some(layout);
        self.assign_grid_rects();
        if self.layout_mode == LayoutMode::Grid {
            self.rebuild_instances(queue, self.stats.instance_count.max(1));
            self.rebuild_spatial_index();
        }
    }

    pub fn clear_grid_layout(&mut self) {
        self.grid_layout = None;
        self.assign_grid_rects();
    }

    fn assign_grid_rects(&mut self) {
        for asset in &mut self.scene_assets {
            asset.grid_rect = self
                .grid_layout
                .as_ref()
                .and_then(|layout| layout.rects().get(asset.layout_index))
                .map(|rect| {
                    [
                        rect.min_x,
                        rect.min_y,
                        rect.max_x - rect.min_x,
                        rect.max_y - rect.min_y,
                    ]
                });
        }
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
        canvas_rect: [f64; 4],
    ) -> bool {
        if !self.canvas_rect_acceptable(canvas_rect) {
            return false;
        }
        if !self.scene_assets.iter().any(|asset| asset.asset_key == asset_key) {
            return false;
        }
        if self.stage_asset_canvas_rect(asset_key, canvas_rect) {
            self.rebuild_canvas_presentation(queue);
        }
        true
    }

    /// Records one Canvas rect without touching the GPU. [`Self::rebuild_canvas_presentation`]
    /// publishes the whole scene once, after a drop has moved many resident items.
    pub fn stage_asset_canvas_rect(&mut self, asset_key: u128, canvas_rect: [f64; 4]) -> bool {
        if !self.canvas_rect_acceptable(canvas_rect) {
            return false;
        }
        let Some(asset) = self
            .scene_assets
            .iter_mut()
            .find(|asset| asset.asset_key == asset_key)
        else {
            return false;
        };
        if same_canvas_rect(asset.canvas_rect, canvas_rect) {
            return false;
        }
        asset.canvas_rect = Some(canvas_rect);
        true
    }

    /// Uploads every staged Canvas rect and rebuilds the spatial index once.
    pub fn rebuild_canvas_presentation(&mut self, queue: &wgpu::Queue) {
        self.rebuild_instances(queue, self.stats.instance_count.max(1));
        self.rebuild_spatial_index();
    }

    /// Publishes a native gesture's resident rectangles in one pass/upload. Media is unchanged.
    pub fn update_canvas_rects_batch(&mut self, queue: &wgpu::Queue, updates: &[(u128, [f64; 4])]) -> bool {
        if updates
            .iter()
            .any(|(_, rect)| !self.canvas_rect_acceptable(*rect))
        {
            return false;
        }
        let by_key = updates
            .iter()
            .copied()
            .collect::<std::collections::HashMap<_, _>>();
        if self
            .scene_assets
            .iter()
            .filter(|asset| by_key.contains_key(&asset.asset_key))
            .count()
            != by_key.len()
        {
            return false;
        }
        let mut found = 0;
        let mut changed = false;
        for asset in &mut self.scene_assets {
            if let Some(rect) = by_key.get(&asset.asset_key) {
                found += 1;
                if !same_canvas_rect(asset.canvas_rect, *rect) {
                    asset.canvas_rect = Some(*rect);
                    changed = true;
                }
            }
        }
        if changed {
            self.rebuild_canvas_presentation(queue);
        }
        found == by_key.len()
    }

    fn canvas_rect_acceptable(&self, canvas_rect: [f64; 4]) -> bool {
        self.layout_mode == LayoutMode::Canvas
            && canvas_rect.into_iter().all(f64::is_finite)
            && canvas_rect[2] > 0.0
            && canvas_rect[3] > 0.0
    }

    /// Queues one RGBA8 upload by media identity, shared by all resident instances, or defers it until
    /// the asset becomes resident so a faster decode cannot be dropped.
    ///
    /// # Errors
    ///
    /// Returns an error when the LOD or dimensions are zero, the preview exceeds
    /// [`PHOTO_DETAIL_MAX_EDGE`], or the byte length does not match the declared dimensions.
    pub fn queue_preview(
        &mut self,
        asset_key: u128,
        lod: u16,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<bool, String> {
        if lod == 0 {
            return Err("preview LOD must be greater than zero".to_owned());
        }
        let storage = preview_storage_for_size(width, height)?;
        let expected_len = u64::from(width)
            .saturating_mul(u64::from(height))
            .saturating_mul(4);
        if u64::try_from(rgba.len()).unwrap_or(u64::MAX) != expected_len {
            return Err(format!(
                "preview byte length mismatch: expected {expected_len}, got {}",
                rgba.len()
            ));
        }
        if let Some(color) = dominant_color_from_rgba(&rgba, width, height) {
            self.placeholder_colors.insert(asset_key, color);
            self.placeholders_dirty = true;
        }
        let key = PreviewKey { asset_key, lod };
        let upload = PreviewUpload {
            key,
            width,
            height,
            rgba,
            uploaded_rows: 0,
            storage,
        };
        if !is_resident_preview_target(&self.scene_assets, asset_key) {
            replace_deferred_preview_upload(&mut self.deferred_uploads, upload);
            return Ok(true);
        }
        enqueue_resident_preview_upload(&mut self.pending_uploads, upload);
        Ok(true)
    }

    /// Drops unfinished static uploads before installing a native animation.
    pub fn prepare_animation_upload(&mut self, asset_key: u128) {
        let asset_key = self.media_key_for_instance(asset_key);
        self.pending_uploads
            .retain(|upload| upload.key.asset_key != asset_key);
        self.deferred_uploads
            .retain(|upload| upload.key.asset_key != asset_key);
        if self.photo_detail.is_some_and(|slot| slot.asset_key == asset_key) {
            self.photo_detail = None;
        }
    }

    /// Updates the existing resident texture without changing scene geometry or GPU allocation.
    #[must_use]
    pub fn update_animation_frame(
        &self,
        queue: &wgpu::Queue,
        asset_key: u128,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> bool {
        let Some(resident) = self.displayed_preview(asset_key) else {
            return false;
        };
        if resident.width != width
            || resident.height != height
            || rgba.len() as u64 != u64::from(width) * u64::from(height) * 4
        {
            return false;
        }
        let key = PreviewKey {
            asset_key: self.media_key_for_instance(asset_key),
            lod: resident.lod,
        };
        let (texture, origin) = match resident.storage {
            PreviewStorage::PhotoDetail => (&self.detail_texture, wgpu::Origin3d::ZERO),
            PreviewStorage::Atlas => {
                let Some(slot) = self.atlas_allocations.get(&key) else {
                    return false;
                };
                (
                    &self.atlas_texture,
                    wgpu::Origin3d {
                        x: slot.x,
                        y: slot.y,
                        z: slot.page,
                    },
                )
            }
        };
        write_rgba_strip(queue, texture, origin, rgba, width, height, 0);
        write_completed_preview_mip(
            queue,
            resident.storage,
            key,
            width,
            height,
            rgba,
            &self.atlas_texture,
            &self.detail_texture,
            &self.atlas_allocations,
        );
        true
    }

    fn promote_deferred_uploads(&mut self) {
        let mut still_deferred = VecDeque::new();
        while let Some(upload) = self.deferred_uploads.pop_front() {
            if is_resident_preview_target(&self.scene_assets, upload.key.asset_key) {
                enqueue_resident_preview_upload(&mut self.pending_uploads, upload);
            } else {
                still_deferred.push_back(upload);
            }
        }
        self.deferred_uploads = still_deferred;
    }

    pub fn process_preview_uploads(&mut self, queue: &wgpu::Queue) {
        self.begin_upload_frame();
        self.process_preview_uploads_in_frame(queue);
    }

    /// Begin the shared image/text quota exactly once before draining this frame's uploads.
    pub const fn begin_upload_frame(&mut self) {
        self.upload_budget.begin_frame();
    }

    #[must_use]
    pub const fn upload_budget_snapshot(&self) -> UploadBudgetSnapshot {
        self.upload_budget.snapshot()
    }

    /// Drain images using the remaining quota, allowing text to reserve one operation first.
    pub fn process_preview_uploads_in_frame(&mut self, queue: &wgpu::Queue) {
        let mut scene_changed = self.placeholders_dirty;
        self.placeholders_dirty = false;
        while let Some(front) = self.pending_uploads.front() {
            let remaining_rows = front.height.saturating_sub(front.uploaded_rows);
            if remaining_rows == 0 {
                self.pending_uploads.pop_front();
                continue;
            }
            if self.upload_budget.remaining_uploads() == 0 {
                self.upload_budget.record_deferred();
                break;
            }
            let key = front.key;
            let width = front.width;
            let height = front.height;
            let uploaded_rows = front.uploaded_rows;
            let storage = front.storage;
            let rgba_len = front.rgba.len();
            let rows = UploadBudget::atlas_strip_row_count(width, self.upload_budget.remaining_bytes())
                .min(remaining_rows);
            if rows == 0 {
                self.upload_budget.record_deferred();
                break;
            }
            let stride = u64::from(width).saturating_mul(4);
            let Some(byte_len) = stride.checked_mul(u64::from(rows)) else {
                self.pending_uploads.pop_front();
                continue;
            };
            if !self.upload_budget.try_reserve(byte_len) {
                break;
            }
            let Ok(row_offset) = usize::try_from(u64::from(uploaded_rows).saturating_mul(stride)) else {
                self.pending_uploads.pop_front();
                continue;
            };
            let Ok(byte_len_usize) = usize::try_from(byte_len) else {
                self.pending_uploads.pop_front();
                continue;
            };
            if rgba_len < row_offset.saturating_add(byte_len_usize) {
                self.pending_uploads.pop_front();
                continue;
            }
            let rows_bytes_end = row_offset.saturating_add(byte_len_usize);
            match self.write_pending_preview_strip(
                queue,
                key,
                width,
                height,
                uploaded_rows,
                storage,
                row_offset,
                rows_bytes_end,
                rows,
                &mut scene_changed,
            ) {
                Some(true) => {}
                Some(false) => continue,
                None => break,
            }
            self.stats.upload_bytes = self.stats.upload_bytes.saturating_add(byte_len);
            if let Some(pending) = self.pending_uploads.front_mut() {
                pending.uploaded_rows = pending.uploaded_rows.saturating_add(rows);
                if pending.uploaded_rows >= pending.height {
                    write_completed_preview_mip(
                        queue,
                        pending.storage,
                        pending.key,
                        pending.width,
                        pending.height,
                        &pending.rgba,
                        &self.atlas_texture,
                        &self.detail_texture,
                        &self.atlas_allocations,
                    );
                    if pending.storage == PreviewStorage::PhotoDetail {
                        self.photo_detail = Some(PhotoDetailSlot {
                            asset_key: pending.key.asset_key,
                            lod: pending.key.lod,
                            width: pending.width,
                            height: pending.height,
                        });
                        scene_changed = true;
                    }
                    self.pending_uploads.pop_front();
                }
            }
        }

        let budget = self.upload_budget.snapshot();
        self.stats.atlas_pages = self.atlas_allocator.page_count();
        self.stats.deferred_uploads = budget.deferred_uploads;
        if scene_changed {
            self.update_textured_asset_count();
            self.rebuild_instances(queue, self.stats.instance_count.max(1));
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "strip upload copies independent atlas or photo-detail fields in one GPU write"
    )]
    fn write_pending_preview_strip(
        &mut self,
        queue: &wgpu::Queue,
        key: PreviewKey,
        width: u32,
        height: u32,
        uploaded_rows: u32,
        storage: PreviewStorage,
        row_offset: usize,
        rows_bytes_end: usize,
        rows: u32,
        scene_changed: &mut bool,
    ) -> Option<bool> {
        match storage {
            PreviewStorage::Atlas => {
                let allocation = match self.atlas_allocations.get(&key).copied() {
                    Some(existing) if existing.width == width && existing.height == height => existing,
                    existing => {
                        if let Some(existing) = existing {
                            self.atlas_allocations.remove(&key);
                            self.atlas_allocator.deallocate(existing);
                            *scene_changed = true;
                        }
                        let Some(created) = self.atlas_allocator.allocate([width, height]) else {
                            self.pending_uploads.pop_front();
                            return Some(false);
                        };
                        self.atlas_allocations.insert(key, created);
                        *scene_changed = true;
                        created
                    }
                };
                let upload = self.pending_uploads.front()?;
                write_rgba_strip(
                    queue,
                    &self.atlas_texture,
                    wgpu::Origin3d {
                        x: allocation.x,
                        y: allocation.y.saturating_add(uploaded_rows),
                        z: allocation.page,
                    },
                    &upload.rgba[row_offset..rows_bytes_end],
                    width,
                    rows,
                    0,
                );
            }
            PreviewStorage::PhotoDetail => {
                let upload = self.pending_uploads.front()?;
                write_rgba_strip(
                    queue,
                    &self.detail_texture,
                    wgpu::Origin3d {
                        x: 0,
                        y: uploaded_rows,
                        z: 0,
                    },
                    &upload.rgba[row_offset..rows_bytes_end],
                    width,
                    rows,
                    0,
                );
            }
        }
        Some(true)
    }

    /// Rebase precise world coordinates only after the camera crosses 2048 CSS pixels.
    /// Picking and culling continue to use canonical f64 bounds.
    pub fn update_camera_rebased(&mut self, queue: &wgpu::Queue, camera: Camera, mut uniform: CameraUniform) {
        let center = camera.world_center.to_array();
        if center
            .iter()
            .zip(self.render_origin)
            .any(|(value, origin)| (value - origin).abs() * camera.zoom() > 2048.0)
        {
            self.render_origin = center;
            self.rebuild_instances(queue, self.stats.instance_count.max(1));
        }
        uniform.world_center = [
            (center[0] - self.render_origin[0]) as f32,
            (center[1] - self.render_origin[1]) as f32,
        ];
        self.update_camera(queue, uniform);
    }

    pub fn update_camera(&self, queue: &wgpu::Queue, camera: CameraUniform) {
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
    }
    /// Fixed screen-size aggregate marks. Their world positions retain f64 until GPU rebasing.
    /// # Errors
    /// Invalid count, geometry, color or over-capacity input.
    pub fn set_overview(&mut self, queue: &wgpu::Queue, marks: &[OverviewMark]) -> Result<(), String> {
        if marks.len() > MAX_OVERVIEW_MARKS
            || marks.iter().any(|m| {
                m.count == 0
                    || !m.center.iter().all(|v| v.is_finite() && v.abs() <= 1.0e15)
                    || !m.maximum_edge.is_finite()
                    || m.maximum_edge <= 0.0
                    || m.maximum_edge > 1.0e15
                    || !m.radius_css.is_finite()
                    || !(1.0..=8.0).contains(&m.radius_css)
                    || !m.color.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            })
        {
            return Err("invalid overview marks".to_owned());
        }
        self.overview_marks.clear();
        self.overview_marks.extend_from_slice(marks);
        self.rebuild_overview(queue);
        Ok(())
    }
    #[must_use]
    pub const fn overview_count(&self) -> usize {
        self.overview_marks.len()
    }
    pub fn clear_overview(&mut self) {
        self.overview_marks.clear();
    }
    pub fn recolor_overview(&mut self, queue: &wgpu::Queue, color: [f32; 4]) {
        if self.overview_marks.is_empty()
            || self.overview_marks[0]
                .color
                .iter()
                .zip(color)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        {
            return;
        }
        for mark in &mut self.overview_marks {
            mark.color = color;
        }
        self.rebuild_overview(queue);
    }
    fn rebuild_overview(&mut self, queue: &wgpu::Queue) {
        let instances = self
            .overview_marks
            .iter()
            .map(|mark| RenderInstance {
                rect: [
                    (mark.center[0] - self.render_origin[0]) as f32,
                    (mark.center[1] - self.render_origin[1]) as f32,
                    mark.radius_css,
                    mark.radius_css,
                ],
                color: mark.color,
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                texture_info: [mark.count, 128 | if mark.force { 256 } else { 0 }],
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                geometry_info: [mark.maximum_edge as f32, 1.0, 1.0, 0.0],
            })
            .collect::<Vec<_>>();
        if !instances.is_empty() {
            queue.write_buffer(&self.overview_buffer, 0, bytemuck::cast_slice(&instances));
        }
        self.stats.upload_bytes = self
            .stats
            .upload_bytes
            .saturating_add((instances.len() * mem::size_of::<RenderInstance>()) as u64);
    }

    /// Native screen-sized selection grips, separately rendered from aggregate overview marks.
    /// # Errors
    /// More than four grips or non-finite/out-of-range world coordinates.
    pub fn set_resize_handles(&mut self, queue: &wgpu::Queue, corners: &[[f64; 2]]) -> Result<(), String> {
        if corners.len() > 4
            || corners
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || v.abs() > 1.0e15)
        {
            return Err("invalid native resize handles".into());
        }
        if self.resize_handles == corners {
            return Ok(());
        }
        self.resize_handles.clear();
        self.resize_handles.extend_from_slice(corners);
        self.rebuild_resize_handles(queue);
        Ok(())
    }
    #[must_use]
    pub const fn resize_handle_count(&self) -> usize {
        self.resize_handles.len()
    }
    fn rebuild_resize_handles(&mut self, queue: &wgpu::Queue) {
        let instances = self
            .resize_handles
            .iter()
            .map(|corner| RenderInstance {
                rect: [
                    (corner[0] - self.render_origin[0]) as f32,
                    (corner[1] - self.render_origin[1]) as f32,
                    3.5,
                    3.5,
                ],
                color: [1.0; 4],
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                texture_info: [1, 128 | 256 | 512],
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                geometry_info: [1.0, 1.0, 1.0, 0.0],
            })
            .collect::<Vec<_>>();
        if !instances.is_empty() {
            queue.write_buffer(&self.resize_handle_buffer, 0, bytemuck::cast_slice(&instances));
        }
        self.stats.upload_bytes = self
            .stats
            .upload_bytes
            .saturating_add((instances.len() * mem::size_of::<RenderInstance>()) as u64);
    }

    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clear_color: wgpu::Color,
        scissor: [u32; 4],
        draw_checkerboard: bool,
    ) {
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
            if draw_checkerboard {
                pass.set_pipeline(&self.checker_pipeline);
                pass.draw(0..3, 0..1);
            }
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(1, &self.atlas_bind_group, &[]);
            pass.set_bind_group(2, &self.board_text.bind_group, &[]);
            pass.set_vertex_buffer(0, self.instance_buffer.slice(..));
            pass.draw(0..VERTICES_PER_INSTANCE, 0..self.draw_instance_count);
            if self.layout_mode == LayoutMode::Canvas && !self.overview_marks.is_empty() {
                pass.set_vertex_buffer(0, self.overview_buffer.slice(..));
                pass.draw(
                    0..VERTICES_PER_INSTANCE,
                    0..u32::try_from(self.overview_marks.len()).unwrap_or(0),
                );
            }
            if self.layout_mode == LayoutMode::Canvas && !self.resize_handles.is_empty() {
                pass.set_vertex_buffer(0, self.resize_handle_buffer.slice(..));
                pass.draw(
                    0..VERTICES_PER_INSTANCE,
                    0..u32::try_from(self.resize_handles.len()).unwrap_or(0),
                );
            }
            if self.layout_mode == LayoutMode::Canvas && self.marquee_bounds.is_some() {
                pass.set_vertex_buffer(0, self.marquee_buffer.slice(..));
                pass.draw(0..VERTICES_PER_INSTANCE, 0..1);
            }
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

    pub fn reset_frame_stats(&mut self) {
        self.frame_latency.clear();
        self.stats.last_frame_cpu_ms = 0.0;
        self.stats.frame_sample_count = 0;
        self.stats.frame_cpu_p50_ms = 0.0;
        self.stats.frame_cpu_p95_ms = 0.0;
        self.stats.frame_cpu_p99_ms = 0.0;
        self.stats.frame_cpu_max_ms = 0.0;
    }

    #[must_use]
    pub const fn stats(&self) -> RenderStats {
        self.stats
    }

    #[must_use]
    pub fn hit_test(&self, world_point: [f64; 2]) -> Option<u128> {
        if self.gallery_has_presentation() {
            return self.gallery_hit_test(world_point);
        }
        hit_test_scene(self.layout_mode, &self.scene_assets, world_point)
    }

    #[must_use]
    pub fn asset_rect(&self, asset_key: u128) -> Option<[f64; 4]> {
        scene_asset_rect(self.layout_mode, &self.scene_assets, asset_key)
    }

    #[must_use]
    pub fn active_asset_key(&self) -> Option<u128> {
        self.scene_assets
            .iter()
            .find(|asset| asset.active)
            .map(|asset| asset.asset_key)
    }

    #[must_use]
    pub fn scene_asset(&self, asset_key: u128) -> Option<SceneAsset> {
        self.scene_assets
            .iter()
            .find(|asset| asset.asset_key == asset_key)
            .copied()
    }

    /// Current note geometry, including uncommitted native gesture previews, in canonical order.
    pub fn board_note_assets(&self) -> impl Iterator<Item = &SceneAsset> {
        self.scene_assets.iter().filter(|asset| {
            self.layout_mode == LayoutMode::Canvas
                && self.board_visuals.get(&asset.asset_key) == Some(&BoardVisualKind::Note)
        })
    }

    /// Reads one displayed texel on demand. No retained CPU copy or per-frame readback.
    ///
    /// # Errors
    /// Returns a path-free error if no texture is resident, the point is outside the
    /// source, or the GPU cannot finish the bounded readback.
    pub fn read_preview_color(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        asset_key: u128,
        uv: [f32; 2],
    ) -> Result<PreviewColor, String> {
        if uv
            .iter()
            .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
        {
            return Err("color point is outside the photo".to_owned());
        }
        let resident = self
            .displayed_preview(asset_key)
            .ok_or("photo texture is unavailable")?;
        let x = ((uv[0] * resident.width as f32).floor() as u32).min(resident.width.saturating_sub(1));
        let y = ((uv[1] * resident.height as f32).floor() as u32).min(resident.height.saturating_sub(1));
        let (texture, origin) = match resident.storage {
            PreviewStorage::PhotoDetail => (&self.detail_texture, wgpu::Origin3d { x, y, z: 0 }),
            PreviewStorage::Atlas => {
                let slot =
                    allocation_for_asset(&self.atlas_allocations, self.media_key_for_instance(asset_key))
                        .ok_or("photo texture is unavailable")?;
                (
                    &self.atlas_texture,
                    wgpu::Origin3d {
                        x: slot.x + x,
                        y: slot.y + y,
                        z: slot.page,
                    },
                )
            }
        };
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Photo color readout"),
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let submission = queue.submit(Some(encoder.finish()));
        let slice = buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _sent = sender.send(result);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(1)),
            })
            .map_err(|_| "photo color readback timed out".to_owned())?;
        receiver
            .try_recv()
            .map_err(|_| "photo color readback is unavailable".to_owned())?
            .map_err(|_| "photo color readback failed".to_owned())?;
        let data = slice.get_mapped_range();
        let color = PreviewColor {
            hex: format!("#{:02X}{:02X}{:02X}", data[0], data[1], data[2]),
            rgb: format!("rgb({}, {}, {})", data[0], data[1], data[2]),
            opacity_percent: u8::try_from(u16::from(data[3]) * 100 / 255).unwrap_or(100),
            texel: [x, y],
            dimensions: [resident.width, resident.height],
        };
        drop(data);
        buffer.unmap();
        Ok(color)
    }

    fn media_key_for_instance(&self, instance_key: u128) -> u128 {
        self.scene_assets
            .iter()
            .find(|asset| asset.asset_key == instance_key)
            .map(|asset| asset.media_key)
            .or_else(|| self.gallery_media_key(instance_key))
            .unwrap_or(instance_key)
    }

    #[must_use]
    pub fn displayed_preview(&self, asset_key: u128) -> Option<ResidentPreview> {
        resident_preview(
            self.photo_detail.as_ref(),
            &self.atlas_allocations,
            self.media_key_for_instance(asset_key),
        )
    }

    #[must_use]
    pub fn preview_upload_progress(&self, asset_key: u128) -> Option<PreviewUploadProgress> {
        preview_upload_progress(
            &self.pending_uploads,
            &self.deferred_uploads,
            self.media_key_for_instance(asset_key),
        )
    }

    #[must_use]
    pub fn preview_upload_counts(&self, asset_key: u128) -> (u32, u32) {
        let asset_key = self.media_key_for_instance(asset_key);
        let pending = self
            .pending_uploads
            .iter()
            .filter(|upload| upload.key.asset_key == asset_key)
            .count();
        let deferred = self
            .deferred_uploads
            .iter()
            .filter(|upload| upload.key.asset_key == asset_key)
            .count();
        (
            u32::try_from(pending).unwrap_or(u32::MAX),
            u32::try_from(deferred).unwrap_or(u32::MAX),
        )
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
        let mut unique_assets = self
            .atlas_allocations
            .keys()
            .map(|key| key.asset_key)
            .collect::<HashSet<_>>();
        if let Some(slot) = self.photo_detail {
            unique_assets.insert(slot.asset_key);
        }
        self.stats.textured_assets = u32::try_from(unique_assets.len()).unwrap_or(u32::MAX);
    }

    fn rebuild_instances(&mut self, queue: &wgpu::Queue, fallback_instance_count: u32) {
        self.rebuild_scene_instances(queue, fallback_instance_count);
        self.rebuild_overview(queue);
        self.rebuild_resize_handles(queue);
        self.rebuild_marquee(queue);
    }
    fn rebuild_scene_instances(&mut self, queue: &wgpu::Queue, fallback_instance_count: u32) {
        let mut instances = if let Some(instances) = self.gallery_instances() {
            instances
        } else if self.scene_is_explicit && self.scene_assets.is_empty() {
            Vec::new()
        } else if self.scene_assets.is_empty() {
            generate_instances(self.layout_mode, fallback_instance_count.clamp(1, self.capacity))
        } else {
            generate_scene_instances(
                SceneView {
                    layout_mode: self.layout_mode,
                    origin: self.render_origin,
                },
                &self.scene_assets,
                &self.atlas_allocations,
                self.focus_neighbor_opacity,
                self.compare_detail,
                self.photo_detail.as_ref(),
                &self.placeholder_colors,
            )
        };
        if self.scene_assets.is_empty() && !self.gallery_has_presentation() {
            for instance in &mut instances {
                instance.rect = gpu_relative_rect(instance.rect.map(f64::from), self.render_origin);
            }
        }
        self.apply_board_visuals(&mut instances);
        self.stats.instance_count = u32::try_from(instances.len()).unwrap_or(self.capacity);
        self.interleave_board_text(&mut instances);
        queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&instances));
        self.draw_instance_count = u32::try_from(instances.len()).unwrap_or(self.capacity);
        self.stats.upload_bytes = self
            .stats
            .upload_bytes
            .saturating_add(instances.len() as u64 * mem::size_of::<RenderInstance>() as u64);
    }
    /// Updates native occurrence selection in one instance upload, preserving image residency.
    pub fn set_scene_selection(
        &mut self,
        queue: &wgpu::Queue,
        selected: &std::collections::HashSet<u128>,
        active: Option<u128>,
    ) {
        let mut changed = false;
        for asset in &mut self.scene_assets {
            let next_selected = selected.contains(&asset.asset_key);
            let next_active = active == Some(asset.asset_key) && next_selected;
            changed |= asset.selected != next_selected || asset.active != next_active;
            asset.selected = next_selected;
            asset.active = next_active;
        }
        if changed {
            self.rebuild_scene_instances(queue, 0);
        }
    }
}

fn same_canvas_rect(current: Option<[f64; 4]>, next: [f64; 4]) -> bool {
    current.is_some_and(|current| {
        current
            .iter()
            .zip(next)
            .all(|(left, right)| left.to_bits() == right.to_bits())
    })
}

fn is_resident_preview_target(scene_assets: &[SceneAsset], asset_key: u128) -> bool {
    scene_assets
        .iter()
        .any(|asset| asset.media_key == asset_key && asset.resident)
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
    let canvas_rects = canvas_layout_rect_map(layout_mode, assets);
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
        let rect = scene_rect_for_asset(layout_mode, asset, layout_index, compare_count, &canvas_rects);
        nodes.push(SceneNode {
            id: u64::try_from(asset_index).unwrap_or(u64::MAX),
            bounds: rotated_scene_bounds(layout_mode, asset, rect),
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

fn world_rect_from_scene_rect(rect: [f64; 4]) -> WorldRect {
    WorldRect::from_xywh(rect[0], rect[1], rect[2], rect[3])
}

fn compare_detail_matches(current: CompareDetail, next: CompareDetail) -> bool {
    current.linked == next.linked
        && (current.scale - next.scale).abs() <= f32::EPSILON
        && (current.center[0] - next.center[0]).abs() <= f32::EPSILON
        && (current.center[1] - next.center[1]).abs() <= f32::EPSILON
}

#[derive(Clone, Copy)]
struct SceneView {
    layout_mode: LayoutMode,
    origin: [f64; 2],
}
#[cfg(test)]
impl SceneView {
    const fn new(layout_mode: LayoutMode) -> Self {
        Self {
            layout_mode,
            origin: [0.0; 2],
        }
    }
}
fn gpu_relative_rect(rect: [f64; 4], origin: [f64; 2]) -> [f32; 4] {
    [
        (rect[0] - origin[0]) as f32,
        (rect[1] - origin[1]) as f32,
        rect[2] as f32,
        rect[3] as f32,
    ]
}

fn generate_scene_instances(
    view: SceneView,
    assets: &[SceneAsset],
    allocations: &HashMap<PreviewKey, AtlasAllocation>,
    neighbor_opacity: f32,
    compare_detail: CompareDetail,
    photo_detail: Option<&PhotoDetailSlot>,
    placeholders: &HashMap<u128, [f32; 4]>,
) -> Vec<RenderInstance> {
    let layout_mode = view.layout_mode;
    let compare_count = assets
        .iter()
        .filter(|asset| asset.selected)
        .take(COMPARE_MAX_ITEMS)
        .count();
    let mut compare_index = 0;
    let canvas_rects = canvas_layout_rect_map(layout_mode, assets);
    assets
        .iter()
        .filter_map(|asset| {
            let layout_index = match layout_mode {
                LayoutMode::Focus if !asset.active && neighbor_opacity <= 0.001 => return None,
                LayoutMode::Compare if !asset.selected || compare_index >= COMPARE_MAX_ITEMS => return None,
                LayoutMode::Compare => {
                    let index = compare_index;
                    compare_index += 1;
                    index
                }
                LayoutMode::Grid | LayoutMode::Canvas | LayoutMode::Focus => asset.layout_index,
            };
            let oriented_aspect = oriented_aspect_ratio(asset.aspect_ratio, asset.quarter_turns);
            let rect = scene_rect_for_asset(layout_mode, asset, layout_index, compare_count, &canvas_rects);
            let mut color = placeholders
                .get(&asset.media_key)
                .copied()
                .unwrap_or_else(|| seeded_color(asset.color_seed));
            if layout_mode == LayoutMode::Focus && !asset.active {
                color[3] *= neighbor_opacity;
            }
            let crop_rect = if layout_mode == LayoutMode::Compare && !asset.crop_editing {
                compare_displayed_crop(asset.crop_rect, compare_detail)
            } else {
                asset.crop_rect
            };
            let mut instance = instance_from_parts(
                gpu_relative_rect(rect, view.origin),
                color,
                allocation_for_asset(allocations, asset.media_key),
                photo_detail.filter(|slot| slot.asset_key == asset.media_key),
                asset.selected && layout_mode != LayoutMode::Focus,
                asset.active,
                asset.quarter_turns,
                asset.straighten_degrees,
                oriented_aspect,
                crop_rect,
                asset.crop_editing,
            );
            if layout_mode == LayoutMode::Canvas {
                let (sin, cos) = asset.canvas_rotation_degrees.to_radians().sin_cos();
                instance.geometry_info[2] = cos as f32;
                instance.geometry_info[3] = sin as f32;
            }
            Some(instance)
        })
        .collect()
}

fn scene_rect_for_asset(
    layout_mode: LayoutMode,
    asset: &SceneAsset,
    layout_index: usize,
    compare_count: usize,
    canvas_rects: &HashMap<u128, [f64; 4]>,
) -> [f64; 4] {
    if layout_mode == LayoutMode::Grid
        && let Some(rect) = asset.grid_rect
    {
        return rect;
    }
    if layout_mode == LayoutMode::Canvas {
        if let Some(canvas_rect) = asset.canvas_rect {
            return canvas_rect;
        }
        if let Some(rect) = canvas_rects.get(&asset.asset_key) {
            return *rect;
        }
    }
    if layout_mode == LayoutMode::Focus {
        if let Some(canvas_rect) = asset.canvas_rect {
            return canvas_rect;
        }
        if let Some(rect) = asset.grid_rect {
            return rect;
        }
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
    .map(f64::from)
}
fn canvas_layout_rect_map(layout_mode: LayoutMode, assets: &[SceneAsset]) -> HashMap<u128, [f64; 4]> {
    if layout_mode != LayoutMode::Canvas || assets.iter().all(|asset| asset.canvas_rect.is_some()) {
        // Every position is already canonical; the fallback pack would be ignored by all draws.
        return HashMap::new();
    }
    let inputs = assets
        .iter()
        .map(|asset| CanvasLayoutInput {
            id: asset.asset_key.to_string(),
            aspect: f64::from(effective_aspect_ratio(
                asset.aspect_ratio,
                asset.quarter_turns,
                asset.crop_rect,
                asset.crop_editing,
            )),
            bounds: asset.canvas_rect.map(world_rect_from_scene_rect),
        })
        .collect::<Vec<_>>();
    layout_canvas_items(&inputs, CANVAS_GAP)
        .into_iter()
        .filter_map(|item| {
            let key = item.id.parse::<u128>().ok()?;
            Some((key, world_rect_to_scene_rect(item.bounds)))
        })
        .collect()
}

fn world_rect_to_scene_rect(bounds: WorldRect) -> [f64; 4] {
    bounds.to_xywh()
}

fn enqueue_resident_preview_upload(queue: &mut VecDeque<PreviewUpload>, upload: PreviewUpload) {
    let asset_key = upload.key.asset_key;
    let lod = upload.key.lod;
    let key = upload.key;
    queue.retain(|pending| keep_queued_preview(pending, key, asset_key, lod));
    let insert_at = queue
        .iter()
        .position(|pending| {
            pending.uploaded_rows == 0
                && !(pending.key.asset_key == asset_key && pending.key.lod <= BROWSE_PREVIEW_LOD)
        })
        .unwrap_or(queue.len());
    queue.insert(insert_at, upload);
}

fn replace_deferred_preview_upload(queue: &mut VecDeque<PreviewUpload>, upload: PreviewUpload) {
    let asset_key = upload.key.asset_key;
    let lod = upload.key.lod;
    let key = upload.key;
    queue.retain(|pending| keep_queued_preview(pending, key, asset_key, lod));
    queue.push_back(upload);
    while queue.len() > MAX_DEFERRED_PREVIEW_UPLOADS {
        queue.pop_front();
    }
}

fn keep_queued_preview(pending: &PreviewUpload, key: PreviewKey, asset_key: u128, lod: u16) -> bool {
    pending.key != key
        && (pending.key.asset_key != asset_key
            || pending.uploaded_rows > 0
            || pending.key.lod >= lod
            || pending.key.lod <= BROWSE_PREVIEW_LOD)
}

fn allocation_for_asset(
    allocations: &HashMap<PreviewKey, AtlasAllocation>,
    asset_key: u128,
) -> Option<AtlasAllocation> {
    allocations
        .iter()
        .filter(|(key, _)| key.asset_key == asset_key)
        .max_by_key(|(key, _)| key.lod)
        .map(|(_, allocation)| *allocation)
}

fn resident_preview(
    photo_detail: Option<&PhotoDetailSlot>,
    allocations: &HashMap<PreviewKey, AtlasAllocation>,
    asset_key: u128,
) -> Option<ResidentPreview> {
    if let Some(detail) = photo_detail.filter(|slot| slot.asset_key == asset_key) {
        return Some(ResidentPreview {
            lod: detail.lod,
            width: detail.width,
            height: detail.height,
            storage: PreviewStorage::PhotoDetail,
        });
    }
    allocations
        .iter()
        .filter(|(key, _)| key.asset_key == asset_key)
        .max_by_key(|(key, _)| key.lod)
        .map(|(key, allocation)| ResidentPreview {
            lod: key.lod,
            width: allocation.width,
            height: allocation.height,
            storage: PreviewStorage::Atlas,
        })
}

fn preview_upload_progress(
    pending: &VecDeque<PreviewUpload>,
    deferred: &VecDeque<PreviewUpload>,
    asset_key: u128,
) -> Option<PreviewUploadProgress> {
    pending
        .iter()
        .find(|upload| upload.key.asset_key == asset_key)
        .map(|upload| progress_from_upload(upload, false))
        .or_else(|| {
            deferred
                .iter()
                .find(|upload| upload.key.asset_key == asset_key)
                .map(|upload| progress_from_upload(upload, true))
        })
}

const fn progress_from_upload(upload: &PreviewUpload, deferred: bool) -> PreviewUploadProgress {
    PreviewUploadProgress {
        lod: upload.key.lod,
        width: upload.width,
        height: upload.height,
        uploaded_rows: upload.uploaded_rows,
        deferred,
    }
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
    (oriented * crop_width / crop_height).clamp(0.000_1, 10_000.0)
}

fn oriented_aspect_ratio(aspect_ratio: f32, quarter_turns: u8) -> f32 {
    let base = aspect_ratio.clamp(0.000_1, 10_000.0);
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
    let (typical_width, typical_height) = canvas_display_size(4.0 / 3.0);
    let stride_x = typical_width + CANVAS_GAP;
    let stride_y = typical_height + CANVAS_GAP;
    let columns = (CANVAS_FLOW_ROW_WIDTH / stride_x).floor().max(1.0) as usize;
    let rows = total_assets.div_ceil(columns.max(1));
    let origin_y = -((rows as f64) * stride_y) * 0.5;
    let row = ((camera.world_center.y - origin_y) / stride_y).floor().max(0.0) as usize;
    let target_index = row.saturating_mul(columns.max(1)).min(total_assets - 1);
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
    _color_seed: u32,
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
            let (width, height) = canvas_display_size(f64::from(aspect_ratio));
            let width = width as f32;
            let height = height as f32;
            [width.mul_add(-0.5, 0.0), height.mul_add(-0.5, 0.0), width, height]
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
    let canvas_rects = canvas_layout_rect_map(layout_mode, assets);
    if layout_mode == LayoutMode::Compare {
        let compared = assets
            .iter()
            .filter(|asset| asset.selected)
            .take(COMPARE_MAX_ITEMS)
            .collect::<Vec<_>>();
        let item_count = compared.len();
        return compared.iter().enumerate().rev().find_map(|(index, asset)| {
            let rect = scene_rect_for_asset(layout_mode, asset, index, item_count, &canvas_rects);
            point_in_rotated_rect(layout_mode, asset, world_point, rect).then_some(asset.asset_key)
        });
    }

    assets.iter().rev().find_map(|asset| {
        if layout_mode == LayoutMode::Focus && !asset.active {
            return None;
        }
        let rect = scene_rect_for_asset(layout_mode, asset, asset.layout_index, 0, &canvas_rects);
        point_in_rotated_rect(layout_mode, asset, world_point, rect).then_some(asset.asset_key)
    })
}

fn scene_asset_rect(layout_mode: LayoutMode, assets: &[SceneAsset], asset_key: u128) -> Option<[f64; 4]> {
    let canvas_rects = canvas_layout_rect_map(layout_mode, assets);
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
                scene_rect_for_asset(layout_mode, asset, index, item_count, &canvas_rects)
            });
    }

    assets
        .iter()
        .find(|asset| asset.asset_key == asset_key && (layout_mode != LayoutMode::Focus || asset.active))
        .map(|asset| scene_rect_for_asset(layout_mode, asset, asset.layout_index, 0, &canvas_rects))
}

fn write_rgba_strip(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    origin: wgpu::Origin3d,
    bytes: &[u8],
    width: u32,
    rows: u32,
    mip_level: u32,
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level,
            origin,
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width.saturating_mul(4)),
            rows_per_image: Some(rows),
        },
        wgpu::Extent3d {
            width,
            height: rows,
            depth_or_array_layers: 1,
        },
    );
}

/// Average RGB of a loosely sampled preview, used as the untextured placeholder.
#[must_use]
pub fn dominant_color_from_rgba(rgba: &[u8], width: u32, height: u32) -> Option<[f32; 4]> {
    if width == 0 || height == 0 {
        return None;
    }
    let stride = usize::try_from(width.saturating_mul(4)).ok()?;
    let step_x = width.div_ceil(16).max(1);
    let step_y = height.div_ceil(16).max(1);
    let mut red = 0_u64;
    let mut green = 0_u64;
    let mut blue = 0_u64;
    let mut count = 0_u64;
    let mut y = 0_u32;
    while y < height {
        let mut x = 0_u32;
        while x < width {
            let index = usize::try_from(y)
                .ok()
                .and_then(|row| row.checked_mul(stride))
                .and_then(|row| {
                    usize::try_from(x.saturating_mul(4))
                        .ok()
                        .and_then(|col| row.checked_add(col))
                })?;
            if let Some(pixel) = rgba.get(index..index.saturating_add(4)) {
                red = red.saturating_add(u64::from(pixel[0]));
                green = green.saturating_add(u64::from(pixel[1]));
                blue = blue.saturating_add(u64::from(pixel[2]));
                count = count.saturating_add(1);
            }
            x = x.saturating_add(step_x);
        }
        y = y.saturating_add(step_y);
    }
    if count == 0 {
        return None;
    }
    let scale = 255.0 * count as f32;
    Some([red as f32 / scale, green as f32 / scale, blue as f32 / scale, 1.0])
}

/// One 2×2 box downsample used to fill atlas / detail mip 1.
#[must_use]
#[allow(
    clippy::similar_names,
    reason = "source texel corners share a prefix by design"
)]
pub fn box_downsample_rgba(rgba: &[u8], width: u32, height: u32) -> (Vec<u8>, u32, u32) {
    let dst_width = width.div_ceil(2).max(1);
    let dst_height = height.div_ceil(2).max(1);
    let src_stride = width.saturating_mul(4) as usize;
    let mut out = vec![0_u8; dst_width as usize * dst_height as usize * 4];
    for dst_y in 0..dst_height {
        for dst_x in 0..dst_width {
            let src_x0 = dst_x.saturating_mul(2).min(width.saturating_sub(1));
            let src_y0 = dst_y.saturating_mul(2).min(height.saturating_sub(1));
            let src_x1 = src_x0.saturating_add(1).min(width.saturating_sub(1));
            let src_y1 = src_y0.saturating_add(1).min(height.saturating_sub(1));
            let mut acc = [0_u32; 4];
            let mut samples = 0_u32;
            for (sx, sy) in [
                (src_x0, src_y0),
                (src_x1, src_y0),
                (src_x0, src_y1),
                (src_x1, src_y1),
            ] {
                let index = sy as usize * src_stride + sx as usize * 4;
                if let Some(pixel) = rgba.get(index..index + 4) {
                    acc[0] += u32::from(pixel[0]);
                    acc[1] += u32::from(pixel[1]);
                    acc[2] += u32::from(pixel[2]);
                    acc[3] += u32::from(pixel[3]);
                    samples = samples.saturating_add(1);
                }
            }
            if samples == 0 {
                continue;
            }
            let dest = (dst_y as usize * dst_width as usize + dst_x as usize) * 4;
            if let Some(slot) = out.get_mut(dest..dest + 4) {
                slot[0] = u8::try_from(acc[0] / samples).unwrap_or(u8::MAX);
                slot[1] = u8::try_from(acc[1] / samples).unwrap_or(u8::MAX);
                slot[2] = u8::try_from(acc[2] / samples).unwrap_or(u8::MAX);
                slot[3] = u8::try_from(acc[3] / samples).unwrap_or(u8::MAX);
            }
        }
    }
    (out, dst_width, dst_height)
}

#[allow(
    clippy::too_many_arguments,
    reason = "mip upload needs both textures, the allocation map, and the completed bitmap"
)]
fn write_completed_preview_mip(
    queue: &wgpu::Queue,
    storage: PreviewStorage,
    key: PreviewKey,
    width: u32,
    height: u32,
    rgba: &[u8],
    atlas_texture: &wgpu::Texture,
    detail_texture: &wgpu::Texture,
    allocations: &HashMap<PreviewKey, AtlasAllocation>,
) {
    if ATLAS_MIP_LEVELS < 2 || width < 2 || height < 2 {
        return;
    }
    let (mip, mip_width, mip_height) = box_downsample_rgba(rgba, width, height);
    match storage {
        PreviewStorage::Atlas => {
            let Some(allocation) = allocations.get(&key) else {
                return;
            };
            write_rgba_strip(
                queue,
                atlas_texture,
                wgpu::Origin3d {
                    x: allocation.x / 2,
                    y: allocation.y / 2,
                    z: allocation.page,
                },
                &mip,
                mip_width,
                mip_height,
                1,
            );
        }
        PreviewStorage::PhotoDetail => {
            write_rgba_strip(
                queue,
                detail_texture,
                wgpu::Origin3d::ZERO,
                &mip,
                mip_width,
                mip_height,
                1,
            );
        }
    }
}

fn point_in_rotated_rect(mode: LayoutMode, asset: &SceneAsset, point: [f64; 2], rect: [f64; 4]) -> bool {
    if mode != LayoutMode::Canvas || asset.canvas_rotation_degrees.to_bits() == 0.0_f64.to_bits() {
        return point_in_rect(point, rect);
    }
    let (sin, cos) = asset.canvas_rotation_degrees.to_radians().sin_cos();
    let center = [rect[2].mul_add(0.5, rect[0]), rect[3].mul_add(0.5, rect[1])];
    let delta = [point[0] - center[0], point[1] - center[1]];
    point_in_rect(
        [
            delta[0].mul_add(cos, delta[1].mul_add(sin, center[0])),
            (-delta[0]).mul_add(sin, delta[1].mul_add(cos, center[1])),
        ],
        rect,
    )
}
fn rotated_scene_bounds(mode: LayoutMode, asset: &SceneAsset, rect: [f64; 4]) -> WorldRect {
    if mode != LayoutMode::Canvas || asset.canvas_rotation_degrees.to_bits() == 0.0_f64.to_bits() {
        return world_rect_from_scene_rect(rect);
    }
    let (sin, cos) = asset.canvas_rotation_degrees.to_radians().sin_cos();
    let half_x = cos.abs().mul_add(rect[2] * 0.5, sin.abs() * rect[3] * 0.5);
    let half_y = sin.abs().mul_add(rect[2] * 0.5, cos.abs() * rect[3] * 0.5);
    WorldRect::from_center_size(
        [rect[2].mul_add(0.5, rect[0]), rect[3].mul_add(0.5, rect[1])],
        [half_x * 2.0, half_y * 2.0],
    )
}
fn point_in_rect(point: [f64; 2], rect: [f64; 4]) -> bool {
    let min_x = rect[0];
    let min_y = rect[1];
    let max_x = min_x + rect[2];
    let max_y = min_y + rect[3];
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
    photo_detail: Option<&PhotoDetailSlot>,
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
    let (uv_rect, layer) = if let Some(detail) = photo_detail {
        flags |= PHOTO_DETAIL_FLAG;
        let extent = f32::from(PHOTO_DETAIL_MAX_EDGE);
        (
            [
                0.0,
                0.0,
                (detail.width as f32 / extent).clamp(0.0, 1.0),
                (detail.height as f32 / extent).clamp(0.0, 1.0),
            ],
            0,
        )
    } else {
        allocation.map_or(([0.0, 0.0, 1.0, 1.0], 0), |slot| {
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
        })
    };
    RenderInstance {
        rect,
        color,
        uv_rect,
        texture_info: [layer, flags],
        crop_rect,
        geometry_info: [
            straighten_degrees.to_radians(),
            oriented_aspect.clamp(0.1, 10.0),
            1.0,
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
    use super::SceneView;
    use std::collections::{HashMap, VecDeque};
    use std::time::Duration;

    use glam::{DVec2, Vec2};
    use viewport_engine::{
        CANVAS_FLOW_ROW_WIDTH, CANVAS_GAP, Camera, CompareDetail, GridLayout, GridOptions, SpatialHash,
        WorldRect, canvas_display_size, zoom_camera_to_actual_size, zoom_compare_detail,
    };

    use super::{
        AtlasAllocation, BROWSE_PREVIEW_LOD, CameraUniform, FRAME_LATENCY_WINDOW_SIZE, FrameLatencyWindow,
        INSPECT_PREVIEW_LOD, LayoutMode, PHOTO_DETAIL_FLAG, PHOTO_DETAIL_MAX_EDGE, PhotoDetailSlot,
        PreviewKey, PreviewStorage, RenderInstance, ResidentPreview, SceneAsset, SyntheticRenderer,
        atlas_usable_edge, box_downsample_rgba, build_scene_nodes, canvas_page_window,
        dominant_color_from_rgba, generate_instances, generate_scene_instances, grid_page_window,
        hit_test_scene, is_resident_preview_target, preview_storage_for_size, query_scene_visibility,
        scene_asset_rect, scene_rect, scene_rect_for_asset, seeded_color,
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

        latency.clear();
        assert_eq!(latency.len, 0);
        assert!(latency.percentile_ms(0.95).abs() <= f64::EPSILON);
        assert!(latency.maximum_ms().abs() <= f64::EPSILON);
    }

    fn queued_upload(asset_key: u128, lod: u16, uploaded_rows: u32) -> super::PreviewUpload {
        super::PreviewUpload {
            key: PreviewKey { asset_key, lod },
            width: 4,
            height: 4,
            rgba: vec![0; 64],
            uploaded_rows,
            storage: PreviewStorage::Atlas,
        }
    }

    #[test]
    fn higher_lod_upload_drops_unstarted_inspect_and_jumps_ahead_of_neighbours() {
        let mut queue = VecDeque::new();
        queue.push_back(queued_upload(1, BROWSE_PREVIEW_LOD, 2));
        queue.push_back(queued_upload(1, INSPECT_PREVIEW_LOD, 0));
        queue.push_back(queued_upload(2, 640, 0));
        super::enqueue_resident_preview_upload(&mut queue, queued_upload(1, PHOTO_DETAIL_MAX_EDGE, 0));
        let lods = queue
            .iter()
            .map(|upload| (upload.key.asset_key, upload.key.lod, upload.uploaded_rows))
            .collect::<Vec<_>>();
        assert_eq!(
            lods,
            vec![
                (1, BROWSE_PREVIEW_LOD, 2),
                (1, PHOTO_DETAIL_MAX_EDGE, 0),
                (2, 640, 0),
            ]
        );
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
    }

    #[test]
    fn scene_layout_preserves_asset_count_and_finite_rects() {
        let assets = (0..128)
            .map(|index| SceneAsset {
                grid_rect: None,
                asset_key: index,
                media_key: index,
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
                canvas_rotation_degrees: 0.0,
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
            let instances = generate_scene_instances(
                SceneView::new(layout),
                &assets,
                &allocations,
                0.0,
                CompareDetail::default(),
                None,
                &HashMap::new(),
            );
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
            grid_rect: None,
            asset_key: 10,
            media_key: 10,
            layout_index: 0,
            resident: false,
            aspect_ratio: 1.0,
            color_seed: 1,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            canvas_rotation_degrees: 0.0,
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
    fn previews_that_exceed_the_padded_atlas_use_the_photo_detail_target() {
        assert_eq!(atlas_usable_edge(), 2_044);
        assert_eq!(preview_storage_for_size(1_280, 960), Ok(PreviewStorage::Atlas));
        assert_eq!(
            preview_storage_for_size(2_048, 1_536),
            Ok(PreviewStorage::PhotoDetail)
        );
        assert_eq!(
            preview_storage_for_size(u32::from(PHOTO_DETAIL_MAX_EDGE), 2_304),
            Ok(PreviewStorage::PhotoDetail)
        );
        assert!(preview_storage_for_size(4_097, 64).is_err());
    }

    #[test]
    fn focus_samples_photo_detail_instead_of_a_640_atlas_slot() {
        let detail = PhotoDetailSlot {
            asset_key: 7,
            lod: PHOTO_DETAIL_MAX_EDGE,
            width: 3_000,
            height: 2_000,
        };
        let mut allocations = HashMap::new();
        allocations.insert(
            PreviewKey {
                asset_key: 7,
                lod: 640,
            },
            AtlasAllocation {
                page: 0,
                x: 2,
                y: 2,
                width: 640,
                height: 427,
            },
        );
        let asset = SceneAsset {
            grid_rect: None,
            asset_key: 7,
            media_key: 7,
            layout_index: 0,
            resident: true,
            aspect_ratio: 1.5,
            color_seed: 1,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            canvas_rotation_degrees: 0.0,
            canvas_rect: None,
            selected: false,
            active: true,
        };
        let instances = generate_scene_instances(
            SceneView::new(LayoutMode::Focus),
            &[asset],
            &allocations,
            0.0,
            CompareDetail::default(),
            Some(&detail),
            &HashMap::new(),
        );
        assert_eq!(instances.len(), 1);
        assert_eq!(
            instances[0].texture_info[1] & PHOTO_DETAIL_FLAG,
            PHOTO_DETAIL_FLAG
        );
        assert!((instances[0].uv_rect[2] - 3_000.0 / f32::from(PHOTO_DETAIL_MAX_EDGE)).abs() < 1.0e-5);
        assert_eq!(instances[0].texture_info[1] & 1, 0);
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
        assert!(super::point_in_rect(center, rect.map(f64::from)));
        assert!(!super::point_in_rect([-10_000.0, -10_000.0], rect.map(f64::from)));
    }

    #[test]
    fn hit_test_returns_the_asset_under_the_world_point() {
        let assets = vec![
            SceneAsset {
                grid_rect: None,
                asset_key: 10,
                media_key: 10,
                layout_index: 0,
                resident: true,
                aspect_ratio: 4.0 / 3.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: false,
                active: false,
            },
            SceneAsset {
                grid_rect: None,
                asset_key: 20,
                media_key: 20,
                layout_index: 1,
                resident: true,
                aspect_ratio: 1.0,
                color_seed: 2,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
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
            grid_rect: None,
            asset_key: 10,
            media_key: 10,
            layout_index: 0,
            resident: true,
            aspect_ratio: 4.0 / 3.0,
            color_seed: 1,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.125, 0.0, 0.75, 1.0],
            crop_editing: false,
            canvas_rotation_degrees: 0.0,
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
            grid_rect: None,
            asset_key: 10,
            media_key: 10,
            layout_index: 0,
            resident: true,
            aspect_ratio: 4.0 / 3.0,
            color_seed: 1,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            canvas_rotation_degrees: 0.0,
            canvas_rect: Some(persisted),
            selected: false,
            active: false,
        };

        let justified = SceneAsset {
            grid_rect: Some([16.0, 900.0, 240.0, 180.0]),
            ..asset
        };
        assert_eq!(
            scene_asset_rect(LayoutMode::Grid, &[justified], 10),
            Some([16.0, 900.0, 240.0, 180.0])
        );
        assert_eq!(
            hit_test_scene(LayoutMode::Grid, &[justified], [120.0, 950.0]),
            Some(10)
        );
        assert_eq!(
            hit_test_scene(LayoutMode::Grid, &[justified], [120.0, 200.0]),
            None
        );
        assert_eq!(
            scene_rect_for_asset(LayoutMode::Grid, &justified, 0, 0, &HashMap::new()).map(f64::to_bits),
            [16.0_f64, 900.0, 240.0, 180.0].map(f64::to_bits)
        );
        assert_eq!(
            scene_asset_rect(LayoutMode::Canvas, &[justified], 10),
            Some(persisted)
        );

        assert_eq!(
            scene_asset_rect(LayoutMode::Canvas, &[asset], 10),
            Some(persisted)
        );
        assert_ne!(scene_asset_rect(LayoutMode::Grid, &[asset], 10), Some(persisted));
        assert_eq!(
            hit_test_scene(LayoutMode::Canvas, &[asset], [-260.0, 265.0]),
            Some(10)
        );
        assert_eq!(hit_test_scene(LayoutMode::Canvas, &[asset], [0.0, 0.0]), None);
    }

    #[test]
    fn unpositioned_canvas_assets_use_a_gapped_flow_instead_of_a_spiral() -> Result<(), &'static str> {
        let assets = vec![
            SceneAsset {
                grid_rect: None,
                asset_key: 10,
                media_key: 10,
                layout_index: 0,
                resident: true,
                aspect_ratio: 3.0 / 4.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: false,
                active: false,
            },
            SceneAsset {
                grid_rect: None,
                asset_key: 20,
                media_key: 20,
                layout_index: 1,
                resident: true,
                aspect_ratio: 16.0 / 9.0,
                color_seed: 2,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: false,
                active: false,
            },
        ];
        let first = scene_asset_rect(LayoutMode::Canvas, &assets, 10).ok_or("missing first rectangle")?;
        let second = scene_asset_rect(LayoutMode::Canvas, &assets, 20).ok_or("missing second rectangle")?;
        let left = WorldRect::from_xywh(first[0], first[1], first[2], first[3]);
        let right = WorldRect::from_xywh(second[0], second[1], second[2], second[3]);
        assert!(!left.intersects(right.expanded(viewport_engine::CANVAS_GAP / 2.0 - 0.5)));
        assert!(
            (left.width() / left.height() - 3.0 / 4.0).abs() < 0.02,
            "portrait ratio must be preserved"
        );
        Ok(())
    }

    #[test]
    fn overlapping_stamped_canvas_rects_stay_overlapping_during_interaction() -> Result<(), &'static str> {
        let assets = [
            SceneAsset {
                grid_rect: None,
                asset_key: 10,
                media_key: 10,
                layout_index: 0,
                resident: true,
                aspect_ratio: 4.0 / 3.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: Some([0.0, 0.0, 120.0, 80.0]),
                selected: false,
                active: false,
            },
            SceneAsset {
                grid_rect: None,
                asset_key: 20,
                media_key: 20,
                layout_index: 1,
                resident: true,
                aspect_ratio: 4.0 / 3.0,
                color_seed: 2,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: Some([10.0, 10.0, 120.0, 80.0]),
                selected: false,
                active: false,
            },
        ];
        let first = scene_asset_rect(LayoutMode::Canvas, &assets, 10).ok_or("missing first rectangle")?;
        let second = scene_asset_rect(LayoutMode::Canvas, &assets, 20).ok_or("missing second rectangle")?;
        assert_eq!(
            first.map(f64::to_bits),
            [0.0_f64, 0.0, 120.0, 80.0].map(f64::to_bits)
        );
        assert_eq!(
            second.map(f64::to_bits),
            [10.0_f64, 10.0, 120.0, 80.0].map(f64::to_bits)
        );
        let left = WorldRect::from_xywh(first[0], first[1], first[2], first[3]);
        let right = WorldRect::from_xywh(second[0], second[1], second[2], second[3]);
        assert!(left.intersects(right));
        Ok(())
    }

    #[test]
    fn crop_editing_keeps_outer_scene_rect_stable() {
        let full = SceneAsset {
            grid_rect: None,
            asset_key: 10,
            media_key: 10,
            layout_index: 0,
            resident: true,
            aspect_ratio: 4.0 / 3.0,
            color_seed: 0,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: true,
            canvas_rotation_degrees: 0.0,
            canvas_rect: None,
            selected: true,
            active: true,
        };
        let cropped = SceneAsset {
            grid_rect: None,
            crop_rect: [0.2, 0.1, 0.5, 0.7],
            ..full
        };

        assert_eq!(
            scene_asset_rect(LayoutMode::Focus, &[full], 10),
            scene_asset_rect(LayoutMode::Focus, &[cropped], 10),
        );
    }

    #[test]
    fn focus_layout_keeps_the_browse_world_rect_when_present() {
        let asset = SceneAsset {
            grid_rect: Some([120.0, 40.0, 160.0, 90.0]),
            asset_key: 7,
            media_key: 7,
            layout_index: 3,
            resident: true,
            aspect_ratio: 16.0 / 9.0,
            color_seed: 1,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            canvas_rotation_degrees: 0.0,
            canvas_rect: None,
            selected: true,
            active: true,
        };
        assert_eq!(
            scene_asset_rect(LayoutMode::Focus, &[asset], 7),
            Some([120.0, 40.0, 160.0, 90.0])
        );
        let neighbor = SceneAsset {
            asset_key: 8,

            media_key: 8,
            active: false,
            selected: false,
            grid_rect: Some([300.0, 40.0, 160.0, 90.0]),
            ..asset
        };
        let faded = generate_scene_instances(
            SceneView::new(LayoutMode::Focus),
            &[asset, neighbor],
            &HashMap::new(),
            0.4,
            CompareDetail::default(),
            None,
            &HashMap::new(),
        );
        assert_eq!(faded.len(), 2);
        assert!((faded[1].color[3] - 0.4).abs() < 1.0e-5);
        let hidden = generate_scene_instances(
            SceneView::new(LayoutMode::Focus),
            &[asset, neighbor],
            &HashMap::new(),
            0.0,
            CompareDetail::default(),
            None,
            &HashMap::new(),
        );
        assert_eq!(hidden.len(), 1);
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
    fn canvas_page_window_tracks_a_deep_flow_position_without_unbounding_residency() {
        let target_index = 8_000;
        let total: usize = 10_000;
        let (typical_width, typical_height) = canvas_display_size(4.0 / 3.0);
        let stride_x = typical_width + CANVAS_GAP;
        let stride_y = typical_height + CANVAS_GAP;
        let columns = (CANVAS_FLOW_ROW_WIDTH / stride_x).floor().max(1.0) as usize;
        let rows = total.div_ceil(columns.max(1));
        let origin_y = -((rows as f64) * stride_y) * 0.5;
        let row = target_index / columns.max(1);
        let column = target_index % columns.max(1);
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_200.0, 800.0), 2.0);
        camera.world_center = DVec2::new(
            (column as f64 + 0.5).mul_add(stride_x, -(columns as f64 * stride_x) * 0.5),
            (row as f64 + 0.5).mul_add(stride_y, origin_y),
        );

        let window = canvas_page_window(camera, total, 512, 2);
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
                grid_rect: None,
                asset_key: 10,
                media_key: 10,
                layout_index: 0,
                resident: true,
                aspect_ratio: 16.0 / 9.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: false,
                active: false,
            },
            SceneAsset {
                grid_rect: None,
                asset_key: 20,
                media_key: 20,
                layout_index: 1,
                resident: true,
                aspect_ratio: 4.0 / 5.0,
                color_seed: 2,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: true,
                active: true,
            },
        ];
        let instances = generate_scene_instances(
            SceneView::new(LayoutMode::Focus),
            &assets,
            &HashMap::new(),
            0.0,
            CompareDetail::default(),
            None,
            &HashMap::new(),
        );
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
                grid_rect: None,
                asset_key: u128::from(index + 10),
                media_key: u128::from(index + 10),
                layout_index: index as usize,
                resident: true,
                aspect_ratio: if index % 2 == 0 { 16.0 / 9.0 } else { 4.0 / 5.0 },
                color_seed: index,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: index != 1,
                active: index == 0,
            })
            .collect::<Vec<_>>();
        let instances = generate_scene_instances(
            SceneView::new(LayoutMode::Compare),
            &assets,
            &HashMap::new(),
            0.0,
            CompareDetail::default(),
            None,
            &HashMap::new(),
        );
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
        assert!(instances.iter().all(|instance| {
            instance
                .crop_rect
                .iter()
                .zip([0.0, 0.0, 1.0, 1.0])
                .all(|(got, want)| (got - want).abs() < 1.0e-6)
        }));
        let zoomed = zoom_compare_detail(CompareDetail::default(), [0.5, 0.5], 1.0);
        let zoomed_instances = generate_scene_instances(
            SceneView::new(LayoutMode::Compare),
            &assets,
            &HashMap::new(),
            0.0,
            zoomed,
            None,
            &HashMap::new(),
        );
        let window = zoomed.window();
        assert!(zoomed_instances.iter().all(|instance| {
            instance
                .crop_rect
                .iter()
                .zip(window)
                .all(|(got, want)| (got - want).abs() < 1.0e-4)
        }));
        assert!(
            instances[0]
                .rect
                .iter()
                .zip(zoomed_instances[0].rect)
                .all(|(fitted, zoomed_rect)| (fitted - zoomed_rect).abs() < 1.0e-4)
        );
    }

    #[test]
    fn focus_samples_the_highest_resident_atlas_lod() {
        let low = AtlasAllocation {
            page: 0,
            x: 2,
            y: 2,
            width: 160,
            height: 90,
        };
        let inspect = AtlasAllocation {
            page: 1,
            x: 2,
            y: 2,
            width: 1_280,
            height: 853,
        };
        let detail = AtlasAllocation {
            page: 2,
            x: 2,
            y: 2,
            width: 2_000,
            height: 1_333,
        };
        let mut allocations = HashMap::new();
        allocations.insert(
            PreviewKey {
                asset_key: 42,
                lod: 160,
            },
            low,
        );
        assert_eq!(super::allocation_for_asset(&allocations, 42), Some(low));
        allocations.insert(
            PreviewKey {
                asset_key: 42,
                lod: 1_280,
            },
            inspect,
        );
        allocations.insert(
            PreviewKey {
                asset_key: 42,
                lod: PHOTO_DETAIL_MAX_EDGE,
            },
            detail,
        );
        assert_eq!(super::allocation_for_asset(&allocations, 42), Some(detail));
        assert_eq!(
            super::resident_preview(None, &allocations, 42),
            Some(ResidentPreview {
                lod: PHOTO_DETAIL_MAX_EDGE,
                width: 2_000,
                height: 1_333,
                storage: PreviewStorage::Atlas,
            })
        );
        let photo_detail = PhotoDetailSlot {
            asset_key: 42,
            lod: PHOTO_DETAIL_MAX_EDGE,
            width: 4_096,
            height: 2_731,
        };
        assert_eq!(
            super::resident_preview(Some(&photo_detail), &allocations, 42),
            Some(ResidentPreview {
                lod: PHOTO_DETAIL_MAX_EDGE,
                width: 4_096,
                height: 2_731,
                storage: PreviewStorage::PhotoDetail,
            })
        );
    }

    #[test]
    fn visibility_separates_camera_bounds_from_overscan() {
        let assets = (0..36)
            .map(|index| SceneAsset {
                grid_rect: None,
                asset_key: u128::from(index),
                media_key: u128::from(index),
                layout_index: index as usize,
                resident: true,
                aspect_ratio: 4.0 / 3.0,
                color_seed: index,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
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

    const CHECKERBOARD_SOURCE: u32 = 8;
    const CHECKERBOARD_VIEWPORT_CSS: f32 = 16.0;
    const CHECKERBOARD_DPI: f32 = 2.0;

    fn checkerboard_rgba(size: u32) -> Vec<u8> {
        let mut rgba = vec![0_u8; usize::try_from(size.saturating_mul(size).saturating_mul(4)).unwrap_or(0)];
        for y in 0..size {
            for x in 0..size {
                let on = (x + y) % 2 == 0;
                let index = usize::try_from((y * size + x) * 4).unwrap_or(0);
                let value = if on { 255 } else { 0 };
                rgba[index] = value;
                rgba[index + 1] = value;
                rgba[index + 2] = value;
                rgba[index + 3] = 255;
            }
        }
        rgba
    }

    pub fn request_test_gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok()?;
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("checkerboard actual-size test"),
            required_features: wgpu::Features::empty(),
            required_limits: adapter.limits(),
            experimental_features: wgpu::ExperimentalFeatures::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .ok()
    }

    #[test]
    fn color_readout_reads_exact_srgb_texels_and_rejects_outside_points() -> Result<(), String> {
        let (device, queue) = request_test_gpu().ok_or("GPU adapter required for color inspection")?;
        let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
        renderer.set_scene(
            &queue,
            &[SceneAsset {
                grid_rect: None,
                asset_key: 42,
                media_key: 42,
                layout_index: 0,
                resident: true,
                aspect_ratio: 1.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: false,
                active: true,
            }],
        );
        renderer.queue_preview(
            42,
            INSPECT_PREVIEW_LOD,
            2,
            2,
            vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, 17, 34, 51, 255],
        )?;
        renderer.process_preview_uploads(&queue);
        for (uv, hex, rgb, alpha, point) in [
            ([0.0, 0.0], "#FF0000", "rgb(255, 0, 0)", 100, [0, 0]),
            ([0.75, 0.25], "#00FF00", "rgb(0, 255, 0)", 50, [1, 0]),
            ([1.0, 1.0], "#112233", "rgb(17, 34, 51)", 100, [1, 1]),
        ] {
            let readout = renderer.read_preview_color(&device, &queue, 42, uv)?;
            assert_eq!(readout.hex, hex);
            assert_eq!(readout.rgb, rgb);
            assert_eq!(readout.opacity_percent, alpha);
            assert_eq!(readout.texel, point);
            assert_eq!(readout.dimensions, [2, 2]);
        }
        assert!(
            renderer
                .read_preview_color(&device, &queue, 42, [-0.1, 0.0])
                .is_err()
        );
        assert!(
            renderer
                .read_preview_color(&device, &queue, 43, [0.5, 0.5])
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn animation_reuses_resident_texture_and_color_matches_native_export_math() -> Result<(), String> {
        let (device, queue) = request_test_gpu().ok_or("GPU adapter required for Photo playback")?;
        let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
        renderer.set_layout(&queue, LayoutMode::Focus, 1);
        renderer.set_scene(
            &queue,
            &[SceneAsset {
                grid_rect: None,
                asset_key: 42,
                media_key: 42,
                layout_index: 0,
                resident: true,
                aspect_ratio: 1.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: false,
                active: true,
            }],
        );
        renderer.queue_preview(42, u16::MAX, 2, 2, [128, 64, 32, 255].repeat(4))?;
        renderer.process_preview_uploads(&queue);
        let resident = renderer.displayed_preview(42);
        let rect = renderer.asset_rect(42).ok_or("photo rectangle missing")?;
        let mut camera = Camera::default();
        camera.resize(Vec2::splat(64.0), 1.0);
        camera.world_center = glam::DVec2::new(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        camera.log2_zoom = (64.0 / rect[2]).log2();
        let color = [1_000, 1_500, 0];
        renderer.update_camera(
            &queue,
            CameraUniform::from_camera(camera, [0.0; 2], [64.0; 2]).with_photo_color(Some(color)),
        );
        let actual = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 64, 32, 32);
        let source = [128_u8, 64, 32]
            .map(|channel| viewport_engine::srgb_channel_to_linear(f32::from(channel) / 255.0));
        let expected = viewport_engine::adjust_photo_linear(source, color)
            .map(|channel| (viewport_engine::linear_channel_to_srgb(channel) * 255.0).round() as u8);
        for index in 0..3 {
            assert!(
                actual[index].abs_diff(expected[index]) <= 2,
                "GPU adjustment must match export within two RGBA8 levels"
            );
        }
        assert!(renderer.update_animation_frame(&queue, 42, 2, 2, &[0, 0, 255, 128].repeat(4)));
        assert_eq!(renderer.displayed_preview(42), resident);
        assert_eq!(
            renderer.read_preview_color(&device, &queue, 42, [0.5, 0.5])?.hex,
            "#0000FF"
        );
        assert!(!renderer.update_animation_frame(&queue, 42, 3, 2, &[0; 24]));
        Ok(())
    }

    #[test]
    fn pixel_grid_darkens_boundaries_and_keeps_pixel_centers_at_high_zoom() -> Result<(), String> {
        let (device, queue) = request_test_gpu().ok_or("GPU adapter required for pixel grid")?;
        let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
        renderer.set_layout(&queue, LayoutMode::Focus, 1);
        renderer.set_scene(
            &queue,
            &[SceneAsset {
                grid_rect: None,
                asset_key: 42,
                media_key: 42,
                layout_index: 0,
                resident: true,
                aspect_ratio: 1.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: false,
                active: true,
            }],
        );
        renderer.queue_preview(42, INSPECT_PREVIEW_LOD, 8, 8, vec![255; 8 * 8 * 4])?;
        renderer.process_preview_uploads(&queue);
        let rect = renderer.asset_rect(42).ok_or("photo rectangle missing")?;
        let mut camera = Camera::default();
        camera.resize(Vec2::new(64.0, 64.0), 1.0);
        camera.world_center = glam::DVec2::new(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        camera.log2_zoom = (64.0 / rect[2]).log2();
        let uniform = CameraUniform::from_camera(camera, [0.0; 2], [64.0; 2]);
        renderer.update_camera(&queue, uniform.with_pixel_grid(false));
        let plain = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 64, 8, 12);
        renderer.update_camera(&queue, uniform.with_pixel_grid(true));
        let border = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 64, 8, 12);
        let center = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 64, 12, 12);
        assert!(
            plain[0] > border[0].saturating_add(20),
            "grid boundary must be visible"
        );
        assert!(center[0] >= 250, "grid must preserve the interior color");
        Ok(())
    }

    #[test]
    #[allow(
        clippy::expect_used,
        clippy::panic,
        clippy::too_many_lines,
        reason = "live Metal/wgpu readback needs a sequential GPU setup and fails closed without an adapter"
    )]
    fn eight_by_eight_checkerboard_at_actual_size_on_retina_reads_one_source_pixel_per_physical_pixel() {
        let Some((device, queue)) = request_test_gpu() else {
            panic!("Metal/wgpu adapter required for the A6 checkerboard readback");
        };
        let physical = (CHECKERBOARD_VIEWPORT_CSS * CHECKERBOARD_DPI) as u32;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = SyntheticRenderer::new(&device, format, 4);
        renderer.set_layout(&queue, LayoutMode::Focus, 1);

        let asset_key = 42_u128;
        renderer.set_scene(
            &queue,
            &[SceneAsset {
                grid_rect: None,
                asset_key,
                media_key: asset_key,
                layout_index: 0,
                resident: true,
                aspect_ratio: 1.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: Some([
                    0.0,
                    0.0,
                    f64::from(CHECKERBOARD_SOURCE),
                    f64::from(CHECKERBOARD_SOURCE),
                ]),
                selected: false,
                active: true,
            }],
        );
        renderer
            .queue_preview(
                asset_key,
                INSPECT_PREVIEW_LOD,
                CHECKERBOARD_SOURCE,
                CHECKERBOARD_SOURCE,
                checkerboard_rgba(CHECKERBOARD_SOURCE),
            )
            .expect("queue checkerboard preview");
        renderer.process_preview_uploads(&queue);

        let mut camera = Camera::default();
        camera.resize(
            Vec2::new(CHECKERBOARD_VIEWPORT_CSS, CHECKERBOARD_VIEWPORT_CSS),
            CHECKERBOARD_DPI,
        );
        let rect = WorldRect::from_xywh(
            0.0,
            0.0,
            f64::from(CHECKERBOARD_SOURCE),
            f64::from(CHECKERBOARD_SOURCE),
        );
        zoom_camera_to_actual_size(&mut camera, rect, f64::from(CHECKERBOARD_SOURCE));
        renderer.update_camera(
            &queue,
            CameraUniform::from_camera(camera, [0.0, 0.0], [physical as f32, physical as f32]),
        );

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("checkerboard readback target"),
            size: wgpu::Extent3d {
                width: physical,
                height: physical,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let bytes_per_row = physical
            .saturating_mul(4)
            .div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("checkerboard readback buffer"),
            size: u64::from(bytes_per_row.saturating_mul(physical)),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("checkerboard encode"),
        });
        renderer.encode(
            &mut encoder,
            &target.create_view(&wgpu::TextureViewDescriptor::default()),
            wgpu::Color {
                r: 0.2,
                g: 0.0,
                b: 0.8,
                a: 1.0,
            },
            [0, 0, physical, physical],
            false,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(physical),
                },
            },
            wgpu::Extent3d {
                width: physical,
                height: physical,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| ());
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(5)),
            })
            .expect("wait for checkerboard readback");
        let data = slice.get_mapped_range();

        let origin = ((physical - CHECKERBOARD_SOURCE) / 2) as usize;
        let sample = |x: usize, y: usize| -> [u8; 4] {
            let row = y * bytes_per_row as usize;
            let column = x * 4;
            [
                data[row + column],
                data[row + column + 1],
                data[row + column + 2],
                data[row + column + 3],
            ]
        };
        for y in 0..CHECKERBOARD_SOURCE as usize {
            for x in 0..CHECKERBOARD_SOURCE as usize {
                let pixel = sample(origin + x, origin + y);
                let expected = if (x + y) % 2 == 0 { 255 } else { 0 };
                assert!(
                    pixel[0].abs_diff(expected) < 48
                        && pixel[1].abs_diff(expected) < 48
                        && pixel[2].abs_diff(expected) < 48,
                    "physical pixel ({x},{y}) at framebuffer ({}, {}) = {pixel:?}, expected gray {expected}",
                    origin + x,
                    origin + y
                );
            }
        }
        let outside = sample(1, 1);
        assert!(
            outside[0].abs_diff(124) < 12 && outside[1] < 12 && outside[2] > 200,
            "framebuffer origin should stay the sRGB clear color, got {outside:?}"
        );
    }

    #[test]
    #[allow(
        clippy::expect_used,
        clippy::panic,
        clippy::too_many_lines,
        reason = "live Metal/wgpu readback needs a sequential GPU setup and fails closed without an adapter"
    )]
    fn solid_display_p3_orange_at_actual_size_reads_back_without_a_window_capture() {
        let Some((device, queue)) = request_test_gpu() else {
            panic!("Metal/wgpu adapter required for the solid orange readback");
        };
        let physical = (CHECKERBOARD_VIEWPORT_CSS * CHECKERBOARD_DPI) as u32;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = SyntheticRenderer::new(&device, format, 4);
        renderer.set_layout(&queue, LayoutMode::Focus, 1);
        let asset_key = 7_u128;
        renderer.set_scene(
            &queue,
            &[SceneAsset {
                grid_rect: None,
                asset_key,
                media_key: asset_key,
                layout_index: 0,
                resident: true,
                aspect_ratio: 1.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: Some([
                    0.0,
                    0.0,
                    f64::from(CHECKERBOARD_SOURCE),
                    f64::from(CHECKERBOARD_SOURCE),
                ]),
                selected: false,
                active: true,
            }],
        );
        let orange = [216_u8, 69, 0];
        renderer
            .queue_preview(
                asset_key,
                INSPECT_PREVIEW_LOD,
                CHECKERBOARD_SOURCE,
                CHECKERBOARD_SOURCE,
                solid_rgba(CHECKERBOARD_SOURCE, orange),
            )
            .expect("queue orange preview");
        renderer.process_preview_uploads(&queue);

        let mut camera = Camera::default();
        camera.resize(
            Vec2::new(CHECKERBOARD_VIEWPORT_CSS, CHECKERBOARD_VIEWPORT_CSS),
            CHECKERBOARD_DPI,
        );
        let rect = WorldRect::from_xywh(
            0.0,
            0.0,
            f64::from(CHECKERBOARD_SOURCE),
            f64::from(CHECKERBOARD_SOURCE),
        );
        zoom_camera_to_actual_size(&mut camera, rect, f64::from(CHECKERBOARD_SOURCE));
        renderer.update_camera(
            &queue,
            CameraUniform::from_camera(camera, [0.0, 0.0], [physical as f32, physical as f32]),
        );

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("orange readback target"),
            size: wgpu::Extent3d {
                width: physical,
                height: physical,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let bytes_per_row = physical
            .saturating_mul(4)
            .div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("orange readback buffer"),
            size: u64::from(bytes_per_row.saturating_mul(physical)),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("orange encode"),
        });
        renderer.encode(
            &mut encoder,
            &target.create_view(&wgpu::TextureViewDescriptor::default()),
            wgpu::Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            [0, 0, physical, physical],
            false,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(physical),
                },
            },
            wgpu::Extent3d {
                width: physical,
                height: physical,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| ());
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(5)),
            })
            .expect("wait for orange readback");
        let data = slice.get_mapped_range();
        let origin = ((physical - CHECKERBOARD_SOURCE) / 2) as usize;
        let sample = |x: usize, y: usize| -> [u8; 4] {
            let row = y * bytes_per_row as usize;
            let column = x * 4;
            [
                data[row + column],
                data[row + column + 1],
                data[row + column + 2],
                data[row + column + 3],
            ]
        };
        for y in 2..6 {
            for x in 2..6 {
                let pixel = sample(origin + x, origin + y);
                assert!(
                    pixel[0].abs_diff(orange[0]) <= 1
                        && pixel[1].abs_diff(orange[1]) <= 1
                        && pixel[2].abs_diff(orange[2]) <= 1
                        && pixel[3] == 255,
                    "presented orange at ({x},{y}) = {pixel:?}"
                );
            }
        }
        let outside = sample(1, 1);
        assert_eq!(outside, [0, 0, 0, 255], "black clear must stay outside the image");
    }

    fn photo_srgb_clear(rgb: [u8; 3]) -> wgpu::Color {
        // Same macOS sRGB-attachment decode as `viewport_host::clear_color`.
        let decode = |channel: u8| {
            let encoded = f64::from(channel) / 255.0;
            if encoded <= 0.040_45 {
                encoded / 12.92
            } else {
                ((encoded + 0.055) / 1.055).powf(2.4)
            }
        };
        wgpu::Color {
            r: decode(rgb[0]),
            g: decode(rgb[1]),
            b: decode(rgb[2]),
            a: 1.0,
        }
    }

    #[allow(
        clippy::expect_used,
        clippy::too_many_lines,
        reason = "the readback has to stay mapped until the sampled pixel is copied"
    )]
    pub fn sample_presented_pixel(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut SyntheticRenderer,
        clear: wgpu::Color,
        physical: u32,
        x: u32,
        y: u32,
    ) -> [u8; 4] {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("photo background readback"),
            size: wgpu::Extent3d {
                width: physical,
                height: physical,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let bytes_per_row = physical
            .saturating_mul(4)
            .div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("photo background readback buffer"),
            size: u64::from(bytes_per_row.saturating_mul(physical)),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("photo background encode"),
        });
        renderer.encode(
            &mut encoder,
            &target.create_view(&wgpu::TextureViewDescriptor::default()),
            clear,
            [0, 0, physical, physical],
            false,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(physical),
                },
            },
            wgpu::Extent3d {
                width: physical,
                height: physical,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| ());
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(5)),
            })
            .expect("wait for photo background readback");
        let data = slice.get_mapped_range();
        let row = usize::try_from(y.min(physical.saturating_sub(1))).unwrap_or(0)
            * usize::try_from(bytes_per_row).unwrap_or(0);
        let column = usize::try_from(x.min(physical.saturating_sub(1)))
            .unwrap_or(0)
            .saturating_mul(4);
        let pixel = [
            data[row + column],
            data[row + column + 1],
            data[row + column + 2],
            data[row + column + 3],
        ];
        drop(data);
        buffer.unmap();
        pixel
    }

    #[test]
    #[allow(
        clippy::expect_used,
        clippy::panic,
        clippy::too_many_lines,
        reason = "live Metal/wgpu readback needs a sequential GPU setup and fails closed without an adapter"
    )]
    fn photo_backgrounds_and_a_fitted_flat_read_back_on_the_srgb_target() {
        let Some((device, queue)) = request_test_gpu() else {
            panic!("Metal/wgpu adapter required for the photo background readback");
        };
        let physical = 32_u32;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = SyntheticRenderer::new(&device, format, 4);
        renderer.set_layout(&queue, LayoutMode::Focus, 1);
        let backgrounds = [
            ([17_u8, 17, 16], "dark theme"),
            ([237, 237, 232], "light theme"),
            ([0, 0, 0], "black photo background"),
        ];
        for (rgb, label) in backgrounds {
            let pixel = sample_presented_pixel(
                &device,
                &queue,
                &mut renderer,
                photo_srgb_clear(rgb),
                physical,
                0,
                0,
            );
            assert!(
                pixel[0].abs_diff(rgb[0]) <= 1
                    && pixel[1].abs_diff(rgb[1]) <= 1
                    && pixel[2].abs_diff(rgb[2]) <= 1
                    && pixel[3] == 255,
                "{label} read back {pixel:?}, palette {rgb:?}"
            );
        }

        let source = 32_u32;
        let asset_key = 9_u128;
        renderer.set_scene(
            &queue,
            &[SceneAsset {
                grid_rect: None,
                asset_key,
                media_key: asset_key,
                layout_index: 0,
                resident: true,
                aspect_ratio: 1.0,
                color_seed: 1,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: Some([0.0, 0.0, f64::from(source), f64::from(source)]),
                selected: false,
                active: true,
            }],
        );
        let green = [0_u8, 160, 40];
        renderer
            .queue_preview(
                asset_key,
                INSPECT_PREVIEW_LOD,
                source,
                source,
                solid_rgba(source, green),
            )
            .expect("queue fitted flat");
        renderer.process_preview_uploads(&queue);
        assert!(
            renderer.stats().textured_assets >= 1,
            "fitted flat must reach the atlas before readback"
        );

        let mut camera = Camera::default();
        camera.resize(Vec2::new(16.0, 16.0), 2.0);
        let rect = WorldRect::from_xywh(0.0, 0.0, f64::from(source), f64::from(source));
        camera.fit_world_rect(rect, 2.0);
        let inset = camera.world_to_screen(DVec2::new(rect.min_x, rect.min_y)) * camera.dpi_scale;
        assert!(
            inset.x > 1.0 && inset.y > 1.0,
            "fit margin should leave the framebuffer corner clear, got {inset:?}"
        );
        renderer.update_camera(
            &queue,
            CameraUniform::from_camera(camera, [0.0, 0.0], [physical as f32, physical as f32]),
        );
        let center = sample_presented_pixel(
            &device,
            &queue,
            &mut renderer,
            photo_srgb_clear([0, 0, 0]),
            physical,
            physical / 2,
            physical / 2,
        );
        assert!(
            center[0].abs_diff(green[0]) <= 1
                && center[1].abs_diff(green[1]) <= 1
                && center[2].abs_diff(green[2]) <= 1
                && center[3] == 255,
            "fitted flat center read back {center:?}"
        );
        let corner = sample_presented_pixel(
            &device,
            &queue,
            &mut renderer,
            photo_srgb_clear([0, 0, 0]),
            physical,
            0,
            0,
        );
        assert_eq!(
            corner,
            [0, 0, 0, 255],
            "fit margin must stay the black photo background"
        );
    }

    const JUSTIFIED_ASPECTS: [f64; 4] = [0.5, 1.0, 1.5, 4.0];
    const JUSTIFIED_COLORS: [[u8; 3]; 4] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
    const JUSTIFIED_GRID_WIDTH: f64 = 320.0;
    const JUSTIFIED_VIEWPORT_HEIGHT: f32 = 96.0;

    fn solid_rgba(size: u32, rgb: [u8; 3]) -> Vec<u8> {
        let pixels = usize::try_from(size.saturating_mul(size)).unwrap_or(0);
        let mut rgba = vec![0_u8; pixels.saturating_mul(4)];
        for pixel in rgba.chunks_exact_mut(4) {
            pixel[0] = rgb[0];
            pixel[1] = rgb[1];
            pixel[2] = rgb[2];
            pixel[3] = 255;
        }
        rgba
    }

    fn clamp_px(value: f64, max: u32) -> u32 {
        if !value.is_finite() || value <= 0.0 {
            0
        } else {
            let rounded = value.round();
            let limit = f64::from(max.saturating_sub(1));
            if rounded >= limit {
                max.saturating_sub(1)
            } else {
                rounded as u32
            }
        }
    }

    fn classified_justified_tile(pixel: [u8; 4]) -> Option<usize> {
        JUSTIFIED_COLORS
            .iter()
            .enumerate()
            .find(|(_, rgb)| {
                pixel[0].abs_diff(rgb[0]) < 64
                    && pixel[1].abs_diff(rgb[1]) < 64
                    && pixel[2].abs_diff(rgb[2]) < 64
            })
            .map(|(index, _)| index)
    }

    #[test]
    #[allow(
        clippy::expect_used,
        clippy::panic,
        clippy::too_many_lines,
        reason = "live Metal/wgpu readback needs a sequential GPU setup and fails closed without an adapter"
    )]
    fn justified_grid_row_of_portrait_square_landscape_and_panorama_reads_distinct_aspect_widths() {
        let Some((device, queue)) = request_test_gpu() else {
            panic!("Metal/wgpu adapter required for the A1 justified-row readback");
        };
        let options = GridOptions {
            width: JUSTIFIED_GRID_WIDTH,
            target_height: 40.0,
            gap: 8.0,
            padding: 8.0,
        };
        let aspects = JUSTIFIED_ASPECTS.into_iter().cycle().take(8).collect::<Vec<_>>();
        let layout = GridLayout::new(&aspects, options);
        assert!(
            layout.rows().len() > 1,
            "A1 needs a complete justified row plus a following row"
        );
        let first_row = &layout.rows()[0];
        assert_eq!(first_row.items.len(), 4);
        assert!((layout.rects()[first_row.items.start].min_x - options.padding).abs() < 0.001);
        assert!(
            (layout.rects()[first_row.items.end - 1].max_x - (options.width - options.padding)).abs() < 0.001
        );
        for (offset, aspect) in JUSTIFIED_ASPECTS.iter().enumerate() {
            let rect = layout.rects()[first_row.items.start + offset];
            let ratio = rect.width() / rect.height();
            assert!(
                (ratio - aspect).abs() < 0.001,
                "layout ratio {ratio} != {aspect} at column {offset}"
            );
        }

        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = SyntheticRenderer::new(&device, format, 8);
        renderer.set_layout(&queue, LayoutMode::Grid, 8);
        let assets = (0..8)
            .map(|index| SceneAsset {
                grid_rect: None,
                asset_key: (index + 1) as u128,
                media_key: (index + 1) as u128,
                layout_index: index,
                resident: true,
                aspect_ratio: JUSTIFIED_ASPECTS[index % 4] as f32,
                color_seed: (index + 1) as u32,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: false,
                active: index == 0,
            })
            .collect::<Vec<_>>();
        renderer.set_scene(&queue, &assets);
        renderer.set_grid_layout(&queue, layout.clone());
        for (index, asset) in assets.iter().enumerate() {
            renderer
                .queue_preview(
                    asset.asset_key,
                    BROWSE_PREVIEW_LOD,
                    8,
                    8,
                    solid_rgba(8, JUSTIFIED_COLORS[index % 4]),
                )
                .expect("queue justified tile preview");
        }
        for _ in 0..8 {
            renderer.process_preview_uploads(&queue);
            if renderer.stats().textured_assets >= 8 {
                break;
            }
        }
        assert_eq!(
            renderer.stats().textured_assets,
            8,
            "justified-row previews must all reach the atlas before readback"
        );

        let physical_width = JUSTIFIED_GRID_WIDTH as u32;
        let physical_height = JUSTIFIED_VIEWPORT_HEIGHT as u32;
        let mut camera = Camera::default();
        camera.resize(
            Vec2::new(JUSTIFIED_GRID_WIDTH as f32, JUSTIFIED_VIEWPORT_HEIGHT),
            1.0,
        );
        camera.world_center = DVec2::new(
            JUSTIFIED_GRID_WIDTH * 0.5,
            f64::from(JUSTIFIED_VIEWPORT_HEIGHT) * 0.5,
        );
        renderer.update_camera(
            &queue,
            CameraUniform::from_camera(
                camera,
                [0.0, 0.0],
                [physical_width as f32, physical_height as f32],
            ),
        );

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("justified row readback target"),
            size: wgpu::Extent3d {
                width: physical_width,
                height: physical_height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let bytes_per_row = physical_width
            .saturating_mul(4)
            .div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("justified row readback buffer"),
            size: u64::from(bytes_per_row.saturating_mul(physical_height)),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("justified row encode"),
        });
        renderer.encode(
            &mut encoder,
            &target.create_view(&wgpu::TextureViewDescriptor::default()),
            wgpu::Color {
                r: 0.2,
                g: 0.0,
                b: 0.8,
                a: 1.0,
            },
            [0, 0, physical_width, physical_height],
            false,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(physical_height),
                },
            },
            wgpu::Extent3d {
                width: physical_width,
                height: physical_height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| ());
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(5)),
            })
            .expect("wait for justified-row readback");
        let data = slice.get_mapped_range();
        let sample = |x: u32, y: u32| -> [u8; 4] {
            let x = usize::try_from(x.min(physical_width.saturating_sub(1))).unwrap_or(0);
            let y = usize::try_from(y.min(physical_height.saturating_sub(1))).unwrap_or(0);
            let row = y * bytes_per_row as usize;
            let column = x * 4;
            [
                data[row + column],
                data[row + column + 1],
                data[row + column + 2],
                data[row + column + 3],
            ]
        };

        let row_mid_y = clamp_px(
            f64::midpoint(
                layout.rects()[first_row.items.start].min_y,
                layout.rects()[first_row.items.start].max_y,
            ),
            physical_height,
        );
        let mut previous_interior = 0_u32;
        for (offset, aspect) in JUSTIFIED_ASPECTS.iter().enumerate() {
            let rect = layout.rects()[first_row.items.start + offset];
            for frac_x in [0.25, 0.5, 0.75] {
                for frac_y in [0.25, 0.5, 0.75] {
                    let x = clamp_px(rect.width().mul_add(frac_x, rect.min_x), physical_width);
                    let y = clamp_px(rect.height().mul_add(frac_y, rect.min_y), physical_height);
                    let pixel = sample(x, y);
                    assert_eq!(
                        classified_justified_tile(pixel),
                        Some(offset),
                        "interior ({frac_x},{frac_y}) of aspect {aspect} = {pixel:?}"
                    );
                }
            }
            if offset > 0 {
                let previous = layout.rects()[first_row.items.start + offset - 1];
                let gap = sample(
                    clamp_px(f64::midpoint(previous.max_x, rect.min_x), physical_width),
                    row_mid_y,
                );
                assert!(
                    classified_justified_tile(gap).is_none(),
                    "gap before aspect {aspect} should stay clear, got {gap:?}"
                );
            }
            let start = clamp_px(rect.min_x + 2.0, physical_width);
            let end = clamp_px(rect.max_x - 2.0, physical_width);
            let mut interior_width = 0_u32;
            for x in start..end {
                if classified_justified_tile(sample(x, row_mid_y)) == Some(offset) {
                    interior_width += 1;
                }
            }
            assert!(
                interior_width > previous_interior + 4,
                "aspect {aspect} interior width {interior_width} should exceed previous {previous_interior}"
            );
            previous_interior = interior_width;
        }
        let last = layout.rects()[first_row.items.end - 1];
        let near_right = sample(
            clamp_px(last.width().mul_add(0.8, last.min_x), physical_width),
            row_mid_y,
        );
        assert_eq!(
            classified_justified_tile(near_right),
            Some(3),
            "justified panorama should occupy the right-hand column, got {near_right:?}"
        );
        let past_row = sample(clamp_px(last.max_x + 4.0, physical_width), row_mid_y);
        assert!(
            classified_justified_tile(past_row).is_none(),
            "pixels past the justified row must stay clear, got {past_row:?}"
        );
    }

    #[test]
    fn dominant_color_averages_a_solid_preview() {
        let rgba = vec![40_u8, 80, 160, 255, 40, 80, 160, 255];
        let color = dominant_color_from_rgba(&rgba, 2, 1);
        assert!(color.is_some());
        let Some(color) = color else {
            return;
        };
        assert!((color[0] - 40.0 / 255.0).abs() < 1.0e-5);
        assert!((color[1] - 80.0 / 255.0).abs() < 1.0e-5);
        assert!((color[2] - 160.0 / 255.0).abs() < 1.0e-5);
        assert!((color[3] - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn box_downsample_averages_each_2x2_block() {
        let rgba = [
            255_u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let (mip, width, height) = box_downsample_rgba(&rgba, 2, 2);
        assert_eq!((width, height), (1, 1));
        assert_eq!(mip, vec![127, 127, 127, 255]);
    }

    #[test]
    fn scene_placeholder_uses_decoded_color_instead_of_the_seed() {
        let asset = SceneAsset {
            grid_rect: Some([0.0, 0.0, 80.0, 60.0]),
            asset_key: 7,
            media_key: 7,
            layout_index: 0,
            resident: true,
            aspect_ratio: 4.0 / 3.0,
            color_seed: 1,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            canvas_rotation_degrees: 0.0,
            canvas_rect: None,
            selected: false,
            active: true,
        };
        let seed = seeded_color(1);
        let placeholder = [0.2, 0.4, 0.8, 1.0];
        let mut colors = HashMap::new();
        colors.insert(7, placeholder);
        let seeded = generate_scene_instances(
            SceneView::new(LayoutMode::Grid),
            &[asset],
            &HashMap::new(),
            0.0,
            CompareDetail::default(),
            None,
            &HashMap::new(),
        );
        let painted = generate_scene_instances(
            SceneView::new(LayoutMode::Grid),
            &[asset],
            &HashMap::new(),
            0.0,
            CompareDetail::default(),
            None,
            &colors,
        );
        for (channel, (got, want)) in seeded[0].color.iter().zip(seed).enumerate() {
            assert!(
                (got - want).abs() < 1.0e-6,
                "seeded channel {channel} {got} != {want}"
            );
        }
        for (channel, (got, want)) in painted[0].color.iter().zip(placeholder).enumerate() {
            assert!(
                (got - want).abs() < 1.0e-6,
                "placeholder channel {channel} {got} != {want}"
            );
        }
    }

    #[test]
    #[allow(
        clippy::panic,
        clippy::unnecessary_fold,
        reason = "a live wgpu device counts instance uploads, and every staged rect must be visited"
    )]
    fn staging_a_canvas_window_publishes_one_instance_upload() {
        let Some((device, queue)) = request_test_gpu() else {
            panic!("Metal/wgpu adapter required to count canvas instance uploads");
        };
        let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1_024);
        renderer.set_layout(&queue, LayoutMode::Canvas, 1_024);
        let assets = (0..1_024)
            .map(|index| SceneAsset {
                grid_rect: None,
                asset_key: u128::try_from(index).unwrap_or(0),
                media_key: u128::try_from(index).unwrap_or(0),
                layout_index: index,
                resident: true,
                aspect_ratio: 4.0 / 3.0,
                color_seed: u32::try_from(index).unwrap_or(0),
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: Some([f64::from(u32::try_from(index).unwrap_or(0)), 0.0, 10.0, 10.0]),
                selected: false,
                active: index == 0,
            })
            .collect::<Vec<_>>();
        renderer.set_scene(&queue, &assets);
        assert_eq!(renderer.stats().instance_count, 1_024);
        let one_upload = u64::try_from(std::mem::size_of::<RenderInstance>())
            .unwrap_or(0)
            .saturating_mul(1_024);

        let before = renderer.stats().upload_bytes;
        let changed = (0..1_024).fold(false, |changed, index| {
            renderer.stage_asset_canvas_rect(
                u128::try_from(index).unwrap_or(0),
                [f64::from(u32::try_from(index).unwrap_or(0)) + 3.0, 4.0, 12.0, 8.0],
            ) || changed
        });
        assert!(changed);
        assert_eq!(renderer.stats().upload_bytes, before);
        renderer.rebuild_canvas_presentation(&queue);
        assert_eq!(renderer.stats().upload_bytes - before, one_upload);
        let Some(moved) = renderer.asset_rect(7) else {
            panic!("staged canvas rect");
        };
        assert!((moved[0] - 10.0).abs() < 1.0e-4);
        assert!((moved[1] - 4.0).abs() < 1.0e-4);

        let before_one = renderer.stats().upload_bytes;
        assert!(renderer.update_asset_canvas_rect(&queue, 7, [9.0, 9.0, 12.0, 8.0]));
        assert_eq!(renderer.stats().upload_bytes - before_one, one_upload);
        let before_same = renderer.stats().upload_bytes;
        assert!(renderer.update_asset_canvas_rect(&queue, 7, [9.0, 9.0, 12.0, 8.0]));
        assert_eq!(renderer.stats().upload_bytes, before_same);
    }
}

#[cfg(test)]
#[path = "scene-media-bench.rs"]
mod scene_media_bench;

#[cfg(test)]
#[path = "scene-media-tests.rs"]
mod scene_media_tests;

#[cfg(test)]
#[path = "overview-marks-bench.rs"]
mod overview_marks_bench;
#[cfg(test)]
#[path = "precise-world-tests.rs"]
mod precise_world_tests;

#[cfg(test)]
#[path = "precise-world-bench.rs"]
mod precise_world_bench;

#[cfg(test)]
#[path = "selection-bench.rs"]
mod selection_bench;

#[cfg(test)]
#[path = "gesture-preview-bench.rs"]
mod gesture_preview_bench;
