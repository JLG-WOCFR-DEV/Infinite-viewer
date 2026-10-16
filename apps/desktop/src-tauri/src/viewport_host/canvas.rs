use std::collections::{HashMap, HashSet};

use atlas_app::{
    ViewportCanvasPositionCommit, ViewportCanvasPositionUpdate, ViewportCanvasSelectionCommit,
    ViewportPageWindow,
};
use catalog_store::CanvasRect;
use glam::DVec2;
use viewport_engine::{
    CANVAS_GAP, CanvasLayoutInput, CanvasPackedItem, LayoutMode, WorldRect, layout_canvas_items,
    resolve_canvas_drop,
};

use super::{CanvasInteraction, ViewportHost};

#[derive(Debug, Clone)]
pub(super) struct CanvasMarquee {
    pub pointer_start_px: glam::Vec2,
    pub start_world: DVec2,
    pub current_world: DVec2,
    pub active: bool,
}

const RECT_CHANGE_EPSILON: f64 = 0.05;

impl ViewportHost {
    pub(super) fn canvas_catalog_layout(&self) -> Vec<CanvasPackedItem> {
        let Some(catalog) = self.grid_catalog.as_ref().filter(|catalog| catalog.displayable) else {
            return self.resident_canvas_items();
        };
        let inputs = catalog
            .assets
            .iter()
            .map(|asset| CanvasLayoutInput {
                id: asset.item_id.to_string(),
                aspect: asset.display_aspect(),
                bounds: asset
                    .metadata
                    .canvas_rect
                    .map(|rect| WorldRect::from_xywh(rect.x, rect.y, rect.width, rect.height)),
            })
            .collect::<Vec<_>>();
        layout_canvas_items(&inputs, CANVAS_GAP)
    }

    /// Displayed Canvas rects come from the restored layout. A persisted overlap is only an input
    /// to `layout_canvas_items`. Live drag overlays still win in `set_scene` before this stamp.
    pub(super) fn stamp_canvas_layout_rect(
        item_id: &str,
        payload_rect: Option<[f64; 4]>,
        layout: &HashMap<String, [f64; 4]>,
    ) -> Option<[f64; 4]> {
        layout.get(item_id).copied().or(payload_rect)
    }

    pub(super) fn canvas_layout_rect_map(&self) -> HashMap<String, [f64; 4]> {
        self.canvas_catalog_layout()
            .into_iter()
            .map(|item| (item.id, world_rect_to_f64(item.bounds)))
            .collect()
    }

