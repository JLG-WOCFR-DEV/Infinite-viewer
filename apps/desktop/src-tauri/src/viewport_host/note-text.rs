use super::{LayoutMode, ViewportHost};
use crate::{
    viewport_note_plan::{self, Content, Plan},
    viewport_note_text::NoticeSnapshot,
};

impl ViewportHost {
    pub(super) fn refresh_note_contents(&mut self) {
        let mut retained = std::collections::HashSet::new();
        if let Some(board) = &self.board_content {
            for row in &board.nodes {
                if row.node.kind != catalog_store::BoardNodeKind::Note {
                    continue;
                }
                let key = super::stable_asset_key(&row.node.id.uuid().to_string());
                let text = row.node.text.as_deref().unwrap_or("");
                retained.insert(key);
                if self
                    .note_text
                    .content
                    .get(&key)
                    .is_none_or(|content| content.text.as_ref() != text)
                {
                    self.note_text.content.insert(key, Content::new(text));
                }
            }
        }
        self.note_text.content.retain(|key, _| retained.contains(key));
    }
    pub(super) fn prepare_note_text(&mut self) {
        let context = self
            .board_content
            .as_ref()
            .filter(|board| !board.deleted && self.last_payload.layout_mode == LayoutMode::Canvas)
            .map(|board| board.context);
        let scope = context.map_or(0, viewport_note_plan::scope);
        let result = context.map_or_else(
            || {
                Ok(Plan {
                    scope,
                    tiles: Vec::new(),
                    reduced: false,
                })
            },
            |context| {
                let assets = self.renderer.board_note_assets().copied().collect::<Vec<_>>();
                viewport_note_plan::plan(
                    context,
                    self.controller.camera,
                    self.last_payload.theme == atlas_app::ThemeMode::Light,
                    &assets,
                    &self.note_text.content,
                )
            },
        );
        let failed = match result {
            Ok(plan) => self
                .note_text
                .reconcile(plan, &mut self.renderer, &self.queue)
                .is_err(),
            Err(_) => true,
        };
        if failed {
            let _ = self.note_text.reconcile(
                Plan {
                    scope,
                    tiles: Vec::new(),
                    reduced: false,
                },
                &mut self.renderer,
                &self.queue,
            );
            self.note_text.fail_plan();
        }
        self.pump_note_text();
    }
    fn pump_note_text(&mut self) {
        if let Some(notify) = &self.board_notify {
            self.note_text.pump(&self.renderer, notify);
        }
    }
    pub(super) fn upload_note_text(&mut self) {
        self.note_text
            .upload_one(&mut self.renderer, &self.device, &self.queue);
        self.pump_note_text();
    }
    pub fn wake_note_text(&mut self) {
        if self.note_text.poll() {
            let _ = self.render_current();
        }
        self.pump_note_text();
    }
    pub fn note_text_notice(&self) -> NoticeSnapshot {
        NoticeSnapshot {
            board_id: self.board_content.as_ref().map(|board| board.context.id),
            revision: self.board_content.as_ref().map(|board| board.context.revision),
            notice: self.note_text.notice(),
        }
    }
    pub fn take_note_text_notice(&mut self) -> Option<NoticeSnapshot> {
        self.note_text.take_notice().map(|_| self.note_text_notice())
    }
}
