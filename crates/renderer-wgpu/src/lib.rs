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
use std::ops::Range;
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
pub const ECO_ATLAS_MAX_PAGES: u32 = 3;
pub const INITIAL_INSTANCE_CAPACITY: u32 = 1_024;
pub const ECO_INITIAL_INSTANCE_CAPACITY: u32 = 512;
const MAX_UPLOAD_BYTES_PER_FRAME: u64 = 8 * 1_024 * 1_024;
const MAX_UPLOADS_PER_FRAME: u32 = 2;
const ECO_MAX_UPLOAD_BYTES_PER_FRAME: u64 = 4 * 1_024 * 1_024;
const ECO_MAX_UPLOADS_PER_FRAME: u32 = 1;
const DIRTY_RANGE_MAX_GAP: usize = 16;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RendererConfig {
    pub initial_instance_capacity: u32,
    pub max_instance_capacity: u32,
    pub atlas_max_pages: u32,
    pub max_upload_bytes_per_frame: u64,
    pub max_uploads_per_frame: u32,
}

impl RendererConfig {
    #[must_use]
    pub const fn standard(max_instance_capacity: u32) -> Self {
        let max_capacity = if max_instance_capacity == 0 {
            1
        } else {
            max_instance_capacity
        };
        let initial = if max_capacity < INITIAL_INSTANCE_CAPACITY {
            max_capacity
        } else {
            INITIAL_INSTANCE_CAPACITY
        };
        Self {
            initial_instance_capacity: initial,
            max_instance_capacity: max_capacity,
            atlas_max_pages: ATLAS_MAX_PAGES,
            max_upload_bytes_per_frame: MAX_UPLOAD_BYTES_PER_FRAME,
            max_uploads_per_frame: MAX_UPLOADS_PER_FRAME,
        }
    }

