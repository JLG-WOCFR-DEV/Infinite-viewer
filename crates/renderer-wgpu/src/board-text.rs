//! Bounded, native note text residency. Pixels never share image resource identities.
use super::board_text_packing::{self as packing, PAGE_COUNT, Slot};
use super::{BoardVisualKind, HashMap, HashSet, LayoutMode, RenderInstance, SceneAsset, SyntheticRenderer};

pub const BOARD_TEXT_TILE_EDGE: u16 = 128;
pub const BOARD_TEXT_MAX_TILES: usize = PAGE_COUNT * 64;
const TEXT_FLAG: u32 = 8192;

/// A tile includes one raster pixel of gutter on every side for seamless linear sampling.
///
/// `local_rect` describes only its interior, as fractions of the owning note rectangle.
/// The host must change `key` when text, layout, raster tier, region or ink changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardTextTile {
    pub key: u128,
    pub node_key: u128,
    pub local_rect: [f64; 4],
    pub size_px: [u16; 2],
}

impl BoardTextTile {
    fn valid(self) -> bool {
        let [x, y, width, height] = self.local_rect;
        self.local_rect.iter().all(|value| value.is_finite())
            && x >= 0.0
            && y >= 0.0
            && width > 0.0
            && height > 0.0
            && x + width <= 1.0
            && y + height <= 1.0
            && self
                .size_px
                .iter()
                .all(|edge| (3..=BOARD_TEXT_TILE_EDGE).contains(edge))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardTextUpload {
    Accepted,
    Deferred,
    Stale,
}

#[derive(Clone, Copy)]
struct Entry {
    tile: BoardTextTile,
    ready: bool,
    nonempty: bool,
    slot: Slot,
}

/// Checks complete desired-set texture admission without allocating GPU memory.
#[must_use]
pub fn board_text_tiles_fit(tiles: &[BoardTextTile]) -> bool {
    tiles.len() <= BOARD_TEXT_MAX_TILES
        && tiles.iter().all(|tile| tile.valid())
        && packing::pack(
            &tiles.iter().map(|tile| tile.size_px).collect::<Vec<_>>(),
            &vec![None; tiles.len()],
        )
        .is_some()
}

pub struct BoardText {
    pub layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
    texture: wgpu::Texture,
    allocated: bool,
    scope: Option<u128>,
    entries: Vec<Entry>,
}

impl BoardText {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Native note text layout"),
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
        let (texture, bind_group) = resources(device, &layout, false);
        Self {
            layout,
            bind_group,
            texture,
            allocated: false,
            scope: None,
            entries: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.scope = None;
        self.entries.clear();
    }

    pub fn retain_nodes(&mut self, assets: &[SceneAsset], kinds: &HashMap<u128, BoardVisualKind>) {
        if self.entries.is_empty() {
            return;
        }
        let notes = assets
            .iter()
            .filter_map(|asset| {
                (kinds.get(&asset.asset_key) == Some(&BoardVisualKind::Note)).then_some(asset.asset_key)
            })
            .collect::<HashSet<_>>();
        self.entries.retain(|entry| notes.contains(&entry.tile.node_key));
    }
}

fn resources(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    full: bool,
) -> (wgpu::Texture, wgpu::BindGroup) {
    // 64 * 128² * 4 = 4 MiB, no mip chain. With 240 MiB of image/detail textures,
    // logical texel storage stays below even the decimal 256 MB stress budget.
    let edge = if full { u32::from(BOARD_TEXT_TILE_EDGE) } else { 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Native note text tiles"),
        size: wgpu::Extent3d {
            width: edge,
            height: edge,
            depth_or_array_layers: if full { PAGE_COUNT as u32 } else { 1 },
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Native note text sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        min_filter: wgpu::FilterMode::Linear,
        mag_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Native note text binding"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    (texture, bind_group)
}

impl SyntheticRenderer {
    /// Reconciles the complete desired working set. Scope identifies a document/revision/request epoch.
    /// Reusing an identical descriptor retains its pixels; obsolete entries disappear immediately.
    ///
    /// # Errors
    /// Rejects oversized sets, duplicate keys, non-note owners or invalid geometry before mutation.
    /// A key already desired in the same scope cannot be reused for a different descriptor.
    pub fn set_board_text_tiles(
        &mut self,
        queue: &wgpu::Queue,
        scope: u128,
        tiles: &[BoardTextTile],
    ) -> Result<(), String> {
        if tiles.len() > BOARD_TEXT_MAX_TILES {
            return Err("native note text capacity exceeded".into());
        }
        if self.board_text.scope == Some(scope)
            && self
                .board_text
                .entries
                .iter()
                .map(|entry| entry.tile)
                .eq(tiles.iter().copied())
        {
            return Ok(());
        }
        let nodes = self
            .scene_assets
            .iter()
            .map(|asset| asset.asset_key)
            .collect::<HashSet<_>>();
        let previous = self
            .board_text
            .entries
            .iter()
            .map(|entry| (entry.tile.key, *entry))
            .collect::<HashMap<_, _>>();
        let mut keys = HashSet::new();
        if tiles.iter().any(|tile| {
            !tile.valid()
                || !keys.insert(tile.key)
                || !nodes.contains(&tile.node_key)
                || self.board_visuals.get(&tile.node_key) != Some(&BoardVisualKind::Note)
                || (self.board_text.scope == Some(scope)
                    && previous.get(&tile.key).is_some_and(|entry| entry.tile != *tile))
        }) {
            return Err("invalid native note text tiles".into());
        }
        let text = &mut self.board_text;
        let sizes = tiles.iter().map(|tile| tile.size_px).collect::<Vec<_>>();
        let retained = tiles
            .iter()
            .map(|tile| {
                previous
                    .get(&tile.key)
                    .filter(|entry| text.scope == Some(scope) && entry.tile == *tile)
                    .map(|entry| entry.slot)
            })
            .collect::<Vec<_>>();
        let slots = packing::pack(&sizes, &retained)
            .or_else(|| packing::pack(&sizes, &vec![None; tiles.len()]))
            .ok_or("native note text texture capacity exceeded")?;
        let entries = tiles
            .iter()
            .zip(slots)
            .map(|(tile, slot)| {
                previous
                    .get(&tile.key)
                    .filter(|entry| {
                        text.scope == Some(scope)
                            && entry.tile == *tile
                            && (entry.slot == slot || !entry.nonempty)
                    })
                    .copied()
                    .map_or(
                        Entry {
                            tile: *tile,
                            ready: false,
                            nonempty: false,
                            slot,
                        },
                        |entry| Entry { slot, ..entry },
                    )
            })
            .collect();
        text.scope = Some(scope);
        text.entries = entries;
        self.rebuild_scene_instances(queue, self.stats.instance_count.max(1));
        Ok(())
    }

    #[must_use]
    pub fn board_text_tile_ready(&self, scope: u128, key: u128) -> bool {
        self.board_text.scope == Some(scope)
            && self
                .board_text
                .entries
                .iter()
                .any(|entry| entry.tile.key == key && entry.ready)
    }

    /// Uploads one completion after `process_preview_uploads` begins the frame's shared budget.
    /// A deferred result remains owned by the caller; this renderer never queues CPU text pixels.
    /// Transparent tiles are marked complete without GPU allocation or consuming an upload.
    ///
    /// # Errors
    /// Rejects a malformed RGBA buffer without consuming budget or changing residency.
    pub fn upload_board_text_tile(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scope: u128,
        key: u128,
        rgba: &[u8],
    ) -> Result<BoardTextUpload, String> {
        if self.board_text.scope != Some(scope) {
            return Ok(BoardTextUpload::Stale);
        }
        let Some(index) = self
            .board_text
            .entries
            .iter()
            .position(|entry| entry.tile.key == key)
        else {
            return Ok(BoardTextUpload::Stale);
        };
        let entry = self.board_text.entries[index];
        let [width, height] = entry.tile.size_px.map(u32::from);
        if rgba.len() != (width * height * 4) as usize {
            return Err("invalid native note text pixels".into());
        }
        if entry.ready {
            return Ok(BoardTextUpload::Accepted);
        }
        if rgba.chunks_exact(4).all(|pixel| pixel[3] == 0) {
            self.board_text.entries[index].ready = true;
            return Ok(BoardTextUpload::Accepted);
        }
        if !self.upload_budget.try_reserve(rgba.len() as u64) {
            self.stats.deferred_uploads = self.upload_budget.snapshot().deferred_uploads;
            return Ok(BoardTextUpload::Deferred);
        }
        let text = &mut self.board_text;
        if !text.allocated {
            (text.texture, text.bind_group) = resources(device, &text.layout, true);
            text.allocated = true;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &text.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: u32::from(entry.slot.origin()[0]),
                    y: u32::from(entry.slot.origin()[1]),
                    z: u32::from(entry.slot.layer),
                },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        text.entries[index].ready = true;
        text.entries[index].nonempty = true;
        self.stats.upload_bytes = self.stats.upload_bytes.saturating_add(rgba.len() as u64);
        self.rebuild_scene_instances(queue, self.stats.instance_count.max(1));
        Ok(BoardTextUpload::Accepted)
    }

    /// Logical allocated texel bytes; excludes driver overhead, buffers and render targets.
    #[must_use]
    pub const fn board_text_texture_bytes(&self) -> u64 {
        if self.board_text.allocated {
            PAGE_COUNT as u64 * (BOARD_TEXT_TILE_EDGE as u64).pow(2) * 4
        } else {
            4
        }
    }

    pub(super) fn interleave_board_text(&self, instances: &mut Vec<RenderInstance>) {
        if self.layout_mode != LayoutMode::Canvas || self.board_text.entries.is_empty() {
            return;
        }
        let mut by_node = HashMap::<u128, Vec<&Entry>>::new();
        for entry in &self.board_text.entries {
            if entry.ready && entry.nonempty {
                by_node.entry(entry.tile.node_key).or_default().push(entry);
            }
        }
        if by_node.is_empty() {
            return;
        }
        let mut ordered = Vec::with_capacity(instances.len() + BOARD_TEXT_MAX_TILES);
        for (asset, base) in self.scene_assets.iter().zip(instances.iter()) {
            ordered.push(*base);
            if let Some(entries) = by_node.get(&asset.asset_key) {
                for entry in entries {
                    if let Some(instance) = text_instance(asset, entry, self.render_origin) {
                        ordered.push(instance);
                    }
                }
            }
        }
        *instances = ordered;
    }
}

fn text_instance(asset: &SceneAsset, entry: &Entry, origin: [f64; 2]) -> Option<RenderInstance> {
    let [x, y, width, height] = asset.canvas_rect?;
    let [left, top, span_x, span_y] = entry.tile.local_rect;
    let tile_size = [width * span_x, height * span_y];
    let delta = [
        (span_x.mul_add(0.5, left) - 0.5) * width,
        (span_y.mul_add(0.5, top) - 0.5) * height,
    ];
    let (sine, cosine) = asset.canvas_rotation_degrees.to_radians().sin_cos();
    let center = [
        width.mul_add(0.5, cosine.mul_add(delta[0], -sine * delta[1]) + x),
        height.mul_add(0.5, sine.mul_add(delta[0], cosine * delta[1]) + y),
    ];
    let edge = f32::from(BOARD_TEXT_TILE_EDGE);
    Some(RenderInstance {
        rect: super::gpu_relative_rect(
            [
                tile_size[0].mul_add(-0.5, center[0]),
                tile_size[1].mul_add(-0.5, center[1]),
                tile_size[0],
                tile_size[1],
            ],
            origin,
        ),
        color: [1.0; 4],
        uv_rect: [
            f32::from(entry.slot.origin()[0] + 1) / edge,
            f32::from(entry.slot.origin()[1] + 1) / edge,
            f32::from(entry.tile.size_px[0] - 2) / edge,
            f32::from(entry.tile.size_px[1] - 2) / edge,
        ],
        texture_info: [u32::from(entry.slot.layer), TEXT_FLAG],
        crop_rect: [0.0, 0.0, 1.0, 1.0],
        geometry_info: [0.0, 1.0, cosine as f32, sine as f32],
    })
}
