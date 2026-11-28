//! Mip chain for the preview atlas.
//!
//! Every preview sits in a padded block aligned to `2^(levels - 1)` texels and
//! its padding repeats the image's edge pixels, so each level is produced from
//! the one above with a plain 2x2 box filter without bleeding between
//! neighbours. Levels are generated on the GPU right after an upload.

/// Mip levels of the atlas, including the full-resolution level.
pub const ATLAS_MIP_LEVELS: u32 = 4;
/// Block alignment that keeps every level texel-exact.
pub const ATLAS_BLOCK_ALIGNMENT: u32 = 1 << (ATLAS_MIP_LEVELS - 1);

/// Expand an RGBA8 image into its padded block, repeating edge pixels.
///
/// `offset` is where the image's top-left pixel lands inside the block.
#[must_use]
pub fn edge_extended_block(rgba: &[u8], size: [u32; 2], block_size: [u32; 2], offset: [u32; 2]) -> Vec<u8> {
    let [width, height] = size;
    if width == 0 || height == 0 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return Vec::new();
    }
    let row_bytes = width as usize * 4;
    let mut block = Vec::with_capacity(block_size[0] as usize * block_size[1] as usize * 4);
    for block_y in 0..block_size[1] {
        let source_y = block_y.saturating_sub(offset[1]).min(height - 1) as usize;
        let row = &rgba[source_y * row_bytes..(source_y + 1) * row_bytes];
        let left = row.get(..4).unwrap_or_default();
        let right = row.get(row_bytes - 4..).unwrap_or_default();
        let lead = offset[0].min(block_size[0]);
        let body = width.min(block_size[0] - lead);
        for _ in 0..lead {
            block.extend_from_slice(left);
        }
        block.extend_from_slice(&row[..body as usize * 4]);
        for _ in (lead + body)..block_size[0] {
            block.extend_from_slice(right);
        }
    }
    block
}

/// A region of one atlas page waiting for its lower mip levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MipRegion {
    pub page: u32,
    /// Level-0 block `[x, y, width, height]`, aligned to [`ATLAS_BLOCK_ALIGNMENT`].
    pub block: [u32; 4],
}

impl MipRegion {
    /// The same block in level `level` coordinates.
    #[must_use]
    pub const fn at_level(self, level: u32) -> [u32; 4] {
        [
            self.block[0] >> level,
            self.block[1] >> level,
            self.block[2] >> level,
            self.block[3] >> level,
        ]
    }
}

pub struct MipGenerator {
    pipeline: wgpu::RenderPipeline,
    /// `source_bind_groups[page][level - 1]` samples level `level - 1`.
    source_bind_groups: Vec<Vec<wgpu::BindGroup>>,
    /// `target_views[page][level - 1]` renders into level `level`.
    target_views: Vec<Vec<wgpu::TextureView>>,
}

impl MipGenerator {
    #[must_use]
    pub fn new(device: &wgpu::Device, atlas: &wgpu::Texture, pages: u32) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/mipmap.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Atlas mip source layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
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
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Atlas mip pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Atlas mip pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: atlas.format(),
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Atlas mip sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let level_view = |page: u32, level: u32| {
            atlas.create_view(&wgpu::TextureViewDescriptor {
                label: Some("Atlas mip level view"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: page,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let source_bind_groups = (0..pages)
            .map(|page| {
                (1..ATLAS_MIP_LEVELS)
                    .map(|level| {
                        device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("Atlas mip source"),
                            layout: &layout,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: wgpu::BindingResource::TextureView(&level_view(
                                        page,
                                        level - 1,
                                    )),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::Sampler(&sampler),
                                },
                            ],
                        })
                    })
                    .collect()
            })
            .collect();
        let target_views = (0..pages)
            .map(|page| {
                (1..ATLAS_MIP_LEVELS)
                    .map(|level| level_view(page, level))
                    .collect()
            })
            .collect();
        Self {
            pipeline,
            source_bind_groups,
            target_views,
        }
    }

    /// Record the lower levels of every region, top level first.
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, regions: &[MipRegion]) {
        for level in 1..ATLAS_MIP_LEVELS {
            let level_index = (level - 1) as usize;
            for region in regions {
                let (Some(views), Some(sources)) = (
                    self.target_views.get(region.page as usize),
                    self.source_bind_groups.get(region.page as usize),
                ) else {
                    continue;
                };
                let [x, y, width, height] = region.at_level(level);
                if width == 0 || height == 0 {
                    continue;
                }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Atlas mip pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &views[level_index],
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &sources[level_index], &[]);
                pass.set_scissor_rect(x, y, width, height);
                pass.draw(0..3, 0..1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ATLAS_BLOCK_ALIGNMENT, ATLAS_MIP_LEVELS, MipRegion, edge_extended_block};

    #[test]
    fn edge_extension_repeats_border_pixels_into_the_padding() {
        // 2x2 image: red, green / blue, white.
        let image = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
        let block = edge_extended_block(&image, [2, 2], [5, 4], [1, 1]);
        assert_eq!(block.len(), 5 * 4 * 4);
        let pixel = |x: usize, y: usize| &block[(y * 5 + x) * 4..(y * 5 + x) * 4 + 4];
        assert_eq!(pixel(0, 0), [255, 0, 0, 255], "top-left corner repeats red");
        assert_eq!(pixel(1, 1), [255, 0, 0, 255]);
        assert_eq!(pixel(2, 1), [0, 255, 0, 255]);
        assert_eq!(pixel(4, 0), [0, 255, 0, 255], "right padding repeats green");
        assert_eq!(pixel(0, 3), [0, 0, 255, 255], "bottom padding repeats blue");
        assert_eq!(pixel(4, 3), [255, 255, 255, 255]);
    }

    #[test]
    fn edge_extension_rejects_short_pixel_buffers() {
        assert!(edge_extended_block(&[0; 8], [2, 2], [4, 4], [1, 1]).is_empty());
    }

    #[test]
    fn aligned_regions_stay_texel_exact_at_every_level() {
        assert_eq!(ATLAS_BLOCK_ALIGNMENT, 1 << (ATLAS_MIP_LEVELS - 1));
        let region = MipRegion {
            page: 0,
            block: [176, 48, 176, 120],
        };
        let last = region.at_level(ATLAS_MIP_LEVELS - 1);
        assert_eq!(last, [22, 6, 22, 15]);
        assert_eq!(last[2] << (ATLAS_MIP_LEVELS - 1), region.block[2]);
    }

    #[test]
    fn mip_shader_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(include_str!("shaders/mipmap.wgsl"));
        assert!(module.is_ok(), "{module:?}");
        if let Ok(module) = module {
            let mut validator = wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            );
            assert!(validator.validate(&module).is_ok());
        }
    }
}
