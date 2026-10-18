//! Scalar observation and final host-locked recheck for automatic view capture.
use super::{ViewportHost, board_gesture::EditStatus};
use crate::board_session_producer::{Capture, Decision, Policy, View};
use std::sync::Arc;
use tokio::{sync::Notify, time::Instant};
use viewport_engine::LayoutMode;

impl ViewportHost {
    pub fn attach_session_status_signal(&mut self, notify: Arc<Notify>) {
        self.session_signal.attach_status(notify);
        self.signal_session_change();
    }

    pub fn attach_session_signal(&mut self, notify: Arc<Notify>) {
        self.session_signal.attach(notify);
        self.signal_session_change();
    }

    pub fn session_view(&self) -> Option<View> {
        let board = self.board_content.as_ref().filter(|board| !board.deleted)?;
        if self.last_payload.layout_mode != LayoutMode::Canvas {
            return None;
        }
        let tracking = board.session_tracking.as_ref()?;
        Some(View {
            context: board.context,
            installation: tracking.installation(),
            stamp: tracking.capture().ok(),
            dirty: tracking.dirty(),
            moving: self.controller.is_dragging()
                || self.controller.is_animating()
                || self.board_gesture.is_some()
                || self.board_edit_status == EditStatus::Committing,
            stream_input: self.session_stream_input,
        })
    }

    pub(super) fn signal_session_change(&mut self) {
        if self.session_signal.attached() {
            self.session_signal.observe(self.session_view());
        }
    }

    pub fn automatic_session_capture(&mut self, expected: View, policy: Policy) -> Capture {
        self.observe_board_session_camera();
        let Some(view) = self
            .session_view()
            .filter(|view| view.same_installation(expected))
        else {
            return Capture::Superseded;
        };
        match policy.decide(view, Instant::now()) {
            Decision::Ready => {}
            Decision::ClockUnavailable => {
                return Capture::Failed {
                    view,
                    reason: "motionClockUnavailable",
                };
            }
            _ => return Capture::Superseded,
        }
        if view.stamp.is_none() {
            return Capture::Failed {
                view,
                reason: "changeSequenceUnavailable",
            };
        }
        match self.board_session_capture().and_then(|capture| {
            capture
                .ok_or_else(|| "native view capture disappeared".to_owned())?
                .into_draft(None)
        }) {
            Ok(mut draft) => {
                if let Some(board) = draft.board.as_mut() {
                    board.camera_mode = catalog_store::ViewerSessionCameraMode::View;
                }
                Capture::Ready { view, draft }
            }
            Err(_) => Capture::Failed {
                view,
                reason: "captureUnavailable",
            },
        }
    }
}
