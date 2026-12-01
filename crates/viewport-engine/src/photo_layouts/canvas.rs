//! Canvas gestures operate on a frozen set of world-space rectangles until pointer release.
use super::PhotoLayouts;
use crate::{Camera, LayoutMode, SelectionMarquee, SelectionResize, WorldRect};
use glam::{DVec2, Vec2};
use std::collections::{BTreeMap, BTreeSet};

/// World-space centre and width. A late thumbnail supplies its true aspect independently.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CanvasPlacement {
    pub center: [f64; 2],
    pub width: f64,
}

pub type CanvasPlacements = BTreeMap<usize, CanvasPlacement>;

mod alignment;

enum Gesture {
    Transform {
        start: Vec2,
        camera: Camera,
        originals: CanvasPlacements,
        grip: Option<SelectionResize>,
        alignment: Option<alignment::Targets>,
    },
    Marquee {
        shape: SelectionMarquee,
        previous: BTreeSet<usize>,
    },
}

#[derive(Default)]
pub(super) struct Editor {
    pub(super) placed: CanvasPlacements,
    preview: CanvasPlacements,
    pub(super) selected: BTreeSet<usize>,
    gesture: Option<Gesture>,
    guides: [Option<WorldRect>; 2],
    frames: Vec<WorldRect>,
}

impl Editor {
    pub(super) fn placement(&self, index: usize) -> Option<CanvasPlacement> {
        self.preview
            .get(&index)
            .or_else(|| self.placed.get(&index))
            .copied()
    }
    pub(super) const fn editing(&self) -> bool {
        self.gesture.is_some()
    }
}

const fn bounds(rect: WorldRect) -> [f64; 4] {
    [rect.min_x, rect.min_y, rect.max_x, rect.max_y]
}

impl PhotoLayouts {
    #[must_use]
    pub const fn canvas_editing(&self) -> bool {
        self.canvas.editing()
    }

    #[must_use]
    pub fn canvas_selected(&self, index: usize) -> bool {
        self.mode == LayoutMode::Canvas && self.canvas.selected.contains(&index)
    }

    #[must_use]
    pub fn aspect(&self, i: usize) -> f64 {
        self.items
            .iter()
            .find(|p| p.index == i)
            .map_or(1.5, |p| p.aspect.clamp(0.001, 1000.0))
    }
    #[must_use]
    pub const fn spatial_canvas(&self) -> bool {
        self.extent.is_some() && matches!(self.mode, LayoutMode::Canvas)
    }
    #[must_use]
    pub fn canvas_view(&self) -> WorldRect {
        let c = self.canvas_camera();
        let size = c.viewport_px.as_dvec2() / c.zoom();
        WorldRect::from_center_size(c.world_center.to_array(), size.to_array())
    }
    pub fn set_canvas_extent(&mut self, extent: WorldRect) {
        let first = self.extent.is_none();
        self.extent = Some(extent);
        if first {
            self.frame_canvas(extent);
        }
    }
    pub fn frame_canvas(&mut self, r: WorldRect) {
        let mut c = self.canvas_camera();
        c.fit_world_rect_with_limits(r, c.viewport_px.min_element() * 0.02, [-24.0, 3.0]);
        self.cameras.insert(LayoutMode::Canvas, c);
        self.motion = None;
    }
    pub fn set_canvas_window(&mut self, boxes: BTreeMap<usize, WorldRect>, overview: bool) {
        if self.overview != overview {
            self.clear_canvas_selection();
        }
        self.window = boxes;
        self.overview = overview;
    }
    #[must_use]
    pub const fn canvas_overview(&self) -> bool {
        self.overview && matches!(self.mode, LayoutMode::Canvas)
    }
    #[must_use]
    pub fn canvas_cell(&self, i: usize) -> Option<WorldRect> {
        self.window.get(&i).copied()
    }

    pub fn set_canvas_frames(&mut self, frames: Vec<WorldRect>) {
        self.canvas.frames = frames;
    }

    #[must_use]
    pub const fn canvas_guides(&self) -> &[Option<WorldRect>; 2] {
        &self.canvas.guides
    }

