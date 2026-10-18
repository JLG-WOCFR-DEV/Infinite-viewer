use super::{DVec2, LayoutMode, ViewportHost, ViewportScenePayload, ViewportSyncResult};
use crate::viewport_board_runtime::{BoardContext, BoardFitRequest, BoardWindow, BoardWindowRequest};
use catalog_store::{BoardCamera, BoardNodeKind, BoardViewportPage};
#[derive(Clone, Default)]
pub(super) struct BoardSelectionMemory {
    pub token: catalog_store::BoardSelectionToken,
    pub active: Option<catalog_store::BoardNodeId>,
    pub snapshot: Option<catalog_store::BoardSelectionSnapshot>,
    pub epoch: u64,
}
impl BoardSelectionMemory {
    pub(super) fn prepared(
        current: Option<&Self>,
        token: catalog_store::BoardSelectionToken,
        active: Option<catalog_store::BoardNodeId>,
        snapshot: catalog_store::BoardSelectionSnapshot,
    ) -> (Self, bool) {
        let changed = current.is_none_or(|s| s.token != token || s.active != active);
        let session_changed = changed
            && (current.is_some()
                || token != catalog_store::BoardSelectionToken::default()
                || active.is_some());
        let epoch = current.map_or(0, |s| s.epoch);
        (
            Self {
                token,
                active,
                snapshot: Some(snapshot),
                epoch: if changed { epoch.wrapping_add(1) } else { epoch },
            },
            session_changed,
        )
    }

    fn acknowledge_camera_revision(&mut self, board: uuid::Uuid, proof: catalog_store::BoardCameraRevision) {
        if let Some(snapshot) = self
            .snapshot
            .as_mut()
            .filter(|snapshot| proof.matches(board, snapshot.revision, proof.current()))
        {
            snapshot.revision = proof.current();
        }
    }
}

#[derive(Clone)]
pub struct BoardSelectionRequest {
    pub context: BoardContext,
    pub token: catalog_store::BoardSelectionToken,
    pub active: Option<catalog_store::BoardNodeId>,
    pub epoch: u64,
}
#[derive(Clone, Copy)]
pub enum BoardSelectionAction {
    Read,
    All,
    Clear,
    Point { point: glam::Vec2, toggle: bool },
}
impl ViewportHost {
    pub(super) fn set_renderer_scene(&mut self, assets: &[renderer_wgpu::SceneAsset]) -> Result<(), String> {
        if let Some(board) = &self.board_content {
            let visuals = board
                .nodes
                .iter()
                .filter_map(|row| {
                    let kind = match row.node.kind {
                        BoardNodeKind::Asset => return None,
                        BoardNodeKind::Note => renderer_wgpu::BoardVisualKind::Note,
                        BoardNodeKind::Group => renderer_wgpu::BoardVisualKind::Group,
                    };
                    Some((super::stable_asset_key(&row.node.id.uuid().to_string()), kind))
                })
                .collect::<Vec<_>>();
            self.renderer.set_board_scene(&self.queue, assets, &visuals)?;
        } else {
            self.renderer.set_scene(&self.queue, assets);
        }
        self.refresh_note_contents();
        Ok(())
    }

