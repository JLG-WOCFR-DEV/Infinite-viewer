use crate::viewport_catalog::CatalogLayoutAsset;
use atlas_app::{ViewportContentContext, ViewportPageWindow, ViewportScenePayload, ViewportSyncResult};
use glam::DVec2;
use viewport_engine::{
    GridDirection, GridIdentityAnchor, GridNavigation, GridOptions, GridView, LayoutMode, ViewportInputEvent,
};

use super::ViewportHost;

pub(super) struct GridCatalog {
    pub context: ViewportContentContext,
    pub assets: Vec<CatalogLayoutAsset>,
    pub view: GridView,
    pub displayable: bool,
}

impl ViewportHost {
    pub(super) fn validate_catalog_scene(&self, payload: &ViewportScenePayload) -> Result<(), String> {
        if let Some(catalog) = self.grid_catalog.as_ref().filter(|catalog| catalog.displayable)
            && matches!(catalog.context, ViewportContentContext::SourceQuery(_))
        {
            for asset in &payload.assets {
                let expected = catalog
                    .view
                    .index_of(&asset.item_id)
                    .and_then(|index| catalog.assets.get(index));
                crate::viewport_catalog::validate_query_resource(asset, expected)?;
            }
        }
        Ok(())
    }

    pub fn catalog_matches(&self, context: &ViewportContentContext) -> bool {
        self.grid_catalog
            .as_ref()
            .is_some_and(|catalog| catalog.displayable && &catalog.context == context)
    }

    pub fn same_grid_result(&self, context: &ViewportContentContext) -> bool {
        self.grid_catalog
            .as_ref()
            .is_some_and(|catalog| match (&catalog.context, context) {
                (ViewportContentContext::Catalog(current), ViewportContentContext::Catalog(next)) => {
                    current.root_id == next.root_id
                        && current.collection_id == next.collection_id
                        && current.filter == next.filter
                        && current.sort == next.sort
                        && current.folder_prefix == next.folder_prefix
                }
                (ViewportContentContext::SourceQuery(current), ViewportContentContext::SourceQuery(next)) => {
                    current.query_id == next.query_id
                        && current.filter == next.filter
                        && current.sort == next.sort
                }
                _ => false,
            })
    }

    pub fn set_layout_catalog(&mut self, context: ViewportContentContext, assets: Vec<CatalogLayoutAsset>) {
        let preserve_scroll_identity = self.same_grid_result(&context);
        let height = self.grid_viewport_height();
        let scroll = self.grid_scroll();
        let active = self.focused_grid_identity();
        let captured = self
            .grid_catalog
            .as_ref()
            .and_then(|catalog| catalog.view.capture_anchor(active.as_deref(), scroll, height));
        let identities = assets
            .iter()
            .map(|asset| asset.item_id.to_string())
            .collect::<Vec<_>>();
        let aspects = assets.iter().map(CatalogLayoutAsset::display_aspect).collect();
        let view = GridView::new(identities, aspects, self.grid_options());
        let next_scroll = if preserve_scroll_identity {
            restored_scroll(&view, captured.as_ref(), scroll, height)
        } else {
            0.0
        };
        if !preserve_scroll_identity {
            self.camera_bookmarks.remove(&LayoutMode::Grid);
        }
        self.grid_catalog = Some(GridCatalog {
            context,
            assets,
            view,
            displayable: true,
        });
        self.apply_grid_scroll(next_scroll);
        self.restore_grid_layout_to_renderer();
    }

    pub fn invalidate_layout_catalog(&mut self) {
        if let Some(catalog) = &mut self.grid_catalog {
            catalog.displayable = false;
        }
        self.renderer.clear_grid_layout();
    }

    pub(super) fn align_catalog_scene(&self, payload: &mut ViewportScenePayload) {
        let Some(catalog) = &self.grid_catalog else { return };
        if !catalog.displayable || payload.content_context().ok().flatten().as_ref() != Some(&catalog.context)
        {
            return;
        }
        payload.total_assets = catalog.assets.len();
        payload.assets.retain_mut(|asset| {
            let Some(index) = catalog.view.index_of(&asset.item_id) else {
                return false;
            };
            asset.layout_index = index;
            true
        });
    }