    #[must_use]
    pub const fn eco(max_instance_capacity: u32) -> Self {
        let max_capacity = if max_instance_capacity == 0 {
            1
        } else {
            max_instance_capacity
        };
        let initial = if max_capacity < ECO_INITIAL_INSTANCE_CAPACITY {
            max_capacity
        } else {
            ECO_INITIAL_INSTANCE_CAPACITY
        };
        Self {
            initial_instance_capacity: initial,
            max_instance_capacity: max_capacity,
            atlas_max_pages: ECO_ATLAS_MAX_PAGES,
            max_upload_bytes_per_frame: ECO_MAX_UPLOAD_BYTES_PER_FRAME,
            max_uploads_per_frame: ECO_MAX_UPLOADS_PER_FRAME,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReadyPreviewUpload {
    allocation: AtlasAllocation,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    byte_len: u64,
}

#[derive(Debug, Default)]
struct DrainFrameOutcome {
    uploads: Vec<ReadyPreviewUpload>,
    dirty_assets: Vec<u128>,
}

#[derive(Debug)]
struct PreviewAtlasCache {
    allocator: DynamicAtlasAllocator,
    allocations: HashMap<PreviewKey, AtlasAllocation>,
    last_used: HashMap<PreviewKey, u64>,
    lru_clock: u64,
    pending_uploads: VecDeque<PreviewUpload>,
    upload_budget: UploadBudget,
    visible_assets: HashSet<u128>,
    overscan_assets: HashSet<u128>,
    reveal_started: HashMap<u128, f32>,
}

impl PreviewAtlasCache {
    fn new(
        page_size: [u32; 2],
        padding: u32,
        alignment: u32,
        max_pages: u32,
        max_upload_bytes_per_frame: u64,
        max_uploads_per_frame: u32,
    ) -> Self {
        Self {
            allocator: DynamicAtlasAllocator::with_alignment(page_size, padding, alignment, max_pages),
            allocations: HashMap::new(),
            last_used: HashMap::new(),
            lru_clock: 0,
            pending_uploads: VecDeque::new(),
            upload_budget: UploadBudget::new(max_upload_bytes_per_frame, max_uploads_per_frame),
            visible_assets: HashSet::new(),
            overscan_assets: HashSet::new(),
            reveal_started: HashMap::new(),
        }
    }

    const fn next_tick(&mut self) -> u64 {
        self.lru_clock = self.lru_clock.saturating_add(1);
        self.lru_clock
    }

    fn touch(&mut self, key: PreviewKey) {
        let tick = self.next_tick();
        self.last_used.insert(key, tick);
    }

    fn eviction_tier(&self, asset_key: u128, target_asset_key: u128) -> u8 {
        if asset_key == target_asset_key {
            3
        } else if self.visible_assets.contains(&asset_key) {
            2
        } else {
            u8::from(self.overscan_assets.contains(&asset_key))
        }
    }

    fn update_visibility(&mut self, visible: &[u128], overscan: &[u128]) {
        self.visible_assets.clear();
        self.visible_assets.extend(visible.iter().copied());
        self.overscan_assets.clear();
        self.overscan_assets.extend(overscan.iter().copied());
        let visible_keys = self
            .allocations
            .keys()
            .copied()
            .filter(|key| self.visible_assets.contains(&key.asset_key))
            .collect::<Vec<_>>();
        for key in visible_keys {
            self.touch(key);
        }
    }

    fn queue_preview(
        &mut self,
        asset_key: u128,
        lod: u16,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<(), String> {
        if lod == 0 {
            return Err("preview LOD must be greater than zero".to_owned());
        }
        if width == 0 || height == 0 {
            return Err("preview dimensions must be greater than zero".to_owned());
        }
        let max_entry = self.allocator.max_entry_size();
        if width > max_entry[0] || height > max_entry[1] {
            return Err(format!(
                "preview {width}x{height} exceeds atlas entry limit {}x{}",
                max_entry[0], max_entry[1]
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
        Ok(())
    }

    fn retain_scene(&mut self, active_keys: &HashSet<u128>, detail_keys: &HashSet<u128>) {
        self.pending_uploads.retain(|upload| {
            active_keys.contains(&upload.key.asset_key)
                && (upload.key.lod <= BROWSE_PREVIEW_LOD || detail_keys.contains(&upload.key.asset_key))
        });
        let evicted = self
            .allocations
            .keys()
            .copied()
            .filter(|key| {
                !active_keys.contains(&key.asset_key)
                    || (key.lod > BROWSE_PREVIEW_LOD && !detail_keys.contains(&key.asset_key))
            })
            .collect::<Vec<_>>();
        let mut ignored_dirty = Vec::new();
        for key in evicted {
            self.evict_key(key, &mut ignored_dirty);
        }
    }

    fn evict_key(&mut self, key: PreviewKey, dirty_assets: &mut Vec<u128>) {
        if let Some(allocation) = self.allocations.remove(&key) {
            self.last_used.remove(&key);
            self.allocator.deallocate(allocation);
            if !self.allocations.values().any(|slot| slot.page == allocation.page) {
                self.allocator.reset_page(allocation.page);
            }
            if !self
                .allocations
                .keys()
                .any(|other| other.asset_key == key.asset_key)
            {
                self.reveal_started.remove(&key.asset_key);
            }
            dirty_assets.push(key.asset_key);
        }
    }

    fn evict_coldest_page(&mut self, target_key: PreviewKey, dirty_assets: &mut Vec<u128>) -> bool {
        let mut page_stats: HashMap<u32, (usize, usize, usize, u64)> = HashMap::new();
        for (&key, &allocation) in &self.allocations {
            let entry = page_stats.entry(allocation.page).or_insert((0, 0, 0, 0));
            let tier = self.eviction_tier(key.asset_key, target_key.asset_key);
            match tier {
                3 => entry.0 = entry.0.saturating_add(1),
                2 => entry.1 = entry.1.saturating_add(1),
                1 => entry.2 = entry.2.saturating_add(1),
                _ => {}
            }
            let used = self.last_used.get(&key).copied().unwrap_or(0);
            entry.3 = entry.3.max(used);
        }
        let Some((coldest_page, _)) = page_stats.into_iter().min_by_key(|&(page, stats)| (stats, page))
        else {
            return false;
        };
        let keys_on_page = self
            .allocations
            .iter()
            .filter_map(|(&key, &allocation)| (allocation.page == coldest_page).then_some(key))
            .collect::<Vec<_>>();
        for key in keys_on_page {
            self.allocations.remove(&key);
            self.last_used.remove(&key);
            if !self
                .allocations
                .keys()
                .any(|other| other.asset_key == key.asset_key)
            {
                self.reveal_started.remove(&key.asset_key);
            }
            dirty_assets.push(key.asset_key);
        }
        self.allocator.reset_page(coldest_page);
        true
    }

    fn allocate_with_eviction(
        &mut self,
        size: [u32; 2],
        target_key: PreviewKey,
        dirty_assets: &mut Vec<u128>,
    ) -> Option<AtlasAllocation> {
        if let Some(allocation) = self.allocator.allocate(size) {
            return Some(allocation);
        }

        // First try evicting the coldest single tile whose slot already fits.
        let single_candidate = self
            .allocations
            .iter()
            .filter(|(key, slot)| **key != target_key && slot.width >= size[0] && slot.height >= size[1])
            .min_by_key(|(key, _)| {
                (
                    self.eviction_tier(key.asset_key, target_key.asset_key),
                    self.last_used.get(*key).copied().unwrap_or(0),
                    key.asset_key,
                    key.lod,
                )
            })
            .map(|(&key, _)| key);
        if let Some(victim) = single_candidate {
            self.evict_key(victim, dirty_assets);
            if let Some(allocation) = self.allocator.allocate(size) {
                return Some(allocation);
            }
        }

        // When no single slot is large enough (for example promoting a browse tile to a larger Focus
        // LOD), reclaim the coldest page so contiguous space is available.
        if self.evict_coldest_page(target_key, dirty_assets) {
            return self.allocator.allocate(size);
        }
        None
    }

    fn drain_frame(&mut self, now_seconds: f32) -> DrainFrameOutcome {
        self.upload_budget.begin_frame();
        let mut outcome = DrainFrameOutcome::default();
        while let Some(front) = self.pending_uploads.front() {
            let byte_len = u64::try_from(front.rgba.len()).unwrap_or(u64::MAX);
            if !self.upload_budget.try_reserve(byte_len) {
                break;
            }
            let Some(upload) = self.pending_uploads.pop_front() else {
                break;
            };
            let allocation = match self.allocations.get(&upload.key).copied() {
                Some(existing) if existing.width == upload.width && existing.height == upload.height => {
                    self.touch(upload.key);
                    existing
                }
                existing => {
                    if existing.is_some() {
                        self.evict_key(upload.key, &mut outcome.dirty_assets);
                    }
                    let Some(created) = self.allocate_with_eviction(
                        [upload.width, upload.height],
                        upload.key,
                        &mut outcome.dirty_assets,
                    ) else {
                        continue;
                    };
                    if preview_starts_reveal(&self.allocations, upload.key.asset_key) {
                        self.reveal_started.insert(upload.key.asset_key, now_seconds);
                    }
                    self.allocations.insert(upload.key, created);
                    self.touch(upload.key);
                    outcome.dirty_assets.push(upload.key.asset_key);
                    created
                }
            };
            outcome.uploads.push(ReadyPreviewUpload {
                allocation,
                width: upload.width,
                height: upload.height,
                rgba: upload.rgba,
                byte_len,
            });
        }
        outcome
    }

    fn is_revealing(&self, now_seconds: f32) -> bool {
        self.reveal_started.values().any(|started| {
            preview_reveal_progress(now_seconds - started, PREVIEW_REVEAL_RATE) < 1.0 - PREVIEW_REVEAL_SETTLED
        })
    }

    fn prune_settled_reveals(&mut self, now_seconds: f32) {
        self.reveal_started.retain(|_, started| {
            preview_reveal_progress(now_seconds - *started, PREVIEW_REVEAL_RATE)
                < 1.0 - PREVIEW_REVEAL_SETTLED
        });
    }

    fn textured_asset_count(&self) -> u32 {
        let unique_assets = self
            .allocations
            .keys()
            .map(|key| key.asset_key)
            .collect::<HashSet<_>>()
            .len();
        u32::try_from(unique_assets).unwrap_or(u32::MAX)
    }

    fn page_count(&self) -> u32 {
        self.allocator.page_count()
    }

    const fn budget_snapshot(&self) -> UploadBudgetSnapshot {
        self.upload_budget.snapshot()
    }

    const fn allocations(&self) -> &HashMap<PreviewKey, AtlasAllocation> {
        &self.allocations
    }

    const fn reveal_started(&self) -> &HashMap<u128, f32> {
        &self.reveal_started
    }
}

pub struct SyntheticRenderer {
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    atlas_texture: wgpu::Texture,
    atlas_bind_group: wgpu::BindGroup,
    atlas_cache: PreviewAtlasCache,
    instance_buffer: wgpu::Buffer,
    instances: Vec<RenderInstance>,
    instance_asset_indices: Vec<usize>,
    asset_index_by_key: HashMap<u128, usize>,
    buffer_capacity: u32,
    max_capacity: u32,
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
    pub fn new(device: &wgpu::Device, surface_format: wgpu::TextureFormat, capacity: u32) -> Self {
        Self::with_config(device, surface_format, RendererConfig::standard(capacity))
    }

    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "GPU resources are constructed together so their layouts and ownership remain visibly consistent"
    )]
    pub fn with_config(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        config: RendererConfig,
    ) -> Self {
        let max_capacity = config.max_instance_capacity.max(1);
        let initial_capacity = config.initial_instance_capacity.clamp(1, max_capacity);
        let atlas_max_pages = config.atlas_max_pages.max(1);
        let instances = generate_instances(LayoutMode::Grid, initial_capacity);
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
                depth_or_array_layers: atlas_max_pages,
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
        let mip_generator = mipmaps::MipGenerator::new(device, &atlas_texture, atlas_max_pages);
        let atlas_view = atlas_texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Atlas preview texture array view"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_array_layer: 0,
            array_layer_count: Some(atlas_max_pages),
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
        let initial_upload_bytes = instances.len() as u64 * mem::size_of::<RenderInstance>() as u64;

        Self {
            device: device.clone(),
            pipeline,
            camera_buffer,
            camera_bind_group,
            atlas_texture,
            atlas_bind_group,
            atlas_cache: PreviewAtlasCache::new(
                ATLAS_PAGE_SIZE,
                ATLAS_PADDING,
                ATLAS_BLOCK_ALIGNMENT,
                atlas_max_pages,
                config.max_upload_bytes_per_frame,
                config.max_uploads_per_frame,
            ),
            instance_buffer,
            instances,
            instance_asset_indices: Vec::new(),
            asset_index_by_key: HashMap::new(),
            buffer_capacity: initial_capacity,
            max_capacity,
            layout_mode: LayoutMode::Grid,
            scene_assets: Vec::new(),
            scene_nodes: Vec::new(),
            scene_node_asset_indices: Vec::new(),
            spatial_hash: SpatialHash::new(256.0),
            visible_indices: Vec::with_capacity(512),
            overscan_indices: Vec::with_capacity(1_024),
            frame_latency: FrameLatencyWindow::default(),
            stats: RenderStats {
                instance_count: initial_capacity,
                upload_bytes: initial_upload_bytes,
                ..RenderStats::default()
            },
            clock_origin: Instant::now(),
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
        self.hover.is_animating(now) || self.atlas_cache.is_revealing(now)
    }

    pub fn set_layout(&mut self, queue: &wgpu::Queue, layout_mode: LayoutMode, instance_count: u32) {
        let instance_count = instance_count.clamp(1, self.max_capacity);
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
            .take(self.max_capacity as usize)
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
        self.atlas_cache.retain_scene(&active_keys, &detail_keys);

        self.scene_assets.clear();
        self.scene_assets
            .extend(assets.iter().copied().take(self.max_capacity as usize));
        self.asset_index_by_key.clear();
        self.asset_index_by_key.reserve(self.scene_assets.len());
        for (index, asset) in self.scene_assets.iter().enumerate() {
            self.asset_index_by_key.insert(asset.asset_key, index);
        }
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
        let Some(&asset_index) = self.asset_index_by_key.get(&asset_key) else {
            return false;
        };
        let Some(asset) = self.scene_assets.get_mut(asset_index) else {
            return false;
        };
        if !asset.crop_editing {
            return false;
        }

        if asset.crop_rect == crop_rect {
            return true;
        }

        asset.crop_rect = crop_rect;
        self.update_instances_for_assets(queue, &[asset_key]);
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
        let Some(&asset_index) = self.asset_index_by_key.get(&asset_key) else {
            return false;
        };
        let Some(asset) = self.scene_assets.get_mut(asset_index) else {
            return false;
        };
        asset.canvas_rect = Some(canvas_rect);
        self.update_instances_for_assets(queue, &[asset_key]);
        self.rebuild_spatial_index();
        true
    }

    /// Queues an RGBA8 preview upload for a resident asset.
    ///
    /// # Errors
    ///
    /// Returns `Ok(false)` when the asset left the resident scene before the upload reached the
    /// renderer. Returns an error when the LOD or dimensions are zero, the preview exceeds the
    /// padded atlas entry limit, or the byte length does not match the declared dimensions.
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
        self.atlas_cache
            .queue_preview(asset_key, lod, width, height, rgba)?;
        Ok(true)
    }

    pub fn process_preview_uploads(&mut self, queue: &wgpu::Queue) {
        let now = self.clock_seconds();
        let outcome = self.atlas_cache.drain_frame(now);
        for upload in outcome.uploads {
            // Write the whole aligned block, padding filled with repeated edge
            // pixels, so every mip level of this preview is self-contained.
            let block = upload
                .allocation
                .padded_block(ATLAS_PADDING, ATLAS_BLOCK_ALIGNMENT);
            let pixels = edge_extended_block(
                &upload.rgba,
                [upload.width, upload.height],
                [block[2], block[3]],
                [upload.allocation.x - block[0], upload.allocation.y - block[1]],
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
                        z: upload.allocation.page,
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
                page: upload.allocation.page,
                block,
            });
            self.stats.upload_bytes = self.stats.upload_bytes.saturating_add(upload.byte_len);
        }

        let budget = self.atlas_cache.budget_snapshot();
        self.stats.atlas_pages = self.atlas_cache.page_count();
        self.stats.deferred_uploads = budget.deferred_uploads;
        if !outcome.dirty_assets.is_empty() {
            self.update_textured_asset_count();
            self.update_instances_for_assets(queue, &outcome.dirty_assets);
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
        self.atlas_cache.prune_settled_reveals(now);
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
        let visible_asset_keys = self
            .visible_indices
            .iter()
            .filter_map(|&node_index| {
                let asset_index = *self.scene_node_asset_indices.get(node_index)?;
                self.scene_assets.get(asset_index).map(|asset| asset.asset_key)
            })
            .collect::<Vec<_>>();
        let overscan_asset_keys = self
            .overscan_indices
            .iter()
            .filter_map(|&node_index| {
                let asset_index = *self.scene_node_asset_indices.get(node_index)?;
                self.scene_assets.get(asset_index).map(|asset| asset.asset_key)
            })
            .collect::<Vec<_>>();
        self.atlas_cache
            .update_visibility(&visible_asset_keys, &overscan_asset_keys);
        SceneVisibility {
            visible_asset_keys,
            overscan_asset_keys,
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
        self.stats.textured_assets = self.atlas_cache.textured_asset_count();
    }

    fn ensure_instance_buffer_capacity(&mut self, required: u32) -> bool {
        let required = required.clamp(1, self.max_capacity);
        if required <= self.buffer_capacity {
            return false;
        }
        let next_capacity = next_instance_buffer_capacity(self.buffer_capacity, required, self.max_capacity);
        let byte_size = u64::from(next_capacity) * mem::size_of::<RenderInstance>() as u64;
        self.instance_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Atlas viewport instances"),
            size: byte_size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.buffer_capacity = next_capacity;
        true
    }

    fn upload_instance_range(&mut self, queue: &wgpu::Queue, range: Range<usize>) {
        if range.is_empty() || range.end > self.instances.len() {
            return;
        }
        let stride = mem::size_of::<RenderInstance>() as u64;
        let slice = &self.instances[range.clone()];
        let offset = range.start as u64 * stride;
        queue.write_buffer(&self.instance_buffer, offset, bytemuck::cast_slice(slice));
        self.stats.upload_bytes = self
            .stats
            .upload_bytes
            .saturating_add(slice.len() as u64 * stride);
    }

    fn upload_instance_ranges(&mut self, queue: &wgpu::Queue, ranges: &[Range<usize>]) {
        for range in ranges {
            self.upload_instance_range(queue, range.clone());
        }
    }

    fn update_instances_for_assets(&mut self, queue: &wgpu::Queue, asset_keys: &[u128]) {
        if self.scene_assets.is_empty() || asset_keys.is_empty() {
            return;
        }
        let compare_count = if self.layout_mode == LayoutMode::Compare {
            self.instances.len()
        } else {
            0
        };
        let mut dirty_indices = Vec::with_capacity(asset_keys.len());
        for &asset_key in asset_keys {
            let Some(&instance_index_u32) = self.instance_index_by_asset.get(&asset_key) else {
                continue;
            };
            let instance_index = instance_index_u32 as usize;
            let Some(&asset_index) = self.instance_asset_indices.get(instance_index) else {
                continue;
            };
            let Some(asset) = self.scene_assets.get(asset_index) else {
                continue;
            };
            let layout_index = if self.layout_mode == LayoutMode::Compare {
                instance_index
            } else {
                asset.layout_index
            };
            let updated = build_scene_instance(
                self.layout_mode,
                asset,
                layout_index,
                compare_count,
                self.atlas_cache.allocations(),
                self.atlas_cache.reveal_started(),
            );
            if bytemuck::bytes_of(&self.instances[instance_index]) != bytemuck::bytes_of(&updated) {
                self.instances[instance_index] = updated;
                dirty_indices.push(instance_index);
            }
        }
        if dirty_indices.is_empty() {
            return;
        }
        let ranges = coalesce_dirty_ranges(&mut dirty_indices, DIRTY_RANGE_MAX_GAP);
        self.upload_instance_ranges(queue, &ranges);
    }

    fn rebuild_instances(&mut self, queue: &wgpu::Queue, fallback_instance_count: u32) {
        self.instance_index_by_asset.clear();
        self.instance_asset_indices.clear();
        let next_instances = if self.scene_assets.is_empty() {
            generate_instances(
                self.layout_mode,
                fallback_instance_count.clamp(1, self.max_capacity),
            )
        } else {
            let (instances, entries) = generate_scene_instances_with_entries(
                self.layout_mode,
                &self.scene_assets,
                self.atlas_cache.allocations(),
                self.atlas_cache.reveal_started(),
            );
            self.instance_asset_indices.reserve(entries.len());
            for (instance_index, (asset_key, asset_index)) in entries.into_iter().enumerate() {
                self.instance_index_by_asset
                    .insert(asset_key, u32::try_from(instance_index).unwrap_or(u32::MAX));
                self.instance_asset_indices.push(asset_index);
            }
            instances
        };

        let required = u32::try_from(next_instances.len()).unwrap_or(self.max_capacity);
        let reallocated = self.ensure_instance_buffer_capacity(required.max(1));
        if !reallocated && next_instances.len() == self.instances.len() {
            let ranges = diff_instance_ranges(&self.instances, &next_instances, DIRTY_RANGE_MAX_GAP);
            self.instances = next_instances;
            self.upload_instance_ranges(queue, &ranges);
        } else {
            self.instances = next_instances;
            if !self.instances.is_empty() {
                let len = self.instances.len();
                self.upload_instance_range(queue, 0..len);
            }
        }
        self.stats.instance_count = u32::try_from(self.instances.len()).unwrap_or(self.max_capacity);
    }
}

const fn next_instance_buffer_capacity(current: u32, required: u32, max_capacity: u32) -> u32 {
    let max_capacity = if max_capacity == 0 { 1 } else { max_capacity };
    let required = if required == 0 {
        1
    } else if required > max_capacity {
        max_capacity
    } else {
        required
    };
    let mut capacity = if current == 0 { 1 } else { current };
    while capacity < required {
        let doubled = capacity.saturating_mul(2);
        if doubled >= max_capacity || doubled <= capacity {
            return max_capacity;
        }
        capacity = doubled;
    }
    if capacity > max_capacity {
        max_capacity
    } else {
        capacity
    }
}

fn coalesce_dirty_ranges(indices: &mut Vec<usize>, max_gap: usize) -> Vec<Range<usize>> {
    if indices.is_empty() {
        return Vec::new();
    }
    indices.sort_unstable();
    indices.dedup();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for &index in indices.iter() {
        if let Some(last) = ranges.last_mut()
            && index <= last.end.saturating_add(max_gap)
        {
            last.end = index.saturating_add(1);
            continue;
        }
        ranges.push(index..index.saturating_add(1));
    }
    ranges
}

fn diff_instance_ranges(
    previous: &[RenderInstance],
    next: &[RenderInstance],
    max_gap: usize,
) -> Vec<Range<usize>> {
    debug_assert_eq!(previous.len(), next.len());
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (index, (old_instance, new_instance)) in previous.iter().zip(next.iter()).enumerate() {
        if bytemuck::bytes_of(old_instance) == bytemuck::bytes_of(new_instance) {
            continue;
        }
        if let Some(last) = ranges.last_mut()
            && index <= last.end.saturating_add(max_gap)
        {
            last.end = index.saturating_add(1);
            continue;
        }
        ranges.push(index..index.saturating_add(1));
    }
    ranges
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
    generate_scene_instances_with_entries(layout_mode, assets, allocations, reveal_started).0
}

fn build_scene_instance(
    layout_mode: LayoutMode,
    asset: &SceneAsset,
    layout_index: usize,
    compare_count: usize,
    allocations: &HashMap<PreviewKey, AtlasAllocation>,
    reveal_started: &HashMap<u128, f32>,
) -> RenderInstance {
    let oriented_aspect = oriented_aspect_ratio(asset.aspect_ratio, asset.quarter_turns);
    let rect = scene_rect_for_asset(layout_mode, asset, layout_index, compare_count);
    let allocation = allocation_for_asset(allocations, asset.asset_key, desired_preview_lod(layout_mode));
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
    instance
}

/// Scene instances and, at the same index, the `(asset_key, asset_index)` each one draws.
fn generate_scene_instances_with_entries(
    layout_mode: LayoutMode,
    assets: &[SceneAsset],
    allocations: &HashMap<PreviewKey, AtlasAllocation>,
    reveal_started: &HashMap<u128, f32>,
) -> (Vec<RenderInstance>, Vec<(u128, usize)>) {
    let compare_count = assets
        .iter()
        .filter(|asset| asset.selected)
        .take(COMPARE_MAX_ITEMS)
        .count();
    let mut compare_index = 0;
    assets
        .iter()
        .enumerate()
        .filter_map(|(asset_index, asset)| {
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
            let instance = build_scene_instance(
                layout_mode,
                asset,
                layout_index,
                compare_count,
                allocations,
                reveal_started,
            );
            Some((instance, (asset.asset_key, asset_index)))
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

    #[test]
    fn oversized_preview_above_frame_budget_does_not_deadlock_pending_uploads() -> Result<(), String> {
        let mut cache = super::PreviewAtlasCache::new(
            super::ATLAS_PAGE_SIZE,
            super::ATLAS_PADDING,
            super::ATLAS_BLOCK_ALIGNMENT,
            super::ATLAS_MAX_PAGES,
            super::MAX_UPLOAD_BYTES_PER_FRAME,
            super::MAX_UPLOADS_PER_FRAME,
        );
        // 1600x1600 RGBA8 is 10.24 MB, above the 8 MiB per-frame budget, while still fitting a padded atlas page.
        let large_rgba = vec![200_u8; 1_600 * 1_600 * 4];
        assert!(large_rgba.len() as u64 > super::MAX_UPLOAD_BYTES_PER_FRAME);
        cache.queue_preview(1, super::FOCUS_PREVIEW_LOD, 1_600, 1_600, large_rgba)?;
        cache.queue_preview(2, super::BROWSE_PREVIEW_LOD, 160, 120, vec![64_u8; 160 * 120 * 4])?;

        let frame_one = cache.drain_frame(0.0);
        assert_eq!(frame_one.uploads.len(), 1);
        assert!(cache.allocations().contains_key(&PreviewKey {
            asset_key: 1,
            lod: super::FOCUS_PREVIEW_LOD,
        }));
        assert_eq!(cache.budget_snapshot().deferred_uploads, 1);

        let frame_two = cache.drain_frame(0.016);
        assert_eq!(frame_two.uploads.len(), 1);
        assert!(cache.allocations().contains_key(&PreviewKey {
            asset_key: 2,
            lod: super::BROWSE_PREVIEW_LOD,
        }));
        assert!(cache.pending_uploads.is_empty());
        Ok(())
    }

    #[test]
    fn queue_preview_rejects_dimensions_exceeding_padded_atlas_page() {
        let mut cache = super::PreviewAtlasCache::new(
            super::ATLAS_PAGE_SIZE,
            super::ATLAS_PADDING,
            super::ATLAS_BLOCK_ALIGNMENT,
            1,
            super::MAX_UPLOAD_BYTES_PER_FRAME,
            super::MAX_UPLOADS_PER_FRAME,
        );
        let result = cache.queue_preview(
            1,
            super::FOCUS_PREVIEW_LOD,
            super::ATLAS_PAGE_SIZE[0],
            super::ATLAS_PAGE_SIZE[1],
            vec![0_u8; (super::ATLAS_PAGE_SIZE[0] * super::ATLAS_PAGE_SIZE[1] * 4) as usize],
        );
        assert!(result.is_err());
    }

    #[test]
    fn atlas_evicts_lru_offscreen_tile_before_visible_tiles_when_full() -> Result<(), String> {
        // 512x512 page with 8px padding and 8px alignment holds 3x3 = 9 tiles of 150x150.
        let mut cache = super::PreviewAtlasCache::new(
            [512, 512],
            super::ATLAS_PADDING,
            super::ATLAS_BLOCK_ALIGNMENT,
            1,
            super::MAX_UPLOAD_BYTES_PER_FRAME,
            16,
        );
        for asset_key in 1_u128..=9 {
            cache.queue_preview(
                asset_key,
                super::BROWSE_PREVIEW_LOD,
                150,
                150,
                vec![128_u8; 150 * 150 * 4],
            )?;
        }
        let first_drain = cache.drain_frame(0.0);
        assert_eq!(first_drain.uploads.len(), 9);
        assert_eq!(cache.allocations().len(), 9);

        // Mark asset 1 (oldest) as visible, and keep asset 2 offscreen so asset 2 is the coldest victim.
        cache.update_visibility(&[1, 7, 8, 9], &[3, 4]);
        cache.queue_preview(
            10,
            super::BROWSE_PREVIEW_LOD,
            150,
            150,
            vec![255_u8; 150 * 150 * 4],
        )?;

        let second_drain = cache.drain_frame(0.016);
        assert_eq!(second_drain.uploads.len(), 1);
        assert!(cache.allocations().contains_key(&PreviewKey {
            asset_key: 10,
            lod: super::BROWSE_PREVIEW_LOD,
        }));
        assert!(
            cache.allocations().contains_key(&PreviewKey {
                asset_key: 1,
                lod: super::BROWSE_PREVIEW_LOD,
            }),
            "visible asset 1 must not be evicted before offscreen assets"
        );
        assert!(
            !cache.allocations().contains_key(&PreviewKey {
                asset_key: 2,
                lod: super::BROWSE_PREVIEW_LOD,
            }),
            "oldest offscreen asset 2 should be evicted"
        );
        assert!(second_drain.dirty_assets.contains(&2));
        assert!(second_drain.dirty_assets.contains(&10));
        Ok(())
    }

    #[test]
    fn atlas_resets_coldest_offscreen_page_when_larger_lod_needs_contiguous_space() -> Result<(), String> {
        // Two 512x512 pages: 9 tiles fill page 0, next 9 tiles fill page 1.
        let mut cache = super::PreviewAtlasCache::new(
            [512, 512],
            super::ATLAS_PADDING,
            super::ATLAS_BLOCK_ALIGNMENT,
            2,
            super::MAX_UPLOAD_BYTES_PER_FRAME,
            32,
        );
        for asset_key in 1_u128..=18 {
            cache.queue_preview(
                asset_key,
                super::BROWSE_PREVIEW_LOD,
                150,
                150,
                vec![96_u8; 150 * 150 * 4],
            )?;
        }
        let filled = cache.drain_frame(0.0);
        assert_eq!(filled.uploads.len(), 18);
        assert_eq!(cache.page_count(), 2);

        // Keep page 1 assets (10..=18) visible so page 0 is selected for page reset.
        let visible_page_one = (10_u128..=18).collect::<Vec<_>>();
        cache.update_visibility(&visible_page_one, &[]);
        cache.queue_preview(
            10,
            super::FOCUS_PREVIEW_LOD,
            320,
            320,
            vec![210_u8; 320 * 320 * 4],
        )?;

        let promoted = cache.drain_frame(0.032);
        assert_eq!(promoted.uploads.len(), 1);
        let focus_slot = cache.allocations().get(&PreviewKey {
            asset_key: 10,
            lod: super::FOCUS_PREVIEW_LOD,
        });
        assert!(focus_slot.is_some());
        if let Some(slot) = focus_slot {
            assert_eq!(slot.page, 0);
            assert_eq!([slot.width, slot.height], [320, 320]);
        }
        for key in 10_u128..=18 {
            assert!(
                cache.allocations().contains_key(&PreviewKey {
                    asset_key: key,
                    lod: super::BROWSE_PREVIEW_LOD,
                }),
                "visible page 1 tile {key} must survive page 0 reset"
            );
        }
        Ok(())
    }

    #[test]
    fn coalesce_and_diff_instance_ranges_isolate_dirty_slices() {
        let mut dirty = vec![40_000, 5, 2, 10, 40_002, 5];
        let ranges = super::coalesce_dirty_ranges(&mut dirty, 16);
        assert_eq!(ranges, vec![2..11, 40_000..40_003]);

        let before = generate_instances(LayoutMode::Grid, 128);
        let mut after = before.clone();
        after[3].uv_rect = [0.25, 0.25, 0.5, 0.5];
        after[120].texture_info = [1, 1];
        let diff = super::diff_instance_ranges(&before, &after, 16);
        assert_eq!(diff, vec![3..4, 120..121]);
    }

    #[test]
    fn instance_buffer_capacity_grows_dynamically_without_exceeding_limit() {
        assert_eq!(super::next_instance_buffer_capacity(512, 300, 50_000), 512);
        assert_eq!(super::next_instance_buffer_capacity(512, 513, 50_000), 1_024);
        assert_eq!(super::next_instance_buffer_capacity(1_024, 3_000, 50_000), 4_096);
        assert_eq!(
            super::next_instance_buffer_capacity(1_024, 49_000, 50_000),
            50_000
        );
    }

    #[test]
    fn eco_renderer_config_reduces_atlas_pages_and_initial_capacity() {
        let standard = super::RendererConfig::standard(super::SYNTHETIC_INSTANCE_COUNT);
        let eco = super::RendererConfig::eco(super::SYNTHETIC_INSTANCE_COUNT);
        assert!(eco.atlas_max_pages < standard.atlas_max_pages);
        assert!((2..=4).contains(&eco.atlas_max_pages));
        assert!(eco.initial_instance_capacity < standard.initial_instance_capacity);
        assert!(standard.initial_instance_capacity < super::SYNTHETIC_INSTANCE_COUNT);
        assert!(eco.max_upload_bytes_per_frame < standard.max_upload_bytes_per_frame);
    }
}
