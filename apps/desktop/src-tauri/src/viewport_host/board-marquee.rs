use super::{
    ViewportHost,
    board::BoardSelectionRequest,
    board_gesture::{BoardGesture, EditStatus},
};
use crate::viewport_board_runtime::BoardContext;
use catalog_store::{BoardMarqueeMode, BoardMarqueeSelection, BoardSpatialBounds};
use glam::Vec2;
use uuid::Uuid;
use viewport_engine::SelectionMarquee;

pub struct MarqueeGesture {
    pub request: MarqueeRequest,
    geometry: SelectionMarquee,
    ending: bool,
}

#[derive(Clone)]
pub struct MarqueeRequest {
    pub interaction: Uuid,
    pub selection: BoardSelectionRequest,
    pub mode: BoardMarqueeMode,
    pub bounds: BoardSpatialBounds,
}

pub struct MarqueeCompletion {
    interaction: Uuid,
    context: BoardContext,
    epoch: u64,
    result: serde_json::Value,
}

pub enum MarqueeEnd {
    None,
    Read(Box<MarqueeRequest>),
    Replay(serde_json::Value),
}

impl MarqueeGesture {
    pub fn update(&mut self, point: Vec2, world: glam::DVec2) -> Result<Option<[f64; 4]>, String> {
        if self.ending || !self.geometry.update(point, world) {
            return Err("document marquee update rejected".into());
        }
        Ok(self.geometry.bounds())
    }
}

impl ViewportHost {
    pub(super) fn begin_board_marquee(
        &mut self,
        selection: BoardSelectionRequest,
        interaction: Uuid,
        point: Vec2,
        mode: BoardMarqueeMode,
    ) -> Result<(), String> {
        let world = self.controller.camera.screen_to_world(point);
        let geometry = SelectionMarquee::new(point, world).ok_or("invalid document marquee anchor")?;
        if let Some(board) = &mut self.board_content {
            board.interrupt_fit();
        }
        self.controller.cancel_motion();
        self.board_gesture = Some(BoardGesture::Marquee(Box::new(MarqueeGesture {
            request: MarqueeRequest {
                interaction,
                selection,
                mode,
                bounds: BoardSpatialBounds {
                    min_x: world.x,
                    max_x: world.x,
                    min_y: world.y,
                    max_y: world.y,
                },
            },
            geometry,
            ending: false,
        })));
        self.observe_board_session_camera();
        Ok(())
    }

    pub fn finish_board_marquee(
        &mut self,
        context: BoardContext,
        interaction: Uuid,
    ) -> Result<MarqueeEnd, String> {
        if !matches!(self.board_gesture, Some(BoardGesture::Marquee(_)))
            && self
                .board_marquee_completion
                .as_ref()
                .is_none_or(|c| c.interaction != interaction)
        {
            return Ok(MarqueeEnd::None);
        }
        self.check_board_gesture_context(context)?;
        if let Some(completion) = &self.board_marquee_completion
            && completion.interaction == interaction
        {
            if completion.context != context
                || !self.board_selection_epoch_matches(context.id, completion.epoch)
            {
                return Err("document marquee answer was superseded".into());
            }
            return Ok(MarqueeEnd::Replay(completion.result.clone()));
        }
        let Some(BoardGesture::Marquee(gesture)) = &self.board_gesture else {
            return Ok(MarqueeEnd::None);
        };
        if gesture.request.interaction != interaction
            || gesture.request.selection.context != context
            || !self.board_selection_epoch_matches(context.id, gesture.request.selection.epoch)
        {
            return Err("document marquee was superseded".into());
        }
        let Some(bounds) = gesture.geometry.bounds() else {
            // A click is handled by the existing point-selection path, once.
            self.cancel_board_gesture();
            return Ok(MarqueeEnd::None);
        };
        let Some(BoardGesture::Marquee(gesture)) = &mut self.board_gesture else {
            return Err("document marquee disappeared".into());
        };
        gesture.request.bounds = BoardSpatialBounds {
            min_x: bounds[0],
            max_x: bounds[2],
            min_y: bounds[1],
            max_y: bounds[3],
        };
        gesture.ending = true;
        self.board_edit_status = EditStatus::Committing;
        Ok(MarqueeEnd::Read(Box::new(gesture.request.clone())))
    }

    pub fn install_board_marquee(
        &mut self,
        request: MarqueeRequest,
        selected: BoardMarqueeSelection,
    ) -> Result<serde_json::Value, String> {
        let context = request.selection.context;
        if !matches!(&self.board_gesture, Some(BoardGesture::Marquee(g)) if g.ending && g.request.interaction == request.interaction && g.request.selection.context == context)
        {
            return Err("document marquee was cancelled".into());
        }
        let count = selected.snapshot.count;
        let mut selection = request.selection;
        selection.active = selection
            .active
            .filter(|node| count > 0 && selected.token.contains(*node));
        selection.token = selected.token;
        self.install_board_selection(selection, selected.snapshot)?;
        let (count, active) = self
            .board_selection_state(context.id, context.revision)
            .ok_or("document selection unavailable")?;
        let result = serde_json::json!({"active":false,"document":null,"selection":{"boardId":context.id,"revision":context.revision,"selectedCount":count,"activeNodeId":active}});
        // Retain the answer before fallible presentation. A repeated End never toggles twice.
        self.board_marquee_completion = Some(MarqueeCompletion {
            interaction: request.interaction,
            context,
            epoch: self.board_selected_fit(context.id).1,
            result: result.clone(),
        });
        self.board_gesture = None;
        self.renderer.clear_marquee();
        self.board_edit_status = EditStatus::Idle;
        self.observe_board_session_camera();
        Ok(result)
    }
}
