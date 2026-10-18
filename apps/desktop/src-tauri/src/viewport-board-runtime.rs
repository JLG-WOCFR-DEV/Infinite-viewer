//! Native window scheduling independent of Tauri, pixels and UI state.
use catalog_store::{
    BoardOverview, BoardSpatialBounds, BoardSpatialCursor, BoardViewportNode, BoardViewportPage,
    BoardViewportResource,
};
use std::collections::HashSet;
use uuid::Uuid;
use viewport_engine::{Camera, ViewportController, ViewportInputEvent, WorldRect};

pub const MAX_BOARD_RESIDENT_NODES: usize = 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardContext {
    pub id: Uuid,
    pub revision: u64,
    pub scope_generation: u64,
}

/// A taken Pan must release the controller even when a camera save changed its context.
pub fn apply_board_pan_input(
    controller: &mut ViewportController,
    current: Option<BoardContext>,
    expected: BoardContext,
    event: ViewportInputEvent,
) -> Result<(), String> {
    if current != Some(expected) {
        controller.cancel_motion();
        return Err("document gesture scope changed".into());
    }
    controller.apply(event);
    Ok(())
}

/// The animation driver stops on presentation failure; never leave an unscheduled camera moving.
pub fn finish_camera_tick<T>(
    controller: &mut ViewportController,
    frame: Result<T, String>,
) -> Result<T, String> {
    if frame.is_err() {
        controller.cancel_motion();
        controller.cancel_camera_transition();
    }
    frame
}
#[derive(Clone)]
pub struct BoardWindowRequest {
    pub context: BoardContext,
    pub generation: u64,
    pub bounds: BoardSpatialBounds,
    pub cursor: Option<BoardSpatialCursor>,
    pub limit: usize,
}
#[derive(Clone, Copy)]
pub struct BoardFitRequest {
    pub context: BoardContext,
    intent: u64,
}
pub struct OverviewHit {
    pub bounds: BoardSpatialBounds,
    pub count: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum WindowPhase {
    Loading,
    Complete,
}
struct SessionActivation {
    id: Uuid,
    acknowledged: bool,
}
pub struct BoardWindow {
    pub context: BoardContext,
    pub nodes: Vec<BoardViewportNode>,
    pub overview: Option<BoardOverview>,
    pub error: bool,
    pub truncated: bool,
    pub deleted: bool,
    session_activation: Option<SessionActivation>,
    pub session_tracking: Option<crate::board_session_tracking::Tracking>,
    generation: u64,
    bounds: Option<BoardSpatialBounds>,
    cursor: Option<BoardSpatialCursor>,
    pending: Option<u64>,
    phase: WindowPhase,
    requested_previews: HashSet<(Uuid, Uuid, u64, u16)>,
    fit_intent: u64,
    fit_refresh: Option<u64>,
}
impl BoardWindow {
    pub fn new(context: BoardContext) -> Self {
        Self {
            context,
            nodes: Vec::new(),
            overview: None,
            error: false,
            truncated: false,
            deleted: false,
            session_activation: None,
            session_tracking: None,
            generation: 0,
            bounds: None,
            cursor: None,
            pending: None,
            phase: WindowPhase::Loading,
            requested_previews: HashSet::new(),
            fit_intent: 0,
            fit_refresh: None,
        }
    }
    pub fn set_revision(&mut self, revision: u64, deleted: bool) {
        if revision < self.context.revision {
            return;
        }
        self.context.revision = revision;
        self.deleted = deleted;
        self.refresh();
        self.nodes.clear();
        self.overview = None;
        self.requested_previews.clear();
        if deleted {
            self.phase = WindowPhase::Complete;
            self.error = true;
        }
    }
    pub const fn set_session_activation(&mut self, id: Uuid) {
        self.session_activation = Some(SessionActivation {
            id,
            acknowledged: false,
        });
        self.session_tracking = Some(crate::board_session_tracking::Tracking::new(id));
    }
    pub fn observe_session_camera(&mut self, camera: Camera) {
        if let Some(tracking) = self.session_tracking.as_mut() {
            tracking.observe_camera([camera.world_center.x, camera.world_center.y, camera.log2_zoom]);
        }
    }
    pub fn acknowledge_session_capture(
        &mut self,
        captured: crate::board_session_tracking::CaptureStamp,
        camera: Camera,
    ) -> Result<bool, String> {
        // Publication may follow camera input whose presentation failed. Observe the current
        // native state before acknowledging the older capture, without relying on a rendered frame.
        self.observe_session_camera(camera);
        self.session_tracking.as_mut().map_or(Ok(false), |tracking| {
            tracking.acknowledge(captured).map_err(str::to_owned)
        })
    }
    pub fn needs_session_activation(&self, id: Uuid) -> Result<bool, String> {
        if self.context.id != id || self.deleted {
            return Ok(true);
        }
        if self
            .session_activation
            .as_ref()
            .is_some_and(|activation| !activation.acknowledged)
        {
            return Err("native activation checkpoint must be reconciled first".into());
        }
        Ok(false)
    }
    pub fn acknowledge_session_activation(&mut self, id: Uuid) -> Result<(), String> {
        let activation = self
            .session_activation
            .as_mut()
            .filter(|activation| activation.id == id)
            .ok_or("native activation checkpoint belongs to another installation")?;
        // Keep the identity: publication may have succeeded before registry acknowledgement failed.
        activation.acknowledged = true;
        Ok(())
    }
    pub fn acknowledge_camera_revision(
        &mut self,
        saved: BoardContext,
        revision: u64,
        proof: Option<catalog_store::BoardCameraRevision>,
    ) -> bool {
        if self.context != saved || self.deleted || revision < saved.revision {
            return false;
        }
        if revision == saved.revision {
            return true;
        }
        let Some(proof) = proof.filter(|proof| proof.matches(saved.id, saved.revision, revision)) else {
            return false;
        };
        let cursor = match &self.cursor {
            Some(cursor) => {
                let Some(next) = cursor.after_camera_save(proof) else {
                    return false;
                };
                Some(next)
            }
            None => None,
        };
        // Geometry and resource identities did not change. Retain accepted pages and their
        // continuation, while the exact-context fence rejects any response already in flight.
        self.context.revision = revision;
        self.cursor = cursor;
        self.pending = None;
        if let Some(overview) = self.overview.as_mut().filter(|o| o.revision == saved.revision) {
            overview.revision = revision;
        }
        true
    }
    pub const fn refresh(&mut self) {
        self.bounds = None;
        self.pending = None;
        self.error = false;
        self.phase = WindowPhase::Loading;
    }
    pub fn scene_is_current(&self, id: Uuid, revision: u64, generation: u64) -> bool {
        self.context.id == id
            && self.context.revision == revision
            && self.context.scope_generation == generation
            && !self.deleted
    }
    pub fn rescope(&mut self, context: BoardContext) {
        let unchanged =
            !self.error && self.scene_is_current(context.id, context.revision, self.context.scope_generation);
        if unchanged && self.context == context {
            return;
        }
        self.context = context;
        if unchanged {
            // Retain accepted pages; only the in-flight page belongs to the old request.
            self.pending = None;
        } else {
            self.nodes.clear();
            self.overview = None;
            self.requested_previews.clear();
            self.refresh();
        }
    }
    pub const fn resume_scope_after_failed_open(&mut self, generation: u64) {
        self.context.scope_generation = generation;
        self.refresh();
    }
    pub const fn begin_fit(&mut self) -> BoardFitRequest {
        self.interrupt_fit();
        BoardFitRequest {
            context: self.context,
            intent: self.fit_intent,
        }
    }
    pub const fn interrupt_fit(&mut self) {
        self.fit_intent = self.fit_intent.wrapping_add(1);
        self.fit_refresh = None;
    }
    pub const fn note_fit_input(&mut self, event: ViewportInputEvent, dragging: bool) {
        if matches!(
            event,
            ViewportInputEvent::PointerDown { .. }
                | ViewportInputEvent::ScrollPan { .. }
                | ViewportInputEvent::Zoom { .. }
        ) || (dragging
            && matches!(
                event,
                ViewportInputEvent::PointerMove { .. } | ViewportInputEvent::PointerUp
            ))
        {
            self.interrupt_fit();
        }
    }
    pub fn accepts_fit(&self, request: BoardFitRequest) -> bool {
        !self.deleted && self.context == request.context && self.fit_intent == request.intent
    }
    pub fn mark_fit_applied(&mut self, request: BoardFitRequest) {
        if self.accepts_fit(request) {
            self.fit_refresh = Some(request.intent);
        }
    }
    pub const fn prepare_fit_window(&mut self, animating: bool) {
        if !animating && self.fit_refresh.is_some() {
            self.fit_refresh = None;
            self.refresh();
        }
    }
    pub fn request(&mut self, camera: Camera) -> Option<BoardWindowRequest> {
        if self.deleted {
            return None;
        }
        let visible = camera.world_bounds();
        if !self
            .bounds
            .is_some_and(|bounds| covers(bounds, visible) && !too_wide(bounds, visible))
        {
            self.generation = self.generation.wrapping_add(1);
            self.bounds = Some(bounds(camera.overscan_world_bounds(1.75)));
            self.cursor = None;
            self.pending = None;
            self.phase = WindowPhase::Loading;
            self.error = false;
            self.truncated = false;
            self.nodes.clear();
            self.requested_previews.clear();
        }
        if matches!(self.phase, WindowPhase::Complete) || self.pending == Some(self.generation) {
            return None;
        }
        self.pending = Some(self.generation);
        Some(BoardWindowRequest {
            context: self.context,
            generation: self.generation,
            bounds: self.bounds?,
            cursor: self.cursor.clone(),
            limit: (MAX_BOARD_RESIDENT_NODES - self.nodes.len()).min(256),
        })
    }
    pub fn accepts(&self, request: &BoardWindowRequest) -> bool {
        self.context == request.context
            && self.generation == request.generation
            && self.pending == Some(request.generation)
            && self.bounds == Some(request.bounds)
    }
    pub fn accept(&mut self, request: &BoardWindowRequest, page: BoardViewportPage) -> bool {
        if !self.accepts(request)
            || page.revision != self.context.revision
            || page.nodes.len() > request.limit
        {
            return false;
        }
        self.nodes.extend(page.nodes);
        self.nodes
            .sort_by_key(|node| (node.node.z_order, node.node.id.uuid()));
        self.nodes.dedup_by_key(|node| node.node.id);
        self.cursor = page.next;
        self.pending = None;
        self.truncated = self.cursor.is_some() && self.nodes.len() >= MAX_BOARD_RESIDENT_NODES;
        self.phase = if self.cursor.is_none() || self.truncated {
            WindowPhase::Complete
        } else {
            WindowPhase::Loading
        };
        true
    }
    pub fn fail(&mut self, request: &BoardWindowRequest) -> bool {
        if !self.accepts(request) {
            return false;
        }
        self.pending = None;
        self.error = true;
        self.phase = WindowPhase::Complete;
        true
    }
    pub fn preview_resources(&self, camera: Camera) -> Vec<(BoardViewportResource, u16)> {
        let mut nodes = self
            .nodes
            .iter()
            .filter_map(|row| row.resource.as_ref().map(|resource| (&row.node, resource)))
            .collect::<Vec<_>>();
        nodes.sort_by(|(a, _), (b, _)| {
            distance(a, camera)
                .total_cmp(&distance(b, camera))
                .then_with(|| a.id.uuid().cmp(&b.id.uuid()))
        });
        let mut seen = HashSet::new();
        nodes
            .into_iter()
            .filter(|(_, resource)| seen.insert((resource.asset_id, resource.location_key)))
            .take(64)
            .map(|(node, resource)| {
                let pixel_edge = node.transform.rect.width.max(node.transform.rect.height)
                    * camera.zoom()
                    * f64::from(camera.dpi_scale);
                (resource.clone(), if pixel_edge > 160.0 { 640 } else { 160 })
            })
            .collect()
    }
    pub fn overview_region_at(&self, camera: Camera, point: glam::Vec2) -> Option<OverviewHit> {
        if !point.is_finite()
            || point.x < 0.0
            || point.y < 0.0
            || point.x > camera.viewport_px.x
            || point.y > camera.viewport_px.y
        {
            return None;
        }
        let overview = self.overview.as_ref()?;
        overview
            .cells
            .iter()
            .filter(|cell| {
                cell.count > 1
                    || cell.non_image_count > 0
                    || overview.visible_nodes > 1024
                    || cell.maximum_edge * camera.zoom() < 8.0
            })
            .filter_map(|cell| {
                let screen = camera.world_to_screen(glam::DVec2::from_array(cell.center));
                let distance = screen.distance(point);
                let radius = overview_radius_css(cell.count);
                (distance <= radius + 4.0).then_some(OverviewHit {
                    bounds: cell.bounds,
                    count: cell.count,
                })
            })
            .reduce(|mut region, hit| {
                region.count += hit.count;
                region.bounds.min_x = region.bounds.min_x.min(hit.bounds.min_x);
                region.bounds.max_x = region.bounds.max_x.max(hit.bounds.max_x);
                region.bounds.min_y = region.bounds.min_y.min(hit.bounds.min_y);
                region.bounds.max_y = region.bounds.max_y.max(hit.bounds.max_y);
                region
            })
    }
    pub fn take_preview_requests(&mut self, camera: Camera) -> Vec<(BoardViewportResource, u16)> {
        let resources = self.preview_resources(camera);
        let keys = resources
            .iter()
            .map(|(resource, lod)| {
                (
                    resource.asset_id,
                    resource.location_key,
                    resource.geometry_revision,
                    *lod,
                )
            })
            .collect::<HashSet<_>>();
        self.requested_previews.retain(|key| keys.contains(key));
        resources
            .into_iter()
            .filter(|(resource, lod)| {
                self.requested_previews.insert((
                    resource.asset_id,
                    resource.location_key,
                    resource.geometry_revision,
                    *lod,
                ))
            })
            .collect()
    }
    pub const fn loading(&self) -> bool {
        matches!(self.phase, WindowPhase::Loading) || self.fit_refresh.is_some()
    }
}
const fn bounds(rect: WorldRect) -> BoardSpatialBounds {
    BoardSpatialBounds {
        min_x: rect.min_x,
        max_x: rect.max_x,
        min_y: rect.min_y,
        max_y: rect.max_y,
    }
}
fn covers(bounds: BoardSpatialBounds, rect: WorldRect) -> bool {
    bounds.min_x <= rect.min_x
        && bounds.max_x >= rect.max_x
        && bounds.min_y <= rect.min_y
        && bounds.max_y >= rect.max_y
}
fn too_wide(bounds: BoardSpatialBounds, rect: WorldRect) -> bool {
    (bounds.max_x - bounds.min_x) > 4.0 * (rect.max_x - rect.min_x)
        || (bounds.max_y - bounds.min_y) > 4.0 * (rect.max_y - rect.min_y)
}

fn distance(node: &catalog_store::BoardNode, camera: Camera) -> f64 {
    let rect = node.transform.rect;
    (rect.width.mul_add(0.5, rect.x) - camera.world_center.x)
        .hypot(rect.height.mul_add(0.5, rect.y) - camera.world_center.y)
}
#[allow(
    clippy::cast_possible_truncation,
    reason = "bounded 2..6 CSS pixel radius is rendered and picked as f32"
)]
pub fn overview_radius_css(count: u32) -> f32 {
    2.0 + (f64::from(count.max(1)).log2() * 0.35).min(4.0) as f32
}

#[cfg(test)]
#[path = "viewport-camera-ack-bench.rs"]
mod camera_ack_bench;
#[cfg(test)]
#[path = "viewport-camera-ack-tests.rs"]
mod camera_ack_tests;
#[cfg(test)]
#[path = "viewport-overview-hit-tests.rs"]
mod overview_hit_tests;
#[cfg(test)]
#[path = "viewport-board-pan-tests.rs"]
mod pan_tests;
#[cfg(test)]
#[path = "viewport-board-runtime-tests.rs"]
mod tests;
#[cfg(test)]
#[path = "viewport-board-window-bench.rs"]
mod window_bench;