    #[must_use]
    pub fn project_frame(&self, rect: WorldRect) -> Option<WorldRect> {
        if self.mode != LayoutMode::Canvas || self.moving() || !self.canvas_view().intersects(rect) {
            return None;
        }
        let camera = self.canvas_camera();
        let corner = camera
            .world_to_screen(DVec2::new(rect.min_x, rect.min_y))
            .as_dvec2();
        Some(WorldRect::from_xywh(
            corner.x,
            corner.y,
            rect.width() * camera.zoom(),
            rect.height() * camera.zoom(),
        ))
    }

    /// Enclose the selection with 16 logical pixels of padding, or use the middle of the viewport.
    #[must_use]
    pub fn new_frame_bounds(&self) -> WorldRect {
        let c = self.canvas_camera();
        if let Some(rect) = self.canvas_selection_bounds() {
            let view = self.canvas_view();
            return WorldRect::from_xywh(
                view.min_x + rect.min_x / c.zoom(),
                view.min_y + rect.min_y / c.zoom(),
                rect.width() / c.zoom(),
                rect.height() / c.zoom(),
            )
            .expanded(16.0 / c.zoom());
        }
        let view = self.canvas_view();
        WorldRect::from_center_size(view.center(), [view.width() * 0.6, view.height() * 0.6])
    }

    fn canvas_camera(&self) -> Camera {
        self.cameras
            .get(&LayoutMode::Canvas)
            .copied()
            .unwrap_or_else(|| Camera {
                viewport_px: Vec2::from_array(self.size),
                ..Camera::default()
            })
    }

    pub fn clear_canvas_selection(&mut self) {
        self.cancel_canvas_gesture();
        self.canvas.selected.clear();
    }

    pub fn set_canvas_placements(&mut self, placements: CanvasPlacements) {
        self.canvas.placed = placements;
    }

    #[must_use]
    pub fn canvas_selection_bounds(&self) -> Option<WorldRect> {
        if self.mode != LayoutMode::Canvas || self.moving() || self.overview {
            return None;
        }
        self.destination()
            .into_iter()
            .filter(|p| usize::try_from(p.key).is_ok_and(|i| self.canvas.selected.contains(&i)))
            .map(|p| p.rect)
            .reduce(|a, b| WorldRect {
                min_x: a.min_x.min(b.min_x),
                min_y: a.min_y.min(b.min_y),
                max_x: a.max_x.max(b.max_x),
                max_y: a.max_y.max(b.max_y),
            })
    }

    #[must_use]
    pub fn canvas_marquee_bounds(&self) -> Option<WorldRect> {
        let Gesture::Marquee { shape, .. } = self.canvas.gesture.as_ref()? else {
            return None;
        };
        let [x, y, right, bottom] = shape.bounds()?;
        let camera = self.canvas_camera();
        let origin = camera.world_to_screen(DVec2::new(x, y));
        Some(WorldRect::from_xywh(
            f64::from(origin.x),
            f64::from(origin.y),
            (right - x) * camera.zoom(),
            (bottom - y) * camera.zoom(),
        ))
    }