    pub(super) fn update_grid_metadata(&mut self, payload: &ViewportScenePayload) {
        let Some(catalog) = &self.grid_catalog else {
            return;
        };
        if !catalog.displayable {
            return;
        }
        let mut next_aspects: Vec<f64> = catalog
            .assets
            .iter()
            .map(CatalogLayoutAsset::display_aspect)
            .collect();
        let mut changed = false;
        for asset in &payload.assets {
            let Some(index) = catalog.view.index_of(&asset.item_id) else {
                continue;
            };
            let source = f64::from(asset.aspect_ratio);
            let oriented = if asset.quarter_turns % 2 == 1 {
                1.0 / source
            } else {
                source
            };
            let aspect = if asset.crop_editing {
                oriented
            } else {
                oriented * f64::from(asset.crop_rect[2].clamp(0.000_1, 1.0))
                    / f64::from(asset.crop_rect[3].clamp(0.000_1, 1.0))
            };
            if (next_aspects[index] - aspect).abs() > 0.000_01 {
                next_aspects[index] = aspect;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        let identities = catalog.view.identities().to_vec();
        let options = self.grid_options();
        let height = self.grid_viewport_height();
        let scroll = self.grid_scroll();
        let active = self.focused_grid_identity();
        let Some(catalog) = self.grid_catalog.as_mut() else {
            return;
        };
        catalog.view.replace_result(
            identities,
            next_aspects,
            options,
            height,
            scroll,
            active.as_deref(),
            true,
        );
        self.restore_grid_layout_to_renderer();
    }

    pub fn clear_layout_catalog(&mut self) {
        self.grid_catalog = None;
        self.renderer.clear_grid_layout();
    }

    pub(super) fn restore_grid_layout_to_renderer(&mut self) {
        let Some(catalog) = &self.grid_catalog else { return };
        if !catalog.displayable {
            self.renderer.clear_grid_layout();
            return;
        }
        self.renderer
            .set_grid_layout(&self.queue, catalog.view.layout().clone());
    }

    pub(super) fn refresh_grid_layout(&mut self, force: bool) {
        // A live density gesture scales the existing rows; reflow happens after input settles.
        if self.grid_density_pending.is_some() {
            return;
        }
        let width = f64::from(self.last_payload.viewport.width);
        let height = self.grid_viewport_height();
        let target_height = self.grid_target_height;
        let dpi_scale = self.last_payload.dpi_scale;
        let viewport = self.last_payload.viewport;
        let layout_mode = self.last_payload.layout_mode;
        let options = GridOptions {
            width,
            target_height,
            ..GridOptions::default()
        };
        let displayable = self
            .grid_catalog
            .as_ref()
            .is_some_and(|catalog| catalog.displayable);
        if self.grid_catalog.is_none() {
            return;
        }
        if !displayable {
            self.renderer.clear_grid_layout();
            return;
        }
        let camera = if layout_mode == LayoutMode::Grid {
            self.controller.camera
        } else {
            self.camera_bookmarks
                .get(&LayoutMode::Grid)
                .copied()
                .unwrap_or_default()
        };
        let previous_height = f64::from(camera.viewport_px.y).max(1.0);
        let scroll = f64::from(camera.viewport_px.y).mul_add(-0.5, camera.world_center.y);
        let active = self.focused_grid_identity();
        let Some(catalog) = self.grid_catalog.as_mut() else {
            return;
        };
        let options_match = catalog.view.layout().options() == options;
        let height_changed = (previous_height - height).abs() > 0.5;
        if !force && options_match && !height_changed && layout_mode == LayoutMode::Grid {
            return;
        }
        let next_scroll = if options_match {
            let anchor = catalog
                .view
                .capture_anchor(active.as_deref(), scroll.max(0.0), previous_height);
            restored_scroll(&catalog.view, anchor.as_ref(), scroll.max(0.0), height)
        } else {
            catalog
                .view
                .reflow(options, height, scroll.max(0.0), active.as_deref())
        };
        let layout = catalog.view.layout().clone();
        self.renderer.set_grid_layout(&self.queue, layout);
        let mut next_camera = camera;
        next_camera.log2_zoom = 0.0;
        next_camera.world_center = DVec2::new(width * 0.5, height.mul_add(0.5, next_scroll));
        next_camera.resize(glam::Vec2::new(viewport.width, viewport.height), dpi_scale);
        if layout_mode == LayoutMode::Grid {
            self.controller.set_camera(next_camera);
        } else {
            self.camera_bookmarks.insert(LayoutMode::Grid, next_camera);
        }
    }

    pub(super) fn constrain_grid_camera(&mut self) {
        if self.last_payload.layout_mode != LayoutMode::Grid {
            return;
        }
        let Some(catalog) = self.grid_catalog.as_ref().filter(|catalog| catalog.displayable) else {
            return;
        };
        let height = self.grid_viewport_height();
        let scroll = catalog.view.layout().clamp_scroll(
            height.mul_add(-0.5, self.controller.camera.world_center.y),
            height,
        );
        self.controller.camera.log2_zoom = 0.0;
        self.controller.camera.world_center.x = f64::from(self.last_payload.viewport.width) * 0.5;
        self.controller.camera.world_center.y = height.mul_add(0.5, scroll);
    }

    pub(super) fn apply_grid_input(&mut self, event: ViewportInputEvent) -> bool {
        if self.last_payload.layout_mode != LayoutMode::Grid || self.grid_catalog.is_none() {
            return false;
        }
        match event {
            ViewportInputEvent::Zoom { x, y, delta_log2 } => {
                self.change_grid_density(
                    self.grid_target_height * delta_log2.exp2(),
                    [
                        f64::from(x + self.last_payload.viewport.x),
                        f64::from(y + self.last_payload.viewport.y),
                    ],
                );
            }
            ViewportInputEvent::ScrollPan { delta_y, .. } => {
                self.controller.cancel_motion();
                let previous_y = self.controller.camera.world_center.y;
                self.controller.camera.world_center.y -= f64::from(delta_y);
                self.constrain_grid_camera();
                self.scroll_gallery(previous_y - self.controller.camera.world_center.y);
                if let Some(catalog) = &mut self.grid_catalog {
                    catalog.view.clear_intended_x();
                }
            }
            ViewportInputEvent::PointerDown { .. }
            | ViewportInputEvent::PointerMove { .. }
            | ViewportInputEvent::PointerUp
            | ViewportInputEvent::Tick { .. } => {
                if matches!(event, ViewportInputEvent::PointerDown { .. })
                    && let Some(catalog) = &mut self.grid_catalog
                {
                    catalog.view.clear_intended_x();
                }
            }
        }
        true
    }

    pub const fn grid_target_height(&self) -> f64 {
        self.grid_target_height
    }

    pub fn set_grid_density(&mut self, target_height: f64) -> Result<ViewportSyncResult, String> {
        self.change_grid_density(
            target_height,
            [
                f64::from(
                    self.last_payload
                        .viewport
                        .width
                        .mul_add(0.5, self.last_payload.viewport.x),
                ),
                f64::from(
                    self.last_payload
                        .viewport
                        .height
                        .mul_add(0.5, self.last_payload.viewport.y),
                ),
            ],
        );
        let payload = self.last_payload.clone();
        self.sync(&payload)
    }

    pub fn navigate_grid(
        &mut self,
        current_item_id: Option<&str>,
        direction: GridDirection,
    ) -> Option<(String, GridNavigation)> {
        let height = self.grid_viewport_height();
        let scroll = self.grid_scroll();
        let (identity, navigation, next_scroll) = {
            let catalog = self.grid_catalog.as_mut().filter(|catalog| catalog.displayable)?;
            let navigation = catalog.view.navigate(current_item_id, direction, height)?;
            let identity = catalog.view.identity_at(navigation.index)?.to_owned();
            let next_scroll = catalog.view.layout().reveal(navigation.index, scroll, height);
            (identity, navigation, next_scroll)
        };
        self.apply_grid_scroll(next_scroll);
        let payload = self.last_payload.clone();
        let _ = self.sync(&payload);
        Some((identity, navigation))
    }

    pub(super) fn justified_grid_page_window(
        &self,
        page_size: usize,
        max_pages: usize,
    ) -> Option<ViewportPageWindow> {
        let catalog = self.grid_catalog.as_ref().filter(|catalog| catalog.displayable)?;
        let layout = catalog.view.layout();
        let bounds = self.controller.camera.overscan_world_bounds(1.75);
        let range = layout.visible_range(bounds.min_y, bounds.max_y);
        let total = layout.rects().len();
        let page_size = page_size.max(1);
        let last_page = total.saturating_sub(1) / page_size * page_size;
        let offset = (range.start / page_size * page_size).min(last_page);
        let pages = range
            .end
            .saturating_sub(offset)
            .div_ceil(page_size)
            .clamp(1, max_pages.max(1));
        let limit = pages.saturating_mul(page_size).min(total.saturating_sub(offset));
        Some(ViewportPageWindow {
            offset,
            limit,
            total,
            scene_revision: self.scene_revision,
            virtualized: total > limit,
        })
    }

    pub(super) fn reveal_grid_item(&mut self, item_id: &str) -> bool {
        let height = self.grid_viewport_height();
        let scroll = self.grid_scroll();
        let Some(next_scroll) = self.grid_catalog.as_ref().and_then(|catalog| {
            if !catalog.displayable {
                return None;
            }
            let index = catalog.view.index_of(item_id)?;
            Some(catalog.view.layout().reveal(index, scroll, height))
        }) else {
            return false;
        };
        self.apply_grid_scroll(next_scroll);
        true
    }

    pub fn grid_identity_count(&self) -> usize {
        self.grid_catalog
            .as_ref()
            .filter(|catalog| catalog.displayable)
            .map_or(0, |catalog| catalog.assets.len())
    }

    pub fn grid_layout_identities(&self) -> Option<Vec<(String, String, usize)>> {
        let catalog = self.grid_catalog.as_ref().filter(|catalog| catalog.displayable)?;
        Some(
            catalog
                .assets
                .iter()
                .enumerate()
                .map(|(index, asset)| {
                    (
                        asset.item_id.to_string(),
                        asset.metadata.asset_id.to_string(),
                        index,
                    )
                })
                .collect(),
        )
    }

    fn grid_options(&self) -> GridOptions {
        GridOptions {
            width: f64::from(self.last_payload.viewport.width).max(1.0),
            target_height: self.grid_target_height,
            ..GridOptions::default()
        }
    }

    fn grid_viewport_height(&self) -> f64 {
        f64::from(self.last_payload.viewport.height).max(1.0)
    }

    fn grid_scroll(&self) -> f64 {
        let camera = if self.last_payload.layout_mode == LayoutMode::Grid {
            self.controller.camera
        } else {
            self.camera_bookmarks
                .get(&LayoutMode::Grid)
                .copied()
                .unwrap_or(self.controller.camera)
        };
        f64::from(camera.viewport_px.y)
            .mul_add(-0.5, camera.world_center.y)
            .max(0.0)
    }

    fn apply_grid_scroll(&mut self, scroll: f64) {
        let width = f64::from(self.last_payload.viewport.width);
        let height = self.grid_viewport_height();
        let dpi_scale = self.last_payload.dpi_scale;
        let viewport = self.last_payload.viewport;
        let layout_mode = self.last_payload.layout_mode;
        let mut camera = if layout_mode == LayoutMode::Grid {
            self.controller.camera
        } else {
            self.camera_bookmarks
                .get(&LayoutMode::Grid)
                .copied()
                .unwrap_or_default()
        };
        camera.log2_zoom = 0.0;
        camera.world_center = DVec2::new(width * 0.5, height.mul_add(0.5, scroll));
        camera.resize(glam::Vec2::new(viewport.width, viewport.height), dpi_scale);
        if layout_mode == LayoutMode::Grid {
            self.scroll_gallery(self.controller.camera.world_center.y - camera.world_center.y);
            self.controller.set_camera(camera);
        } else {
            self.camera_bookmarks.insert(LayoutMode::Grid, camera);
        }
    }

    fn focused_grid_identity(&self) -> Option<String> {
        self.scene_accessibility
            .values()
            .find(|node| node.focused)
            .map(|node| node.asset_id.clone())
    }
}

fn restored_scroll(
    view: &GridView,
    anchor: Option<&GridIdentityAnchor>,
    previous_scroll: f64,
    viewport_height: f64,
) -> f64 {
    match anchor {
        Some(anchor) if view.index_of(&anchor.location_key).is_some() => {
            view.restore_anchor(anchor, viewport_height)
        }
        _ => view.layout().clamp_scroll(previous_scroll, viewport_height),
    }
}
