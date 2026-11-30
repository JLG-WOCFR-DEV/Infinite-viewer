use super::{Context, LAYOUT_PAGE_SIZE, LayoutMode, Shell};
use crate::canvas_index::Index;
use viewport_engine::CanvasWindow;
use viewport_engine::WorldRect;

#[derive(Default)]
pub(super) struct Spatial {
    index: Option<Index>,
    pub(super) visible: CanvasWindow,
    busy: bool,
    last: Option<(WorldRect, i64, usize)>,
    pub(super) failed: bool,
}

impl Shell {
    /// At most one background query; after it completes only the latest camera is requested.
    pub(super) fn query_canvas(&mut self, cx: &Context<'_, Self>) {
        if self.host.layout_mode() != LayoutMode::Canvas
            || self.canvas.busy
            || self.host.canvas_layouts().canvas_editing()
        {
            return;
        }
        let Some(photos) = self.photos.as_ref() else {
            return;
        };
        let total = photos.len();
        if total <= LAYOUT_PAGE_SIZE {
            return;
        }
        let Some(state) = self.canvas.state.clone() else {
            return;
        };
        let view = self.host.canvas_layouts().canvas_view();
        let wanted = (view, state.revision, total);
        let s = &mut self.canvas.spatial;
        if s.busy || s.failed || s.last == Some(wanted) {
            return;
        }
        let mut index = s.index.take();
        if index.as_ref().is_some_and(|i| i.total != total) {
            index = None;
        }
        let session = index.is_none().then(|| photos.clone());
        let opening = self.openings;
        s.busy = true;
        let work = cx.background_executor().spawn(async move {
            let mut index = match (index, session) {
                (Some(index), _) => index,
                (_, Some(session)) => Index::build(&session, total)?,
                _ => return Err(rusqlite::Error::InvalidQuery),
            };
            index.sync(&state)?;
            let window = index.tree.query(view)?;
            Ok((index, window))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.openings != opening {
                    return;
                }
                let s = &mut this.canvas.spatial;
                s.busy = false;
                match result {
                    Ok((index, window)) => {
                        this.host
                            .canvas_layouts_mut()
                            .set_canvas_extent(index.tree.extent());
                        s.index = Some(index);
                        s.last = Some(wanted);
                        if this.host.layout_mode() == LayoutMode::Canvas
                            && this.host.canvas_layouts().canvas_view() == view
                            && this.canvas.state.as_ref().is_some_and(|v| v.revision == wanted.1)
                        {
                            this.host
                                .canvas_layouts_mut()
                                .set_canvas_window(window.boxes.clone(), window.overview);
                            s.visible = window;
                            this.configure_gallery();
                            this.host.present_async();
                            this.load_thumbnail(cx);
                        } else {
                            s.last = None;
                        }
                        this.query_canvas(cx);
                    }
                    Err(error) => {
                        tracing::warn!(%error,"Canvas spatial index");
                        s.failed = true;
                        this.ran(
                            "Index spatial indisponible. Rouvrez le Canvas pour réessayer.",
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
