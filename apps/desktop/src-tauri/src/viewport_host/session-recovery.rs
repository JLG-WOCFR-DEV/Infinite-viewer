//! Prepare normalization and its future stamp before the installed persistence obligation engages.
use super::{ViewportHost, board::BoardSelectionMemory};
use crate::{board_write_registry::session::Draft, viewport_session_checkpoint::Capture};
use catalog_store::BoardRestoredSelection;

impl ViewportHost {
    pub fn prepare_session_recovery(
        &mut self,
        original: &Capture,
        restored: BoardRestoredSelection,
    ) -> Result<(Draft, impl FnOnce() + '_), String> {
        self.observe_board_session_camera();
        let view = self.session_view().ok_or("recovery installation unavailable")?;
        if view.context != original.context
            || view.stamp != original.stamp
            || view.moving
            || restored.snapshot.revision < original.context.revision
        {
            return Err("recovery capture was superseded".into());
        }
        let (memory, changed) = BoardSelectionMemory::prepared(
            self.board_selections.get(&original.context.id),
            restored.token,
            restored.active,
            restored.snapshot,
        );
        let board = self.board_content.as_ref().ok_or("recovery board unavailable")?;
        let tracking = board
            .session_tracking
            .as_ref()
            .ok_or("recovery tracking unavailable")?;
        let stamp = tracking.capture_after_change(changed)?;
        let context = crate::viewport_board_runtime::BoardContext {
            revision: restored.snapshot.revision,
            ..original.context
        };
        let draft = Capture {
            context,
            camera: original.camera,
            selection: memory.token.clone(),
            active: memory.active,
            stamp: Some(stamp),
        }
        .into_draft(None)?;
        // The closure exclusively borrows this validated host until installation or abandonment.
        // It performs no fallible capture, timestamp calculation, binding or presentation.
        Ok((draft, move || {
            if let Some(board) = self.board_content.as_mut() {
                board.set_revision(context.revision, false);
                if changed && let Some(tracking) = board.session_tracking.as_mut() {
                    tracking.changed();
                }
            }
            self.board_selections.insert(context.id, memory);
            self.clear_board_scene();
            self.signal_session_change();
        }))
    }
}
