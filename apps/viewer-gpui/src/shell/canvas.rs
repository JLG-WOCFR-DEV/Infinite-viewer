use super::Shell;
use crate::canvas_store::{self, Operation, Snapshot, Store};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use ui_kit::Context;
use viewport_engine::CanvasPlacement;
use viewport_engine::LayoutMode;

pub(super) struct Board {
    store: Store,
    key: Option<Vec<u8>>,
    pub(super) state: Option<std::sync::Arc<Snapshot>>,
    pub(super) spatial: super::spatial::Spatial,
    pub(super) busy: bool,
    pending: HashMap<PathBuf, CanvasPlacement>,
}

impl Board {
    pub(super) fn new(data: Option<PathBuf>) -> Self {
        Self {
            spatial: super::spatial::Spatial::default(),
            store: Store::new(data),
            key: None,
            state: None,
            busy: false,
            pending: HashMap::new(),
        }
    }
    pub(super) fn open(&mut self, path: Option<&Path>, source: Option<uuid::Uuid>) {
        self.key = path.and_then(|p| canvas_store::board_key(p, source));
        self.spatial = super::spatial::Spatial::default();
        self.state = None;
        self.busy = false;
        self.pending.clear();
    }
    pub(super) fn placement(&self, path: &Path) -> Option<CanvasPlacement> {
        self.pending
            .get(path)
            .or_else(|| self.state.as_ref()?.placements.get(path))
            .copied()
    }
    pub(super) const fn ready(&self) -> bool {
        self.state.is_some() && !self.busy
    }
}

impl Shell {
    pub(super) fn canvas_request(&mut self, operation: Operation, cx: &mut Context<'_, Self>) {
        if self.canvas.busy || self.host.layout_mode() != LayoutMode::Canvas {
            return;
        }
        let Some(key) = self.canvas.key.clone() else {
            return;
        };
        let revision = self.canvas.state.as_ref().map_or(0, |s| s.revision);
        if !matches!(operation, Operation::Read) && !self.canvas.ready() {
            return;
        }
        if let Operation::Place(changes) = &operation {
            self.canvas
                .pending
                .extend(changes.iter().map(|(p, v, _)| (p.clone(), *v)));
        }
        self.host.canvas_layouts_mut().cancel_canvas_gesture();
        self.canvas.busy = true;
        let opening = self.openings;
        let receiver = self.canvas.store.submit(key, revision, operation);
        let work = cx
            .background_executor()
            .spawn(async move { receiver?.recv().map_err(|_| canvas_store::Error::Disconnected)? });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if opening != this.openings {
                    return;
                }
                this.canvas.busy = false;
                this.canvas.pending.clear();
                match result {
                    Ok(state) => {
                        if state.conflict {
                            this.ran("Canvas modifié dans une autre fenêtre. Réessayez le geste.", cx);
                        }
                        this.canvas.state = Some(std::sync::Arc::new(state));
                    }
                    Err(error) => {
                        tracing::warn!(%error,"canvas transaction failed");
                        this.ran(
                            "Échec du journal Canvas. Réessayez en rouvrant la vue Canvas.",
                            cx,
                        );
                    }
                }
                this.configure_gallery();
                this.host.present_async();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn commit_canvas(&mut self, cx: &mut Context<'_, Self>) {
        let changes = self.host.canvas_layouts_mut().finish_canvas_gesture();
        if changes.is_empty() {
            return;
        }
        let Some(photos) = self.photos.as_ref() else {
            return;
        };
        let changes: Option<Vec<_>> = changes
            .into_iter()
            .map(|(i, place)| Some((photos.path_at(i)?, place, self.host.canvas_layouts().aspect(i))))
            .collect();
        if let Some(changes) = changes {
            self.canvas_request(Operation::Place(changes), cx);
        } else {
            self.configure_gallery();
            self.host.present_async();
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "GPUI positions use logical f32 pixels"
    )]
    pub(super) fn canvas_overlays(&self, cx: &Context<'_, Self>) -> Vec<ui_kit::gpui::Div> {
        use ui_kit::{div, prelude::*, px};
        let layouts = self.host.canvas_layouts();
        let ink = ui_kit::theme::palette(cx).selection_indicator;
        let mut elements = Vec::new();
        for (rect, handles) in [
            (layouts.canvas_selection_bounds(), true),
            (layouts.canvas_marquee_bounds(), false),
        ] {
            if let Some(r) = rect {
                elements.push(
                    div()
                        .absolute()
                        .left(px(r.min_x as f32))
                        .top(px(r.min_y as f32))
                        .w(px(r.width() as f32))
                        .h(px(r.height() as f32))
                        .border_1()
                        .border_color(ink),
                );
                if handles {
                    for [x, y] in
                        viewport_engine::SelectionResize::corners([r.min_x, r.min_y, r.max_x, r.max_y])
                    {
                        elements.push(
                            div()
                                .absolute()
                                .left(px(x as f32 - 3.0))
                                .top(px(y as f32 - 3.0))
                                .size(px(6.0))
                                .bg(ink),
                        );
                    }
                }
            }
        }
        elements
    }
}