    pub fn board_selection_request(
        &mut self,
        id: uuid::Uuid,
        revision: u64,
        action: BoardSelectionAction,
    ) -> Result<BoardSelectionRequest, String> {
        if !matches!(action, BoardSelectionAction::Read) && self.board_gesture.is_some() {
            self.cancel_board_gesture();
        }
        let board = self
            .board_content
            .as_mut()
            .filter(|b| b.context.id == id && b.context.revision == revision && !b.deleted)
            .ok_or("document selection context is not active")?;
        let context = board.context;
        if !matches!(action, BoardSelectionAction::Read) {
            board.interrupt_fit();
        }
        let current = self.board_selections.get(&id).cloned().unwrap_or_default();
        let mut token = current.token;
        let mut active = current.active;
        match action {
            BoardSelectionAction::Read => {}
            BoardSelectionAction::All => token = catalog_store::BoardSelectionToken::all(),
            BoardSelectionAction::Clear => {
                token = catalog_store::BoardSelectionToken::default();
                active = None;
            }
            BoardSelectionAction::Point { point, toggle } => {
                if !point.is_finite()
                    || point.x < 0.0
                    || point.y < 0.0
                    || point.x > self.controller.camera.viewport_px.x
                    || point.y > self.controller.camera.viewport_px.y
                {
                    return Err("invalid document selection point".into());
                }
                let picked = self
                    .renderer
                    .hit_test(self.controller.camera.screen_to_world(point).to_array())
                    .and_then(|key| self.scene_item_ids.get(&key))
                    .map(|value| uuid::Uuid::parse_str(value))
                    .transpose()
                    .map_err(|e| e.to_string())?
                    .map(catalog_store::BoardNodeId::new)
                    .transpose()
                    .map_err(|e| e.to_string())?;
                token.point(picked, toggle).map_err(|e| e.to_string())?;
                active = picked.filter(|node| token.contains(*node));
            }
        }
        Ok(BoardSelectionRequest {
            context,
            token,
            active,
            epoch: current.epoch,
        })
    }
    pub fn apply_board_selection(
        &mut self,
        request: BoardSelectionRequest,
        snapshot: catalog_store::BoardSelectionSnapshot,
    ) -> Result<bool, String> {
        self.install_board_selection(request, snapshot)?;
        self.render_current()?;
        Ok(true)
    }
    pub(super) fn install_board_selection(
        &mut self,
        request: BoardSelectionRequest,
        snapshot: catalog_store::BoardSelectionSnapshot,
    ) -> Result<bool, String> {
        if snapshot.revision != request.context.revision {
            return Err("document selection snapshot changed revision".into());
        }
        if !self
            .board_content
            .as_ref()
            .is_some_and(|b| b.context == request.context && !b.deleted)
        {
            return Err("document selection active context changed".into());
        }
        if self
            .board_selections
            .get(&request.context.id)
            .map_or(0, |s| s.epoch)
            != request.epoch
        {
            return Err("document selection epoch changed".into());
        }
        let (memory, session_changed) = BoardSelectionMemory::prepared(
            self.board_selections.get(&request.context.id),
            request.token,
            request.active,
            snapshot,
        );
        self.board_selections.insert(request.context.id, memory);
        if session_changed
            && let Some(tracking) = self
                .board_content
                .as_mut()
                .and_then(|board| board.session_tracking.as_mut())
        {
            tracking.changed();
        }
        self.signal_session_change();
        self.refresh_board_selection();
        Ok(true)
    }
    fn refresh_board_selection(&mut self) {
        let Some(board) = &self.board_content else {
            return;
        };
        let Some(selection) = self.board_selections.get(&board.context.id) else {
            return;
        };
        let selected = self
            .scene_item_ids
            .iter()
            .filter_map(|(key, id)| {
                uuid::Uuid::parse_str(id)
                    .ok()
                    .and_then(|id| catalog_store::BoardNodeId::new(id).ok())
                    .filter(|id| selection.token.contains(*id))
                    .map(|_| *key)
            })
            .collect::<std::collections::HashSet<_>>();
        let active = selection
            .active
            .map(|id| super::stable_asset_key(&id.uuid().to_string()));
        for (key, node) in &mut self.scene_accessibility {
            node.selected = selected.contains(key);
            node.focused = Some(*key) == active;
        }
        self.renderer.set_scene_selection(&self.queue, &selected, active);
    }
    pub fn board_selection_state(
        &self,
        id: uuid::Uuid,
        revision: u64,
    ) -> Option<(usize, Option<uuid::Uuid>)> {
        let selection = self.board_selections.get(&id)?;
        let snapshot = selection.snapshot.filter(|s| s.revision == revision)?;
        Some((
            snapshot.count,
            snapshot
                .single_node
                .or_else(|| selection.active.filter(|id| selection.token.contains(*id)))
                .map(catalog_store::BoardNodeId::uuid),
        ))
    }
    pub fn board_selected_fit(&self, id: uuid::Uuid) -> (catalog_store::BoardSelectionToken, u64) {
        self.board_selections.get(&id).map_or_else(
            || (catalog_store::BoardSelectionToken::default(), 0),
            |s| (s.token.clone(), s.epoch),
        )
    }
    pub fn board_selection_epoch_matches(&self, id: uuid::Uuid, epoch: u64) -> bool {
        self.board_selections.get(&id).map_or(0, |s| s.epoch) == epoch
    }
    pub fn acknowledge_board_bookmark(
        &mut self,
        saved: BoardContext,
        receipt: crate::board_write_registry::CameraWriteReceipt,
    ) -> Result<(), String> {
        let board = self
            .board_content
            .as_mut()
            .ok_or("document is no longer active")?;
        if !board.acknowledge_camera_revision(saved, receipt.revision, receipt.proof) {
            // Keep ownership of the unresolved write; an unproven revision must not be
            // acknowledged by clearing its registry entry or relabelling resident geometry.
            return Err("document camera revision could not be acknowledged".into());
        }
        if let Some(proof) = receipt.proof
            && let Some(selection) = self.board_selections.get_mut(&saved.id)
        {
            selection.acknowledge_camera_revision(saved.id, proof);
        }
        if let Some(notify) = &self.board_notify {
            notify.notify_one();
        }
        Ok(())
    }
    pub fn set_board_notifier(&mut self, notify: std::sync::Arc<tokio::sync::Notify>) {
        self.board_notify = Some(notify);
    }
    pub fn open_board(
        &mut self,
        context: BoardContext,
        camera: BoardCamera,
        activation: Option<uuid::Uuid>,
    ) -> ViewportSyncResult {
        if self.board_gesture_context() != Some(context) && self.board_gesture.is_some() {
            self.cancel_board_gesture();
        }
        if let Some(board) = self
            .board_content
            .as_mut()
            .filter(|board| board.context.id == context.id && !board.deleted)
        {
            board.rescope(context);
            return self.sync_result();
        }
        self.controller.set_zoom_limits([-32.0, 32.0]);
        self.clear_layout_catalog();
        self.canvas_interaction = None;
        self.canvas_marquee = None;
        self.board_content = Some(BoardWindow::new(context));
        self.session_stream_input = None;
        if let Some(board) = self.board_content.as_mut()
            && let Some(activation) = activation
        {
            board.set_session_activation(activation);
        }
        self.last_payload.layout_mode = LayoutMode::Canvas;
        self.controller.center_on(DVec2::new(camera.x, camera.y));
        self.controller.camera.log2_zoom = camera.log2_zoom;
        self.observe_board_session_camera();
        self.renderer.set_layout(&self.queue, LayoutMode::Canvas, 1);
        self.renderer.set_scene(&self.queue, &[]);
        self.renderer.clear_overview();
        self.sync_result()
    }
    pub fn update_board_revision(
        &mut self,
        id: uuid::Uuid,
        revision: u64,
        deleted: bool,
    ) -> Result<(), String> {
        if self.board_gesture.is_some() {
            self.cancel_board_gesture();
        }
        let Some(board) = self
            .board_content
            .as_mut()
            .filter(|board| board.context.id == id && revision >= board.context.revision)
        else {
            return Ok(());
        };
        board.set_revision(revision, deleted);
        self.clear_board_scene();
        self.render_current()?;
        Ok(())
    }
    pub(super) fn clear_board_scene(&mut self) {
        self.scene_item_ids.clear();
        self.scene_preview.clear();
        self.scene_accessibility.clear();
        self.resource_bindings = crate::viewport_resources::ResidentResourceBindings::from_scene(&[]);
        self.renderer.set_scene(&self.queue, &[]);
        self.renderer.clear_overview();
    }
    pub fn board_session_capture(
        &mut self,
    ) -> Result<Option<crate::viewport_session_checkpoint::Capture>, String> {
        self.observe_board_session_camera();
        let Some((context, camera)) = self.board_bookmark()? else {
            return Ok(None);
        };
        self.capture_board_session(context, camera).map(Some)
    }
    pub fn board_activation_capture(
        &self,
        context: BoardContext,
        camera: BoardCamera,
    ) -> Result<Option<crate::viewport_session_checkpoint::Capture>, String> {
        if let Some(board) = &self.board_content
            && !board.needs_session_activation(context.id)?
        {
            return Ok(None);
        }
        self.capture_board_session(context, camera).map(Some)
    }
    fn capture_board_session(
        &self,
        context: BoardContext,
        camera: BoardCamera,
    ) -> Result<crate::viewport_session_checkpoint::Capture, String> {
        let selection = self.board_selections.get(&context.id);
        let stamp = self
            .board_content
            .as_ref()
            .filter(|board| board.context.id == context.id)
            .and_then(|board| board.session_tracking.as_ref())
            .map(crate::board_session_tracking::Tracking::capture)
            .transpose()?;
        Ok(crate::viewport_session_checkpoint::Capture {
            context,
            camera,
            selection: selection.map(|memory| memory.token.clone()).unwrap_or_default(),
            active: selection.and_then(|memory| memory.active),
            stamp,
        })
    }
    pub(super) fn observe_board_session_camera(&mut self) {
        if let Some(board) = self.board_content.as_mut() {
            board.observe_session_camera(self.controller.camera);
        }
        self.signal_session_change();
    }
    pub fn acknowledge_board_session_capture(
        &mut self,
        board_id: uuid::Uuid,
        stamp: crate::board_session_tracking::CaptureStamp,
    ) -> Result<bool, String> {
        let result = self
            .board_content
            .as_mut()
            .filter(|board| board.context.id == board_id)
            .map_or(Ok(false), |board| {
                board.acknowledge_session_capture(stamp, self.controller.camera)
            });
        self.signal_session_change();
        result
    }
    pub fn acknowledge_board_activation(
        &mut self,
        board_id: uuid::Uuid,
        activation: uuid::Uuid,
    ) -> Result<(), String> {
        self.board_content
            .as_mut()
            .filter(|board| board.context.id == board_id)
            .ok_or("native activation board is unavailable")?
            .acknowledge_session_activation(activation)
    }
    pub fn board_bookmark(&self) -> Result<Option<(BoardContext, BoardCamera)>, String> {
        let Some(board) = &self.board_content else {
            return Ok(None);
        };
        if board.deleted {
            return Ok(None);
        }
        let camera = self.controller.camera;
        Ok(Some((
            board.context,
            BoardCamera::new(camera.world_center.x, camera.world_center.y, camera.log2_zoom)
                .map_err(|e| e.to_string())?,
        )))
    }
    pub fn board_request(&mut self) -> Option<BoardWindowRequest> {
        if self.board_edit_status == super::board_gesture::EditStatus::Committing
            || matches!(
                self.board_gesture,
                Some(super::board_gesture::BoardGesture::Move(_))
            )
        {
            return None;
        }
        let board = self.board_content.as_mut()?;
        board.prepare_fit_window(self.controller.transition_progress().is_some());
        board.request(self.controller.camera)
    }
    pub fn begin_board_fit(&mut self, id: uuid::Uuid, revision: u64) -> Result<BoardFitRequest, String> {
        let board = self
            .board_content
            .as_mut()
            .filter(|b| b.context.id == id && b.context.revision == revision && !b.deleted)
            .ok_or_else(|| "document fit context is not active".to_owned())?;
        Ok(board.begin_fit())
    }
    pub fn begin_overview_reveal(
        &mut self,
        id: uuid::Uuid,
        revision: u64,
        point: glam::Vec2,
    ) -> Result<Option<(BoardFitRequest, catalog_store::BoardSpatialBounds, u32)>, String> {
        let board = self
            .board_content
            .as_mut()
            .filter(|b| b.context.id == id && b.context.revision == revision && !b.deleted)
            .ok_or("document overview context is not active")?;
        let Some(cell) = board.overview_region_at(self.controller.camera, point) else {
            return Ok(None);
        };
        let bounds = cell.bounds;
        let count = cell.count;
        Ok(Some((board.begin_fit(), bounds, count)))
    }
    pub fn apply_board_fit(
        &mut self,
        request: BoardFitRequest,
        bounds: Option<catalog_store::BoardSpatialBounds>,
    ) -> bool {
        if !self
            .board_content
            .as_ref()
            .is_some_and(|b| b.accepts_fit(request))
        {
            return false;
        }
        let Some(bounds) = bounds else {
            return false;
        };
        let duration = Self::focus_transition_duration(self.last_payload.reduced_motion);
        self.controller.animate_spatial_fit(
            viewport_engine::WorldRect {
                min_x: bounds.min_x,
                max_x: bounds.max_x,
                min_y: bounds.min_y,
                max_y: bounds.max_y,
            },
            24.0,
            duration,
        );
        if let Some(board) = &mut self.board_content {
            board.mark_fit_applied(request);
        }
        self.observe_board_session_camera();
        true
    }
    pub const fn resume_board_scope_after_failed_open(&mut self, generation: u64) {
        if let Some(board) = self.board_content.as_mut() {
            board.resume_scope_after_failed_open(generation);
        }
    }
    pub fn install_board_page(
        &mut self,
        request: &BoardWindowRequest,
        page: BoardViewportPage,
        overview: Option<catalog_store::BoardOverview>,
    ) -> Result<bool, String> {
        if self.board_edit_status == super::board_gesture::EditStatus::Committing
            || matches!(
                self.board_gesture,
                Some(super::board_gesture::BoardGesture::Move(_))
            )
        {
            return Ok(false);
        }
        let Some(board) = &mut self.board_content else {
            return Ok(false);
        };
        if !board.accept(request, page) {
            return Ok(false);
        }
        if let Some(overview) = overview {
            if overview.revision != board.context.revision || overview.bounds != request.bounds {
                return Err("overview context mismatch".to_owned());
            }
            board.overview = Some(overview);
        }
        let color = match self.last_payload.theme {
            atlas_app::ThemeMode::Dark => [0.65, 0.65, 0.67, 0.85],
            atlas_app::ThemeMode::Light => [0.12, 0.12, 0.14, 0.90],
        };
        let marks = board.overview.as_ref().map_or_else(Vec::new, |overview| {
            overview
                .cells
                .iter()
                .map(|cell| renderer_wgpu::OverviewMark {
                    center: cell.center,
                    maximum_edge: cell.maximum_edge,
                    count: cell.count,
                    radius_css: crate::viewport_board_runtime::overview_radius_css(cell.count),
                    color,
                    force: overview.visible_nodes > 1024,
                })
                .collect()
        });
        self.renderer.set_overview(&self.queue, &marks)?;
        let assets = board
            .nodes
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let source = row.resource.as_ref();
                let crop = source.map_or([0.0, 0.0, 1.0, 1.0], |source| source.crop);
                let crop = row.node.transform.crop.map_or(crop, |node| {
                    [
                        node[0].mul_add(crop[2], crop[0]),
                        node[1].mul_add(crop[3], crop[1]),
                        node[2] * crop[2],
                        node[3] * crop[3],
                    ]
                });
                let rect = row.node.transform.rect;
                atlas_app::ViewportSceneAsset {
                    item_id: row.node.id.uuid().to_string(),
                    asset_id: row
                        .node
                        .asset_id
                        .unwrap_or_else(|| row.node.id.uuid())
                        .to_string(),
                    resource: source.map(|s| atlas_app::ViewportSceneResource {
                        root_id: s.root_id.to_string(),
                        location_key: s.location_key.to_string(),
                    }),
                    layout_index: index,
                    aspect_ratio: source.map_or(1.0, |s| {
                        s.width.unwrap_or(1) as f32 / s.height.unwrap_or(1).max(1) as f32
                    }),
                    quarter_turns: source.map_or(0, |s| s.quarter_turns),
                    straighten_degrees: source.map_or(0.0, |s| s.straighten_degrees as f32),
                    crop_rect: crop.map(|v| v as f32),
                    crop_editing: false,
                    crop_aspect_ratio: None,
                    canvas_rect: Some([rect.x, rect.y, rect.width, rect.height]),
                    canvas_rotation_degrees: row.node.transform.rotation_degrees,
                    selected: self
                        .board_selections
                        .get(&board.context.id)
                        .is_some_and(|s| s.token.contains(row.node.id)),
                    active: self
                        .board_selections
                        .get(&board.context.id)
                        .is_some_and(|s| s.active == Some(row.node.id) && s.token.contains(row.node.id)),
                    accessibility_label: match row.node.kind {
                        BoardNodeKind::Note => "Note du document".into(),
                        BoardNodeKind::Group => "Groupe du document".into(),
                        BoardNodeKind::Asset if source.is_some() => "Image du document".into(),
                        BoardNodeKind::Asset => "Image manquante".into(),
                    },
                    source_width: source.and_then(|s| s.width),
                    source_height: source.and_then(|s| s.height),
                    vector: false,
                }
            })
            .collect::<Vec<_>>();
        let context = board.context;
        let count = assets.len();
        self.set_scene_internal(
            ViewportScenePayload {
                catalog_context: None,
                source_query_context: None,
                board_context: Some(atlas_app::ViewportBoardContext {
                    board_id: context.id.to_string(),
                    revision: context.revision,
                }),
                total_assets: count,
                window_offset: 0,
                window_limit: count,
                assets,
            },
            false,
        )?;
        Ok(true)
    }
    pub fn board_resident_resources(&self) -> std::collections::HashSet<(uuid::Uuid, uuid::Uuid)> {
        self.board_content
            .as_ref()
            .map_or_else(std::collections::HashSet::new, |board| {
                board
                    .preview_resources(self.controller.camera)
                    .iter()
                    .map(|(resource, _)| (resource.asset_id, resource.location_key))
                    .collect()
            })
    }
    pub fn take_board_previews(&mut self) -> Vec<(catalog_store::BoardViewportResource, u16)> {
        self.board_content.as_mut().map_or_else(Vec::new, |board| {
            board.take_preview_requests(self.controller.camera)
        })
    }
    pub fn fail_board_page(&mut self, request: &BoardWindowRequest) {
        if let Some(board) = &mut self.board_content {
            board.fail(request);
        }
    }
    pub fn render_board_page(&mut self) -> Result<ViewportSyncResult, String> {
        self.render_current()
    }
    pub fn board_snapshot(&self) -> serde_json::Value {
        self.board_content.as_ref().map_or(serde_json::Value::Null,|board|serde_json::json!({"boardId":board.context.id,"revision":board.context.revision,"loading":board.loading(),"animating":self.controller.is_animating(),"error":board.error,"truncated":board.truncated,"deleted":board.deleted,"residentNodes":board.nodes.len(),"overviewNodes":board.overview.as_ref().map_or(0,|o|o.visible_nodes),"overviewCells":board.overview.as_ref().map_or(0,|o|o.cells.len()),"overviewDrawMarks":self.renderer.overview_count(),"residentImages":board.nodes.iter().filter(|n|n.node.kind==BoardNodeKind::Asset).count(),"missingImages":board.nodes.iter().filter(|n|n.node.kind==BoardNodeKind::Asset && n.resource.is_none()).count(),"gesturesSupported":true,"resizeSupported":true,"resizeHandles":self.renderer.resize_handle_count(),"marqueeSupported":true,"marqueeVisible":self.renderer.marquee_visible(),"noteText":self.note_text.snapshot(&self.renderer),"nodeIds":board.nodes.iter().take(256).map(|n|n.node.id.uuid()).collect::<Vec<_>>() }))
    }
}

#[cfg(test)]
#[path = "board-camera-selection-tests.rs"]
mod camera_ack_tests;
