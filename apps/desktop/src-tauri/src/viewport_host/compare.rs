use atlas_app::ViewportSyncResult;
use glam::Vec2;
use viewport_engine::{
    CompareDetail, LayoutMode, ViewportInputEvent, compare_pan_image_delta, pan_compare_detail,
    zoom_compare_detail,
};

use super::ViewportHost;

#[derive(Debug, Clone, Copy)]
pub(super) struct CompareDrag {
    position_px: Vec2,
    world_size: [f64; 2],
}

impl ViewportHost {
    pub(super) fn reset_compare_window(&mut self) {
        self.compare_drag = None;
        self.compare_detail.scale = 1.0;
        self.compare_detail.center = [0.5, 0.5];
        self.publish_compare_detail();
    }

    /// Links or unlinks the shared detail and returns the board to the fitted cells.
    pub fn set_compare_linked(&mut self, linked: bool) -> Result<ViewportSyncResult, String> {
        if self.compare_detail.linked == linked {
            return self.render_current();
        }
        self.compare_drag = None;
        self.compare_detail = CompareDetail {
            linked,
            center: [0.5, 0.5],
            scale: 1.0,
        };
        self.publish_compare_detail();
        if self.last_payload.layout_mode == LayoutMode::Compare {
            let asset_keys = self.fitted_compare_selection.clone();
            self.fit_asset_keys(&asset_keys, 32.0);
        }
        self.render_current()
    }

    /// Consumes compare gestures while the detail is linked, so the board camera
    /// stays fitted and every cell shows the same relative window.
    pub(super) fn apply_compare_input(&mut self, event: ViewportInputEvent) -> bool {
        if self.last_payload.layout_mode != LayoutMode::Compare || !self.compare_detail.linked {
            self.compare_drag = None;
            return false;
        }
        match event {
            ViewportInputEvent::Zoom { x, y, delta_log2 } => {
                let anchor = self.compare_cell_anchor(x, y);
                self.compare_detail = zoom_compare_detail(self.compare_detail, anchor, delta_log2);
                self.publish_compare_detail();
                true
            }
            ViewportInputEvent::ScrollPan { delta_x, delta_y } => {
                let Some(world_size) = self.primary_compare_world_size() else {
                    return true;
                };
                self.pan_compare_by_screen([delta_x, delta_y], world_size);
                true
            }
            ViewportInputEvent::PointerDown { x, y } => {
                self.controller.cancel_motion();
                self.compare_drag = Some(CompareDrag {
                    position_px: Vec2::new(x, y),
                    world_size: self
                        .compare_cell_world_size(x, y)
                        .or_else(|| self.primary_compare_world_size())
                        .unwrap_or([0.0, 0.0]),
                });
                true
            }
            ViewportInputEvent::PointerMove { x, y, .. } => {
                let Some(drag) = self.compare_drag else {
                    return true;
                };
                let delta = [x - drag.position_px.x, y - drag.position_px.y];
                self.compare_drag = Some(CompareDrag {
                    position_px: Vec2::new(x, y),
                    world_size: drag.world_size,
                });
                self.pan_compare_by_screen(delta, drag.world_size);
                true
            }
            ViewportInputEvent::PointerUp => {
                self.compare_drag = None;
                true
            }
            ViewportInputEvent::Tick { .. } => false,
        }
    }

    pub(super) fn publish_compare_detail(&mut self) {
        self.renderer.set_compare_detail(&self.queue, self.compare_detail);
    }

    fn pan_compare_by_screen(&mut self, screen_delta_px: [f32; 2], world_size: [f64; 2]) {
        let delta = compare_pan_image_delta(
            screen_delta_px,
            self.controller.camera.zoom(),
            world_size,
            self.compare_detail.scale,
        );
        self.compare_detail = pan_compare_detail(self.compare_detail, delta);
        self.publish_compare_detail();
    }

    fn compare_cell_anchor(&self, x: f32, y: f32) -> [f32; 2] {
        let world = self.controller.camera.screen_to_world(Vec2::new(x, y));
        let Some(rect) = self
            .renderer
            .hit_test(world.to_array())
            .and_then(|asset_key| self.renderer.asset_rect(asset_key))
        else {
            return [0.5, 0.5];
        };
        if rect[2] <= f64::EPSILON || rect[3] <= f64::EPSILON {
            return [0.5, 0.5];
        }
        let nx = (world.x - rect[0]) / rect[2];
        let ny = (world.y - rect[1]) / rect[3];
        [unit_f32(nx), unit_f32(ny)]
    }

    fn compare_cell_world_size(&self, x: f32, y: f32) -> Option<[f64; 2]> {
        let world = self.controller.camera.screen_to_world(Vec2::new(x, y));
        let rect = self
            .renderer
            .hit_test(world.to_array())
            .and_then(|asset_key| self.renderer.asset_rect(asset_key))?;
        (rect[2] > f64::EPSILON && rect[3] > f64::EPSILON).then_some([rect[2], rect[3]])
    }

    fn primary_compare_world_size(&self) -> Option<[f64; 2]> {
        let rect = self
            .fitted_compare_selection
            .first()
            .and_then(|asset_key| self.renderer.asset_rect(*asset_key))?;
        (rect[2] > f64::EPSILON && rect[3] > f64::EPSILON).then_some([rect[2], rect[3]])
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the cell anchor is clamped to the unit interval before it becomes an f32 texture coordinate"
)]
const fn unit_f32(value: f64) -> f32 {
    value.clamp(0.0, 1.0) as f32
}