    pub(super) fn canvas_catalog_page_window(
        &self,
        page_size: usize,
        max_pages: usize,
    ) -> Option<ViewportPageWindow> {
        if self.last_payload.layout_mode != LayoutMode::Canvas {
            return None;
        }
        let catalog = self.grid_catalog.as_ref().filter(|catalog| catalog.displayable)?;
        let layout = self.canvas_catalog_layout();
        if layout.is_empty() {
            return None;
        }
        let camera = self.controller.camera.world_center;
        let target_index = layout
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let center = item.bounds.center();
                let dx = center[0] - camera.x;
                let dy = center[1] - camera.y;
                (index, dx.mul_add(dx, dy * dy))
            })
            .min_by(|left, right| left.1.total_cmp(&right.1))
            .map(|(index, _)| index)?;
        let total = catalog.assets.len();
        let page_size = page_size.max(1);
        let max_pages = max_pages.max(1);
        let target_page = target_index / page_size;
        let last_page = total.saturating_sub(1) / page_size;
        let first_page = target_page
            .saturating_sub(max_pages / 2)
            .min(last_page.saturating_sub(max_pages.saturating_sub(1)));
        let offset = first_page.saturating_mul(page_size);
        let limit = page_size
            .saturating_mul(max_pages)
            .min(total.saturating_sub(offset));
        Some(ViewportPageWindow {
            offset,
            limit,
            total,
            scene_revision: self.scene_revision,
            virtualized: total > limit,
        })
    }

    pub(super) fn canvas_marquee_css(&self) -> Option<[f32; 4]> {
        let marquee = self.canvas_marquee.as_ref().filter(|marquee| marquee.active)?;
        let camera = self.controller.camera;
        let start = camera.world_to_screen(marquee.start_world);
        let current = camera.world_to_screen(marquee.current_world);
        let min_x = start.x.min(current.x);
        let min_y = start.y.min(current.y);
        Some([
            min_x,
            min_y,
            (start.x - current.x).abs(),
            (start.y - current.y).abs(),
        ])
    }

    pub(super) fn commit_canvas_drop(
        &mut self,
        interaction: CanvasInteraction,
    ) -> Option<ViewportCanvasPositionCommit> {
        if !interaction.active {
            return None;
        }
        let before = self.canvas_catalog_layout();
        let mut items = before.clone();
        let pinned = interaction
            .assets
            .iter()
            .map(|asset| asset.item_id.clone())
            .collect::<HashSet<_>>();
        let mut origin = None;
        for dragged in &interaction.assets {
            origin = Some(origin.map_or_else(
                || world_rect_from_xywh(dragged.origin_rect),
                |bounds| union_bounds(bounds, world_rect_from_xywh(dragged.origin_rect)),
            ));
            if let Some(item) = items.iter_mut().find(|item| item.id == dragged.item_id) {
                item.bounds = world_rect_from_xywh(dragged.rect);
            } else {
                items.push(CanvasPackedItem {
                    id: dragged.item_id.clone(),
                    bounds: world_rect_from_xywh(dragged.rect),
                });
            }
        }
        let resolved = resolve_canvas_drop(&items, &pinned, origin, CANVAS_GAP);
        self.apply_canvas_layout(&resolved);
        let before_by_id = before
            .iter()
            .map(|item| (item.id.as_str(), item.bounds))
            .collect::<HashMap<_, _>>();
        let positions = resolved
            .into_iter()
            .filter(|item| {
                before_by_id
                    .get(item.id.as_str())
                    .is_none_or(|bounds| !rects_close(*bounds, item.bounds))
            })
            .map(|item| ViewportCanvasPositionUpdate {
                item_id: item.id.clone(),
                rect: item.bounds.to_xywh(),
                previous_rect: before_by_id.get(item.id.as_str()).map(|bounds| bounds.to_xywh()),
            })
            .collect::<Vec<_>>();
        if positions.is_empty() {
            return None;
        }
        Some(ViewportCanvasPositionCommit {
            anchor_item_id: interaction.anchor_item_id,
            positions,
        })
    }

    pub(super) fn commit_canvas_marquee(
        &self,
        marquee: &CanvasMarquee,
    ) -> Option<ViewportCanvasSelectionCommit> {
        if !marquee.active {
            return None;
        }
        let query = WorldRect {
            min_x: marquee.start_world.x.min(marquee.current_world.x),
            min_y: marquee.start_world.y.min(marquee.current_world.y),
            max_x: marquee.start_world.x.max(marquee.current_world.x),
            max_y: marquee.start_world.y.max(marquee.current_world.y),
        };
        let item_ids = self
            .canvas_catalog_layout()
            .into_iter()
            .filter(|item| item.bounds.intersects(query))
            .map(|item| item.id)
            .collect::<Vec<_>>();
        Some(ViewportCanvasSelectionCommit { item_ids })
    }

    fn apply_canvas_layout(&mut self, items: &[CanvasPackedItem]) {
        let by_id = items
            .iter()
            .map(|item| (item.id.clone(), item.bounds))
            .collect::<HashMap<_, _>>();
        if let Some(catalog) = self.grid_catalog.as_mut() {
            for asset in &mut catalog.assets {
                let Some(bounds) = by_id.get(&asset.item_id.to_string()) else {
                    continue;
                };
                if let Ok(rect) = CanvasRect::new(bounds.min_x, bounds.min_y, bounds.width(), bounds.height())
                {
                    asset.metadata.canvas_rect = Some(rect);
                }
            }
        }
        let mut presentation_changed = false;
        for (asset_key, item_id) in &self.scene_item_ids {
            let Some(bounds) = by_id.get(item_id) else {
                continue;
            };
            if self
                .renderer
                .stage_asset_canvas_rect(*asset_key, world_rect_to_f64(*bounds))
            {
                presentation_changed = true;
            }
        }
        if presentation_changed {
            self.renderer.rebuild_canvas_presentation(&self.queue);
        }
    }

    fn resident_canvas_items(&self) -> Vec<CanvasPackedItem> {
        self.scene_item_ids
            .iter()
            .filter_map(|(asset_key, item_id)| {
                let rect = self.renderer.asset_rect(*asset_key)?;
                Some(CanvasPackedItem {
                    id: item_id.clone(),
                    bounds: world_rect_from_xywh(rect),
                })
            })
            .collect()
    }
}

fn world_rect_from_xywh(rect: [f64; 4]) -> WorldRect {
    WorldRect::from_xywh(rect[0], rect[1], rect[2], rect[3])
}

fn world_rect_to_f64(bounds: WorldRect) -> [f64; 4] {
    bounds.to_xywh()
}

const fn union_bounds(left: WorldRect, right: WorldRect) -> WorldRect {
    WorldRect {
        min_x: left.min_x.min(right.min_x),
        min_y: left.min_y.min(right.min_y),
        max_x: left.max_x.max(right.max_x),
        max_y: left.max_y.max(right.max_y),
    }
}

fn rects_close(left: WorldRect, right: WorldRect) -> bool {
    let left = left.to_xywh();
    let right = right.to_xywh();
    left.iter()
        .zip(right)
        .all(|(left, right)| (left - right).abs() < RECT_CHANGE_EPSILON)
}

impl CanvasMarquee {
    pub(super) fn update(&mut self, camera: viewport_engine::Camera, pointer_px: glam::Vec2) -> bool {
        if !self.active && pointer_px.distance(self.pointer_start_px) < super::CANVAS_DRAG_THRESHOLD_PX {
            return false;
        }
        self.active = true;
        self.current_world = camera.screen_to_world(pointer_px);
        true
    }
}