    /// Returns false on an unmodified empty-area press, leaving it available to the pan gesture.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "pointer positions use logical f32 pixels"
    )]
    pub fn canvas_press(&mut self, position: [f32; 2], extend: bool) -> bool {
        if self.mode != LayoutMode::Canvas || self.moving() || self.overview {
            return false;
        }
        self.cancel_canvas_gesture();
        let camera = self.canvas_camera();
        let point = Vec2::from_array(position);
        let world = camera.screen_to_world(point);
        let grip = self.canvas_selection_bounds().and_then(|rect| {
            let b = bounds(rect);
            let corner = SelectionResize::corners(b).iter().position(|p| {
                (p[0] - f64::from(point.x)).abs() <= 7.0 && (p[1] - f64::from(point.y)).abs() <= 7.0
            })?;
            let lo = camera.screen_to_world(Vec2::new(b[0] as f32, b[1] as f32));
            let hi = camera.screen_to_world(Vec2::new(b[2] as f32, b[3] as f32));
            SelectionResize::new([lo.x, lo.y, hi.x, hi.y], corner, world)
        });
        if grip.is_none() {
            let Some(index) = self.hit(position) else {
                if extend && let Some(shape) = SelectionMarquee::new(point, world) {
                    self.canvas.gesture = Some(Gesture::Marquee {
                        shape,
                        previous: self.canvas.selected.clone(),
                    });
                    return true;
                }
                self.canvas.selected.clear();
                return false;
            };
            if extend && self.canvas.selected.remove(&index) {
                return true;
            }
            if !extend && !self.canvas.selected.contains(&index) {
                self.canvas.selected.clear();
            }
            self.canvas.selected.insert(index);
        }
        let originals = self
            .destination()
            .into_iter()
            .filter_map(|p| {
                let i = usize::try_from(p.key).ok()?;
                self.canvas.selected.contains(&i).then(|| {
                    (
                        i,
                        CanvasPlacement {
                            center: camera
                                .screen_to_world(Vec2::from_array(p.rect.center().map(|n| n as f32)))
                                .to_array(),
                            width: p.rect.width() / camera.zoom(),
                        },
                    )
                })
            })
            .collect();
        let alignment = self
            .canvas_selection_bounds()
            .filter(|_| grip.is_none())
            .map(|source| {
                let viewport =
                    WorldRect::from_xywh(0.0, 0.0, f64::from(self.size[0]), f64::from(self.size[1]));
                let targets = self
                    .destination()
                    .into_iter()
                    .filter(|p| usize::try_from(p.key).is_ok_and(|i| !self.canvas.selected.contains(&i)))
                    .map(|p| p.rect)
                    .filter(|r| viewport.intersects(*r))
                    .chain(self.canvas.frames.iter().filter_map(|r| self.project_frame(*r)))
                    .collect();
                alignment::Targets { source, targets }
            });
        self.canvas.gesture = Some(Gesture::Transform {
            alignment,
            start: point,
            camera,
            originals,
            grip,
        });
        true
    }

    pub(super) fn canvas_move(&mut self, position: [f32; 2]) -> bool {
        let current = Vec2::from_array(position);
        if !current.is_finite() {
            return false;
        }
        let current_camera = self.canvas_camera();
        match self.canvas.gesture.as_mut() {
            Some(Gesture::Transform {
                start,
                camera,
                originals,
                alignment,
                grip,
            }) => {
                self.canvas.guides = [None; 2];
                let mut delta = camera.screen_to_world(current) - camera.screen_to_world(*start);
                if current.distance(*start) < 3.0 {
                    self.canvas.preview.clear();
                    return true;
                }
                if let Some(targets) = alignment {
                    let (correction, guides) = targets.snap((current - *start).as_dvec2());
                    delta += correction / camera.zoom();
                    self.canvas.guides = guides;
                }
                let factor = grip
                    .and_then(|g| g.factor(camera.screen_to_world(current)))
                    .unwrap_or(1.0);
                for (&i, original) in originals.iter() {
                    let center = DVec2::from_array(original.center);
                    let center = grip.map_or(center + delta, |g| g.anchor + (center - g.anchor) * factor);
                    self.canvas.preview.insert(
                        i,
                        CanvasPlacement {
                            center: center.to_array(),
                            width: original.width * factor,
                        },
                    );
                }
            }
            Some(Gesture::Marquee { shape, previous }) => {
                shape.update(current, current_camera.screen_to_world(current));
                let selected = previous.clone();
                if let Some(rect) = self.canvas_marquee_bounds() {
                    self.canvas.selected = self
                        .destination()
                        .iter()
                        .filter(|p| p.rect.intersects(rect))
                        .filter_map(|p| usize::try_from(p.key).ok())
                        .chain(selected)
                        .collect();
                }
            }
            None => return false,
        }
        true
    }

    pub fn finish_canvas_gesture(&mut self) -> CanvasPlacements {
        self.canvas.guides = [None; 2];
        self.canvas.gesture = None;
        let edits = std::mem::take(&mut self.canvas.preview);
        self.canvas.placed.extend(edits.clone());
        edits
    }

    pub fn cancel_canvas_gesture(&mut self) -> bool {
        self.canvas.guides = [None; 2];
        let Some(gesture) = self.canvas.gesture.take() else {
            return false;
        };
        if let Gesture::Marquee { previous, .. } = gesture {
            self.canvas.selected = previous;
        }
        self.canvas.preview.clear();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LayoutPhoto, PhotoViewCommand};

    #[test]
    fn frame_edges_snap_in_screen_pixels_at_zoom_and_clear_on_release() -> Result<(), &'static str> {
        let mut scene = PhotoLayouts::default();
        scene.geometry([600.0, 400.0], None);
        scene.items(
            vec![LayoutPhoto {
                index: 0,
                aspect: 1.0,
            }],
            0,
            None,
        );
        scene.switch(LayoutMode::Canvas, true);
        scene.zoom([300.0, 200.0], 1.0);
        let mut rect = scene.poses()[0].rect;
        let start = rect.center();
        let displacement = 30.0;
        let view = scene.canvas_view();
        let zoom = scene.canvas_camera().zoom();
        rect = rect.translated(displacement, displacement);
        let frame = WorldRect::from_xywh(
            view.min_x + rect.min_x / zoom,
            view.min_y + rect.min_y / zoom,
            rect.width() / zoom,
            rect.height() / zoom,
        );
        scene.set_canvas_frames(vec![frame]);
        #[allow(clippy::cast_possible_truncation, reason = "logical pointer coordinates")]
        let start = start.map(|v| v as f32);
        assert!(scene.canvas_press(start, false));
        scene.canvas_move([start[0] + 22.0, start[1] + 22.0]);
        assert!(scene.canvas_guides().iter().all(Option::is_none));
        scene.canvas_move([start[0] + 26.0, start[1] + 34.0]);
        assert!(scene.canvas_guides().iter().all(Option::is_some));
        let aligned = scene.canvas_selection_bounds().ok_or("selection")?;
        assert!((aligned.min_x - rect.min_x).abs() < 0.001 && (aligned.min_y - rect.min_y).abs() < 0.001);
        assert_eq!(scene.finish_canvas_gesture().len(), 1);
        assert!(scene.canvas_guides().iter().all(Option::is_none));
        Ok(())
    }

    #[test]
    fn group_lasso_move_resize_and_cancel_at_zoom() -> Result<(), &'static str> {
        let mut layouts = PhotoLayouts::default();
        layouts.geometry([600.0, 300.0], None);
        layouts.items(
            vec![
                LayoutPhoto {
                    index: 0,
                    aspect: 1.0,
                },
                LayoutPhoto {
                    index: 1,
                    aspect: 1.0,
                },
            ],
            0,
            None,
        );
        layouts.switch(LayoutMode::Canvas, true);
        assert!(layouts.canvas_press([0.0, 0.0], true));
        layouts.canvas_move([599.0, 299.0]);
        assert!(layouts.finish_canvas_gesture().is_empty());
        assert!(layouts.canvas_selected(0) && layouts.canvas_selected(1));
        layouts.zoom([300.0, 150.0], 1.0);
        assert!(layouts.canvas_press([50.0, 140.0], false));
        layouts.command(PhotoViewCommand::DragTo {
            position: [90.0, 160.0],
        });
        let moved = layouts.finish_canvas_gesture();
        assert_eq!(moved.len(), 2);
        assert!((moved[&0].center[0] + 130.0).abs() < 0.01);
        let rect = layouts.canvas_selection_bounds().ok_or("selection")?;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "test pointer is in logical pixels"
        )]
        let corner = [rect.max_x as f32, rect.max_y as f32];
        assert!(layouts.canvas_press(corner, false));
        layouts.canvas_move([corner[0] + 50.0, corner[1] + 50.0]);
        let scaled = layouts.canvas_selection_bounds().ok_or("resize preview")?;
        assert!(scaled.width() > rect.width() && (scaled.min_x - rect.min_x).abs() < 0.01);
        assert!(layouts.cancel_canvas_gesture());
        assert_eq!(layouts.canvas_selection_bounds(), Some(rect));
        assert!(layouts.canvas_press(corner, false));
        layouts.canvas_move([corner[0] + 50.0, corner[1] + 50.0]);
        assert_eq!(layouts.finish_canvas_gesture().len(), 2);
        layouts.switch(LayoutMode::Grid, true);
        assert!(layouts.canvas_selection_bounds().is_none());
        Ok(())
    }
}
