//! Native direct manipulation. The chrome sends pointer coordinates and a scope, never rectangles.
use super::{
    ViewportHost,
    board::{BoardSelectionAction, BoardSelectionRequest},
};
use crate::viewport_board_runtime::BoardContext;
use catalog_store::{BoardNodeId, BoardSelectionSnapshot, BoardSelectionToken};
use glam::{DVec2, Vec2};
use uuid::Uuid;
use viewport_engine::{SelectionResize, ViewportInputEvent};

pub struct GestureCandidate {
    pub selection: BoardSelectionRequest,
    pub anchor: Option<BoardNodeId>,
    resize: Option<SelectionResize>,
    pub interaction: Uuid,
    pub point: Vec2,
}
#[derive(Clone)]
pub struct MoveGesture {
    pub interaction: Uuid,
    pub context: BoardContext,
    pub epoch: u64,
    pub token: BoardSelectionToken,
    pub delta: DVec2,
    pub resize: Option<ResizeEdit>,
    pub step: Option<crate::viewport_board_scale::ScaleDirection>,
    pub selected_active: Option<BoardNodeId>,
    start_px: Vec2,
    start_world: DVec2,
    request: Option<BoardSelectionRequest>,
    snapshot: BoardSelectionSnapshot,
    origins: Vec<(u128, [f64; 4])>,
    active: bool,
}
#[derive(Clone)]
pub struct ResizeEdit {
    pub anchor: DVec2,
    pub factor: f64,
    grip: SelectionResize,
}
impl MoveGesture {
    fn preview_rects(&mut self, point: DVec2) -> Result<Vec<(u128, [f64; 4])>, String> {
        self.delta = point - self.start_world;
        if let Some(resize) = &mut self.resize {
            resize.factor = resize.grip.factor(point).ok_or("invalid resize point")?;
            if resize.factor.to_bits() == 1.0_f64.to_bits() {
                return Ok(self.origins.clone());
            }
            let scale = catalog_store::BoardScale::new(resize.anchor.to_array(), resize.factor)
                .map_err(|e| e.to_string())?;
            self.origins
                .iter()
                .map(|(key, r)| {
                    let rect = scale
                        .apply(
                            catalog_store::CanvasRect::new(r[0], r[1], r[2], r[3])
                                .map_err(|e| e.to_string())?,
                        )
                        .map_err(|e| e.to_string())?;
                    Ok((*key, [rect.x, rect.y, rect.width, rect.height]))
                })
                .collect()
        } else {
            Ok(self
                .origins
                .iter()
                .map(|(key, r)| (*key, [r[0] + self.delta.x, r[1] + self.delta.y, r[2], r[3]]))
                .collect())
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EditStatus {
    Idle,
    Committing,
}
pub enum BoardGesture {
    Pan {
        interaction: Uuid,
        context: BoardContext,
    },
    Move(Box<MoveGesture>),
    Marquee(Box<super::board_marquee::MarqueeGesture>),
}
impl ViewportHost {
    pub fn board_gesture_context(&self) -> Option<BoardContext> {
        self.board_content
            .as_ref()
            .filter(|b| !b.deleted)
            .map(|b| b.context)
    }
    pub fn check_board_gesture_context(&self, context: BoardContext) -> Result<(), String> {
        if self.board_gesture_context() != Some(context) {
            return Err("document gesture scope changed".into());
        }
        Ok(())
    }
    pub fn freeze_board_departure(&mut self) {
        self.cancel_board_gesture();
        self.controller.cancel_camera_transition();
        self.observe_board_session_camera();
        if let Some(board) = &mut self.board_content {
            board.interrupt_fit();
        }
    }
    pub fn retire_board_scene(&mut self) {
        if self.board_gesture.is_some() {
            self.cancel_board_gesture();
        }
        self.controller.set_zoom_limits([-8.0, 8.0]);
        self.board_content = None;
        self.session_stream_input = None;
        self.signal_session_change();
        self.refresh_note_contents();
        self.prepare_note_text();
        self.renderer.clear_overview();
    }
    pub fn board_gesture_identity(&self) -> Option<Uuid> {
        self.board_gesture.as_ref().map(|g| match g {
            BoardGesture::Pan { interaction, .. } => *interaction,
            BoardGesture::Move(g) => g.interaction,
            BoardGesture::Marquee(g) => g.request.interaction,
        })
    }
    pub fn cancel_board_gesture(&mut self) {
        if matches!(self.board_gesture, Some(BoardGesture::Marquee(_))) {
            self.board_edit_status = EditStatus::Idle;
        }
        self.renderer.clear_marquee();
        if let Some(BoardGesture::Move(gesture)) = self.board_gesture.take() {
            self.renderer
                .update_canvas_rects_batch(&self.queue, &gesture.origins);
            if let Some(board) = &mut self.board_content {
                board.refresh();
            }
        }
        self.controller.cancel_motion();
        self.observe_board_session_camera();
        if let Some(notify) = &self.board_notify {
            notify.notify_one();
        }
    }
    pub fn prepare_board_gesture(
        &mut self,
        context: BoardContext,
        interaction: Uuid,
        point: Vec2,
        pan: bool,
        selection_mode: catalog_store::BoardMarqueeMode,
    ) -> Result<Option<GestureCandidate>, String> {
        self.check_board_gesture_context(context)?;
        if !point.is_finite()
            || point.x < 0.0
            || point.y < 0.0
            || point.x > self.controller.camera.viewport_px.x
            || point.y > self.controller.camera.viewport_px.y
        {
            return Err("invalid document gesture point".into());
        }
        if self.board_edit_status == EditStatus::Committing {
            return Err("document gesture commit pending".into());
        }
        self.cancel_board_gesture();
        self.board_marquee_completion = None;
        if !pan && let Some(resize) = self.board_resize_grip(point) {
            let selection =
                self.board_selection_request(context.id, context.revision, BoardSelectionAction::Read)?;
            return Ok(Some(GestureCandidate {
                selection,
                anchor: None,
                resize: Some(resize),
                interaction,
                point,
            }));
        }
        let picked = self
            .renderer
            .hit_test(self.controller.camera.screen_to_world(point).to_array())
            .and_then(|key| self.scene_item_ids.get(&key))
            .and_then(|id| Uuid::parse_str(id).ok())
            .and_then(|id| BoardNodeId::new(id).ok());
        let Some(anchor) = picked.filter(|_| !pan) else {
            if !pan {
                let selection =
                    self.board_selection_request(context.id, context.revision, BoardSelectionAction::Read)?;
                self.begin_board_marquee(selection, interaction, point, selection_mode)?;
                return Ok(None);
            }
            self.controller.apply(ViewportInputEvent::PointerDown {
                x: point.x,
                y: point.y,
            });
            self.observe_board_session_camera();
            self.board_gesture = Some(BoardGesture::Pan { interaction, context });
            return Ok(None);
        };
        let selected = self
            .board_selections
            .get(&context.id)
            .is_some_and(|s| s.token.contains(anchor));
        let action = if selected {
            BoardSelectionAction::Read
        } else {
            BoardSelectionAction::Point { point, toggle: false }
        };
        let mut selection = self.board_selection_request(context.id, context.revision, action)?;
        selection.active = Some(anchor);
        Ok(Some(GestureCandidate {
            selection,
            anchor: Some(anchor),
            resize: None,
            interaction,
            point,
        }))
    }
    pub fn board_scale_request(&mut self, context: BoardContext) -> Result<BoardSelectionRequest, String> {
        self.check_board_gesture_context(context)?;
        if self.board_gesture.is_some() || self.board_edit_status == EditStatus::Committing {
            return Err("document pointer gesture is active".into());
        }
        self.board_selection_request(context.id, context.revision, BoardSelectionAction::Read)
    }
    pub fn install_board_scale_step(
        &mut self,
        request: BoardSelectionRequest,
        snapshot: BoardSelectionSnapshot,
        targets: Vec<BoardNodeId>,
        interaction: Uuid,
        direction: crate::viewport_board_scale::ScaleDirection,
    ) -> Result<Box<MoveGesture>, String> {
        self.check_board_gesture_context(request.context)?;
        if self.board_gesture.is_some()
            || self.board_edit_status == EditStatus::Committing
            || !self.board_selection_epoch_matches(request.context.id, request.epoch)
        {
            return Err("document scale selection changed".into());
        }
        let bounds = snapshot
            .bounds
            .ok_or("select an editable occurrence before resizing")?;
        if targets.is_empty() {
            return Err("selection has no unlocked occurrences".into());
        }
        let anchor = DVec2::new(
            (bounds.min_x + bounds.max_x) * 0.5,
            (bounds.min_y + bounds.max_y) * 0.5,
        );
        let scale = catalog_store::BoardScale::new(anchor.to_array(), direction.factor())
            .map_err(|e| e.to_string())?;
        let ids = targets
            .into_iter()
            .map(BoardNodeId::uuid)
            .collect::<std::collections::HashSet<_>>();
        let origins = self
            .scene_item_ids
            .iter()
            .filter_map(|(key, id)| {
                Uuid::parse_str(id)
                    .ok()
                    .filter(|id| ids.contains(id))
                    .and_then(|_| self.renderer.asset_rect(*key))
                    .map(|rect| (*key, rect))
            })
            .collect::<Vec<_>>();
        let resized = origins
            .iter()
            .map(|(key, r)| {
                let rect = scale
                    .apply(catalog_store::CanvasRect::new(r[0], r[1], r[2], r[3]).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                Ok((*key, [rect.x, rect.y, rect.width, rect.height]))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let selected_active = request.active;
        let context = request.context;
        let token = request.token.clone();
        let grip = SelectionResize::new(
            [bounds.min_x, bounds.min_y, bounds.max_x, bounds.max_y],
            3,
            anchor,
        )
        .ok_or("invalid scale bounds")?;
        self.apply_board_selection(request, snapshot)?;
        if !self.renderer.update_canvas_rects_batch(&self.queue, &resized) {
            return Err("document scale targets left scene".into());
        }
        self.controller.cancel_motion();
        self.board_edit_status = EditStatus::Committing;
        let mut preview = bounds;
        preview.min_x = (bounds.min_x - anchor.x).mul_add(direction.factor(), anchor.x);
        preview.max_x = (bounds.max_x - anchor.x).mul_add(direction.factor(), anchor.x);
        preview.min_y = (bounds.min_y - anchor.y).mul_add(direction.factor(), anchor.y);
        preview.max_y = (bounds.max_y - anchor.y).mul_add(direction.factor(), anchor.y);
        self.board_step_bounds = Some((context, preview));
        let gesture = Box::new(MoveGesture {
            interaction,
            context,
            epoch: self.board_selected_fit(context.id).1,
            token,
            delta: DVec2::ZERO,
            resize: Some(ResizeEdit {
                anchor,
                factor: direction.factor(),
                grip,
            }),
            step: Some(direction),
            selected_active,
            start_px: Vec2::ZERO,
            start_world: DVec2::ZERO,
            request: None,
            snapshot,
            origins,
            active: true,
        });
        // The semantic step is ready for the writer; presentation failure cannot lose its envelope.
        Ok(gesture)
    }
    pub fn install_board_gesture(
        &mut self,
        candidate: GestureCandidate,
        snapshot: BoardSelectionSnapshot,
        targets: Vec<BoardNodeId>,
    ) -> Result<(), String> {
        self.check_board_gesture_context(candidate.selection.context)?;
        if !self.board_selection_epoch_matches(candidate.selection.context.id, candidate.selection.epoch) {
            return Err("document gesture selection changed".into());
        }
        let ids = targets
            .into_iter()
            .map(BoardNodeId::uuid)
            .collect::<std::collections::HashSet<_>>();
        if ids.is_empty()
            || candidate
                .anchor
                .is_some_and(|anchor| !ids.contains(&anchor.uuid()))
        {
            self.controller.apply(ViewportInputEvent::PointerDown {
                x: candidate.point.x,
                y: candidate.point.y,
            });
            self.observe_board_session_camera();
            self.board_gesture = Some(BoardGesture::Pan {
                interaction: candidate.interaction,
                context: candidate.selection.context,
            });
            return Ok(());
        }
        let origins = self
            .scene_item_ids
            .iter()
            .filter_map(|(key, id)| {
                Uuid::parse_str(id)
                    .ok()
                    .filter(|id| ids.contains(id))
                    .and_then(|_| self.renderer.asset_rect(*key))
                    .map(|rect| (*key, rect))
            })
            .collect::<Vec<_>>();
        let selected_active = candidate.selection.active;
        let context = candidate.selection.context;
        let epoch = candidate.selection.epoch;
        let token = candidate.selection.token.clone();
        self.controller.cancel_motion();
        self.board_gesture = Some(BoardGesture::Move(Box::new(MoveGesture {
            interaction: candidate.interaction,
            context,
            epoch,
            token,
            delta: DVec2::ZERO,
            resize: candidate.resize.map(|grip| ResizeEdit {
                anchor: grip.anchor,
                factor: 1.0,
                grip,
            }),
            step: None,
            selected_active,
            start_px: candidate.point,
            start_world: self.controller.camera.screen_to_world(candidate.point),
            request: Some(candidate.selection),
            snapshot,
            origins,
            active: false,
        })));
        self.observe_board_session_camera();
        Ok(())
    }
    pub fn update_board_gesture(
        &mut self,
        interaction: Uuid,
        point: Vec2,
        dt_ms: f32,
    ) -> Result<bool, String> {
        if !point.is_finite() {
            return Err("invalid document gesture point".into());
        }
        if self.board_gesture_identity().is_some_and(|id| id != interaction) {
            return Err("document gesture identity changed".into());
        }
        let Some(gesture) = self.board_gesture.take() else {
            return Ok(false);
        };
        match gesture {
            BoardGesture::Marquee(mut marquee) => {
                let selection = &marquee.request.selection;
                if self.check_board_gesture_context(selection.context).is_err()
                    || !self.board_selection_epoch_matches(selection.context.id, selection.epoch)
                {
                    self.renderer.clear_marquee();
                    self.board_edit_status = EditStatus::Idle;
                    self.observe_board_session_camera();
                    return Err("document marquee was superseded".into());
                }
                let bounds = marquee.update(point, self.controller.camera.screen_to_world(point));
                self.board_gesture = Some(BoardGesture::Marquee(marquee));
                let bounds = bounds?;
                self.renderer.set_marquee(&self.queue, bounds)?;
                Ok(bounds.is_some())
            }
            BoardGesture::Pan {
                interaction: id,
                context,
            } => {
                let current = self.board_gesture_context();
                let result = crate::viewport_board_runtime::apply_board_pan_input(
                    &mut self.controller,
                    current,
                    context,
                    ViewportInputEvent::PointerMove {
                        x: point.x,
                        y: point.y,
                        dt_ms,
                    },
                );
                self.observe_board_session_camera();
                result?;
                self.board_gesture = Some(BoardGesture::Pan {
                    interaction: id,
                    context,
                });
                Ok(true)
            }
            BoardGesture::Move(mut move_gesture) => {
                if move_gesture.interaction != interaction
                    || self.check_board_gesture_context(move_gesture.context).is_err()
                    || !self.board_selection_epoch_matches(move_gesture.context.id, move_gesture.epoch)
                {
                    self.renderer
                        .update_canvas_rects_batch(&self.queue, &move_gesture.origins);
                    self.finish_board_edit();
                    return Err("document gesture was superseded".into());
                }
                if !move_gesture.active && point.distance(move_gesture.start_px) >= 4.0 {
                    if let Some(request) = move_gesture.request.take() {
                        self.apply_board_selection(request, move_gesture.snapshot)?;
                    }
                    move_gesture.epoch = self.board_selected_fit(move_gesture.context.id).1;
                    move_gesture.active = true;
                }
                if move_gesture.active {
                    let updates =
                        match move_gesture.preview_rects(self.controller.camera.screen_to_world(point)) {
                            Ok(updates) => updates,
                            Err(error) => {
                                self.renderer
                                    .update_canvas_rects_batch(&self.queue, &move_gesture.origins);
                                self.finish_board_edit();
                                return Err(error);
                            }
                        };
                    if !self.renderer.update_canvas_rects_batch(&self.queue, &updates) {
                        self.renderer
                            .update_canvas_rects_batch(&self.queue, &move_gesture.origins);
                        self.finish_board_edit();
                        return Err("document gesture target left the scene".into());
                    }
                }
                let active = move_gesture.active;
                self.board_gesture = Some(BoardGesture::Move(move_gesture));
                Ok(active)
            }
        }
    }
    pub fn finish_board_gesture(&mut self, interaction: Uuid) -> Result<Option<Box<MoveGesture>>, String> {
        if self.board_gesture_identity().is_some_and(|id| id != interaction) {
            return Err("document gesture identity changed".into());
        }
        let Some(gesture) = self.board_gesture.take() else {
            return Ok(None);
        };
        match gesture {
            BoardGesture::Marquee(gesture) => {
                self.board_gesture = Some(BoardGesture::Marquee(gesture));
                Err("document marquee must finish through selection".into())
            }
            BoardGesture::Pan {
                interaction: _,
                context,
            } => {
                let current = self.board_gesture_context();
                let result = crate::viewport_board_runtime::apply_board_pan_input(
                    &mut self.controller,
                    current,
                    context,
                    ViewportInputEvent::PointerUp,
                );
                self.observe_board_session_camera();
                result?;
                Ok(None)
            }
            BoardGesture::Move(gesture) => {
                if gesture.interaction != interaction
                    || self.check_board_gesture_context(gesture.context).is_err()
                    || !self.board_selection_epoch_matches(gesture.context.id, gesture.epoch)
                {
                    self.renderer
                        .update_canvas_rects_batch(&self.queue, &gesture.origins);
                    self.finish_board_edit();
                    return Err("document gesture was superseded".into());
                }
                let changed = gesture.resize.as_ref().map_or_else(
                    || gesture.delta.length_squared() != 0.0,
                    |r| r.factor.to_bits() != 1.0_f64.to_bits(),
                );
                if !gesture.active || !changed {
                    self.renderer
                        .update_canvas_rects_batch(&self.queue, &gesture.origins);
                    self.finish_board_edit();
                    return Ok(None);
                }
                self.board_edit_status = EditStatus::Committing;
                Ok(Some(gesture))
            }
        }
    }
    pub fn restore_board_gesture_preview(&mut self, gesture: &MoveGesture) {
        self.board_edit_status = EditStatus::Idle;
        self.board_step_bounds = None;
        if self.board_gesture_context() == Some(gesture.context) {
            self.renderer
                .update_canvas_rects_batch(&self.queue, &gesture.origins);
        }
        self.observe_board_session_camera();
    }
    pub fn finish_board_edit(&mut self) {
        self.board_edit_status = EditStatus::Idle;
        self.board_step_bounds = None;
        if let Some(board) = &mut self.board_content {
            board.refresh();
        }
        self.observe_board_session_camera();
        if let Some(notify) = &self.board_notify {
            notify.notify_one();
        }
    }
    fn board_selection_bounds(&self) -> Option<catalog_store::BoardSpatialBounds> {
        let context = self.board_gesture_context()?;
        if let Some((scope, bounds)) = self.board_step_bounds
            && scope == context
        {
            return Some(bounds);
        }
        let snapshot = self.board_selections.get(&context.id)?.snapshot?;
        if snapshot.revision != context.revision {
            return None;
        }
        let mut bounds = snapshot.bounds?;
        if let Some(BoardGesture::Move(g)) = &self.board_gesture
            && g.active
        {
            if let Some(r) = &g.resize {
                bounds.min_x = (bounds.min_x - r.anchor.x).mul_add(r.factor, r.anchor.x);
                bounds.max_x = (bounds.max_x - r.anchor.x).mul_add(r.factor, r.anchor.x);
                bounds.min_y = (bounds.min_y - r.anchor.y).mul_add(r.factor, r.anchor.y);
                bounds.max_y = (bounds.max_y - r.anchor.y).mul_add(r.factor, r.anchor.y);
            } else {
                bounds.min_x += g.delta.x;
                bounds.max_x += g.delta.x;
                bounds.min_y += g.delta.y;
                bounds.max_y += g.delta.y;
            }
        }
        Some(bounds)
    }
    fn board_resize_corners(&self) -> Option<[[f64; 2]; 4]> {
        let b = self.board_selection_bounds()?;
        let zoom = self.controller.camera.zoom();
        if (b.max_x - b.min_x) * zoom < 8.0 && (b.max_y - b.min_y) * zoom < 8.0 {
            return None;
        }
        Some(SelectionResize::display_corners(
            [b.min_x, b.min_y, b.max_x, b.max_y],
            zoom,
        ))
    }
    #[cfg(feature = "e2e")]
    pub fn board_resize_screen_points(&self) -> Option<[[f32; 2]; 4]> {
        self.board_resize_corners().map(|corners| {
            corners.map(|c| {
                self.controller
                    .camera
                    .world_to_screen(DVec2::from_array(c))
                    .to_array()
            })
        })
    }
    fn board_resize_grip(&self, point: Vec2) -> Option<SelectionResize> {
        let b = self.board_selection_bounds()?;
        let corners = self.board_resize_corners()?;
        let index = corners.iter().position(|c| {
            self.controller
                .camera
                .world_to_screen(DVec2::from_array(*c))
                .distance(point)
                <= 10.0
        })?;
        SelectionResize::new(
            [b.min_x, b.min_y, b.max_x, b.max_y],
            index,
            self.controller.camera.screen_to_world(point),
        )
    }
    pub(super) fn update_board_resize_handles(&mut self) -> Result<(), String> {
        if let Some(corners) = self.board_resize_corners() {
            self.renderer
                .set_resize_handles(&self.queue, &corners)
                .map_err(String::from)
        } else {
            self.renderer
                .set_resize_handles(&self.queue, &[])
                .map_err(String::from)
        }
    }
    pub fn render_board_gesture(&mut self) -> Result<bool, String> {
        self.render_current()?;
        Ok(self.controller.is_animating())
    }
}
