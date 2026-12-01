use super::Shell;
use crate::canvas_store::Frame;
use crate::canvas_store::{self, Operation, Snapshot, Store};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use ui_kit::Context;
use ui_kit::{Window, button, div, prelude::*, px, text_field};
use uuid::Uuid;
use viewport_engine::CanvasPlacement;
use viewport_engine::LayoutMode;
use viewport_engine::WorldRect;

pub(super) struct Board {
    pub(super) draft: Option<(Uuid, WorldRect)>,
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
            draft: None,
            store: Store::new(data),
            key: None,
            state: None,
            busy: false,
            pending: HashMap::new(),
        }
    }
    pub(super) fn open(&mut self, path: Option<&Path>, source: Option<uuid::Uuid>) {
        self.draft = None;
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
        self.canvas.draft = None;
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
                        this.host
                            .canvas_layouts_mut()
                            .set_canvas_frames(state.frames.values().map(|f| f.bounds).collect());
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

    pub(super) fn edit_frame(&mut self, id: Option<Uuid>, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.canvas.ready() {
            return;
        }
        let (id, bounds, title) = if let Some(id) = id {
            let Some(frame) = self.canvas.state.as_ref().and_then(|s| s.frames.get(&id)) else {
                return;
            };
            (id, frame.bounds, frame.title.clone())
        } else {
            (
                Uuid::new_v4(),
                self.host.canvas_layouts().new_frame_bounds(),
                String::new(),
            )
        };
        self.canvas.draft = Some((id, bounds));
        self.frame_title.set_value(title, window, cx);
        self.frame_title.focus(window, cx);
        cx.notify();
    }

    pub(super) fn save_frame(&mut self, cx: &mut Context<'_, Self>) {
        let Some((id, bounds)) = self.canvas.draft else {
            return;
        };
        let value = self.frame_title.value(cx);
        let title = value.trim();
        if title.is_empty() {
            return;
        }
        let frame = Frame {
            title: title.to_owned(),
            bounds,
        };
        if self.canvas.state.as_ref().and_then(|s| s.frames.get(&id)) == Some(&frame) {
            self.canvas.draft = None;
            cx.notify();
        } else {
            self.canvas_request(Operation::Frame(id, Some(frame)), cx);
        }
    }

    pub(super) fn frame_editor(&self, id: Uuid, cx: &Context<'_, Self>) -> impl ui_kit::IntoElement {
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .child(
                div()
                    .w(px(200.0))
                    .child(text_field("canvas-frame-title", "Titre du cadre", &self.frame_title).compact()),
            )
            .child(
                button("canvas-frame-fit", "Encadrer la sélection")
                    .compact()
                    .disabled(self.host.canvas_layouts().canvas_selection_bounds().is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.canvas.draft = Some((id, this.host.canvas_layouts().new_frame_bounds()));
                        cx.notify();
                    })),
            )
            .child(
                button("canvas-frame-save", "Enregistrer")
                    .compact()
                    .disabled(self.frame_title.value(cx).trim().is_empty())
                    .on_click(cx.listener(|this, _, _, cx| this.save_frame(cx))),
            )
            .child(
                button("canvas-frame-cancel", "Fermer")
                    .compact()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.canvas.draft = None;
                        cx.notify();
                    })),
            )
            .when(
                self.canvas
                    .state
                    .as_ref()
                    .is_some_and(|s| s.frames.contains_key(&id)),
                |el| {
                    el.child(
                        button("canvas-frame-remove", "Supprimer le cadre")
                            .compact()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.canvas_request(Operation::Frame(id, None), cx);
                            })),
                    )
                },
            )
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
        let layouts = self.host.canvas_layouts();
        if layouts.mode() != LayoutMode::Canvas || layouts.moving() {
            return Vec::new();
        }
        let palette = ui_kit::theme::palette(cx);
        let ink = palette.selection_indicator;
        let mut elements = Vec::new();
        let draft_title = self.frame_title.value(cx);
        let frames = self
            .canvas
            .state
            .iter()
            .flat_map(|s| &s.frames)
            .filter(|(id, _)| self.canvas.draft.is_none_or(|(active, _)| active != **id))
            .map(|(&id, f)| (id, f.bounds, f.title.as_str()))
            .chain(self.canvas.draft.map(|(id, r)| (id, r, draft_title.as_ref())));
        for (id, bounds, title) in frames {
            if let Some(r) = layouts.project_frame(bounds) {
                elements.push(
                    div()
                        .absolute()
                        .left(px(r.min_x as f32))
                        .top(px(r.min_y as f32))
                        .w(px(r.width() as f32))
                        .h(px(r.height() as f32))
                        .border_1()
                        .border_color(palette.muted_foreground),
                );
                elements.push(
                    div()
                        .absolute()
                        .left(px(r.min_x as f32))
                        .top(px(r.min_y as f32))
                        .on_mouse_down(ui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            button(
                                ui_kit::SharedString::from(format!("frame-{id}")),
                                if title.trim().is_empty() {
                                    String::from("Titre du cadre")
                                } else {
                                    title.to_owned()
                                },
                            )
                            .compact()
                            .disabled(
                                self.canvas.busy || self.canvas.draft.is_some_and(|(active, _)| active == id),
                            )
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.edit_frame(Some(id), window, cx)),
                            ),
                        ),
                );
            }
        }
        for r in layouts.canvas_guides().iter().flatten() {
            elements.push(
                div()
                    .absolute()
                    .left(px(r.min_x as f32))
                    .top(px(r.min_y as f32))
                    .w(px(r.width() as f32))
                    .h(px(r.height() as f32))
                    .bg(ink),
            );
        }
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
