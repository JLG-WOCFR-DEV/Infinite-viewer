//! Blend overlapping photographs in display-linear f16, then encode the entire scene once.
use super::{Bindings, FrameTarget, ImagePass, TEXTURE_FORMAT, Uniforms, UploadedImage, wgpu};
use std::sync::Arc;

pub struct SceneTile {
    /// Missing textures occupy their actual layout slot while the worker loads them.
    pub texture: Option<UploadedImage>,
    /// Physical viewport pixels.
    pub rect: [f32; 4],
    pub opacity: f32,
    pub active: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Stage {
    Photo,
    Layer,
    Output,
}

/// Upper bound on pooled per-tile uniform buffers + bind groups kept across frames to avoid
/// reallocating GPU buffers as tiles scroll in and out of the viewport.
const MAX_POOLED_SLOTS: usize = 256;

struct Slot {
    last: Option<Uniforms>,
    source: wgpu::TextureView,
    gain_map: wgpu::TextureView,
    uniforms: wgpu::Buffer,
    group: wgpu::BindGroup,
}

impl Slot {
    fn new(
        device: &wgpu::Device,
        bindings: &Bindings,
        source: &wgpu::TextureView,
        gain_map: &wgpu::TextureView,
    ) -> Self {
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("layout tile uniforms"),
            size: size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = bindings.group(device, source, gain_map, &uniforms);
        Self {
            last: None,
            source: source.clone(),
            gain_map: gain_map.clone(),
            uniforms,
            group,
        }
    }
}

pub(super) struct SceneTarget {
    size: (u32, u32),
    view: wgpu::TextureView,
    output: wgpu::BindGroup,
    slots: Vec<Slot>,
}

impl SceneTarget {
    fn new(device: &wgpu::Device, bindings: &Bindings, (width, height): (u32, u32)) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("linear HDR layout"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TEXTURE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let output = bindings.group(device, &view, &bindings.empty_gain_map, &bindings.uniforms);
        Self {
            size: (width, height),
            view,
            output,
            slots: Vec::new(),
        }
    }
}

impl ImagePass {
    pub(super) fn draw_scene(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        target: FrameTarget,
    ) {
        let layer = self.pipeline(device, TEXTURE_FORMAT, Stage::Layer).clone();
        let output = self.pipeline(device, target.format, Stage::Output).clone();
        let size = (target.width, target.height);
        let mut scene = self
            .scene
            .take()
            .filter(|s| s.size == size)
            .unwrap_or_else(|| SceneTarget::new(device, &self.bindings, size));
        let mut uniforms = self.uniforms(target, [0.0; 4], 1.0, self.surface, 1.0);
        queue.write_buffer(&self.bindings.uniforms, 0, bytemuck::bytes_of(&uniforms));
        let [r, g, b, _] = uniforms.background.map(f64::from);
        {
            let mut pass = pass(encoder, &scene.view, wgpu::Color { r, g, b, a: 1.0 });
            pass.set_pipeline(&layer);
            let mut count = 0;
            for tile in self.tiles.iter().flatten() {
                if tile.opacity <= 0.0
                    || tile
                        .texture
                        .as_ref()
                        .is_some_and(|t| !Arc::ptr_eq(&t.bindings, &self.bindings))
                {
                    continue;
                }
                let Some([left, top, width, height]) = scissor(tile.rect, self.surface.scale, size) else {
                    continue;
                };
                pass.set_scissor_rect(left, top, width, height);
                let loaded = tile.texture.as_ref().map_or(&self.empty, |t| &t.loaded);
                let source = &loaded.view;
                let gain_map = &loaded.gain_map_view;
                if count == scene.slots.len() {
                    scene
                        .slots
                        .push(Slot::new(device, &self.bindings, source, gain_map));
                }
                let slot = &mut scene.slots[count];
                if slot.source != *source || slot.gain_map != *gain_map {
                    slot.source = source.clone();
                    slot.gain_map = gain_map.clone();
                    slot.group = self.bindings.group(device, source, gain_map, &slot.uniforms);
                }
                uniforms.rect = tile.rect;
                // A negative peak selects the neutral placeholder in the layer shader.
                uniforms.source_peak = if tile.texture.is_some() {
                    loaded.source_peak
                } else {
                    -1.0
                };
                uniforms.gain_map = loaded.gain_map_params;
                uniforms.opacity = tile.opacity;
                uniforms.ring[3] = if tile.active {
                    1.5 * self.surface.scale
                } else {
                    0.0
                };
                let bytes = bytemuck::bytes_of(&uniforms);
                if slot.last.as_ref().map(bytemuck::bytes_of) != Some(bytes) {
                    queue.write_buffer(&slot.uniforms, 0, bytes);
                    slot.last = Some(uniforms);
                }
                pass.set_bind_group(0, &slot.group, &[]);
                pass.draw(0..3, 0..1);
                count += 1;
            }
            if scene.slots.len() > MAX_POOLED_SLOTS.max(count) {
                scene.slots.truncate(MAX_POOLED_SLOTS.max(count));
            }
        }
        let mut pass = pass(encoder, view, wgpu::Color::BLACK);
        pass.set_pipeline(&output);
        pass.set_bind_group(0, &scene.output, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        self.scene = Some(scene);
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "finite physical coordinates are clipped to the drawable before conversion"
)]
fn scissor(rect: [f32; 4], scale: f32, size: (u32, u32)) -> Option<[u32; 4]> {
    let [x, y, w, h] = rect;
    if !rect.iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let margin = 32.0_f32.mul_add(scale, 2.0);
    let bounds = |a: f32, b: f32, max: u32| {
        (
            (a - margin).floor().clamp(0.0, max as f32) as u32,
            (b + margin).ceil().clamp(0.0, max as f32) as u32,
        )
    };
    let (left, right) = bounds(x, x + w, size.0);
    let (top, bottom) = bounds(y, y + h, size.1);
    (left < right && top < bottom).then(|| [left, top, right - left, bottom - top])
}

fn pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    clear: wgpu::Color,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("HDR layout"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}
