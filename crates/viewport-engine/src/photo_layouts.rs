//! Screen-space presentation and per-mode cameras for the native photo layouts.
use crate::{Camera, GalleryMotion, GalleryPose, LayoutMode, WorldRect, gallery_focus_destination};
mod canvas;
pub use canvas::{CanvasPlacement, CanvasPlacements};
use glam::Vec2;
use std::collections::HashMap;

/// A bounded page keeps thumbnail uploads and the number of live GPU textures independent of folder size.
pub const LAYOUT_PAGE_SIZE: usize = 24;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LayoutPhoto {
    pub index: usize,
    pub aspect: f64,
}

pub struct PhotoLayouts {
    canvas: canvas::Editor,
    extent: Option<WorldRect>,
    window: std::collections::BTreeMap<usize, WorldRect>,
    overview: bool,
    virtual_grid: bool,
    mode: LayoutMode,
    items: Vec<LayoutPhoto>,
    active: usize,
    reference: Option<usize>,
    size: [f32; 2],
    focus: Option<WorldRect>,
    cameras: HashMap<LayoutMode, Camera>,
    motion: Option<GalleryMotion>,
    drag: Option<[f32; 2]>,
}

impl Default for PhotoLayouts {
    fn default() -> Self {
        Self {
            canvas: canvas::Editor::default(),
            extent: None,
            window: std::collections::BTreeMap::new(),
            overview: false,
            virtual_grid: false,
            mode: LayoutMode::Focus,
            items: Vec::new(),
            active: 0,
            reference: None,
            size: [1.0; 2],
            focus: None,
            cameras: HashMap::new(),
            motion: None,
            drag: None,
        }
    }
}

impl PhotoLayouts {
    /// Enables continuous virtualized scrolling in `LayoutMode::Grid` (renders only tiles intersecting the
    /// viewport + one-row overscan instead of 24-photo pages).
    pub const fn set_virtual_grid(&mut self, enabled: bool) {
        self.virtual_grid = enabled;
    }

    #[must_use]
    pub const fn virtual_grid(&self) -> bool {
        self.virtual_grid
    }

    #[must_use]
    pub const fn mode(&self) -> LayoutMode {
        self.mode
    }
    #[must_use]
    pub const fn moving(&self) -> bool {
        self.motion.is_some()
    }
    #[must_use]
    pub const fn needs_scene(&self) -> bool {
        !matches!(self.mode, LayoutMode::Focus) || self.moving()
    }

    /// Rectangles are in logical viewport pixels, including the live Photo camera rectangle.
    pub fn geometry(&mut self, size: [f32; 2], focus: Option<WorldRect>) {
        if self.size.map(f32::to_bits) != size.map(f32::to_bits) {
            self.motion = None;
            self.cancel_canvas_gesture();
            self.size = size;
            for camera in self.cameras.values_mut() {
                camera.viewport_px = Vec2::from_array(size);
            }
        }
        if self.focus != focus {
            let displayed = (self.mode == LayoutMode::Focus)
                .then(|| self.motion.as_ref().map(GalleryMotion::sample))
                .flatten();
            self.focus = focus;
            if let Some(from) = displayed {
                self.start(from);
            }
        }
    }

    pub fn items(&mut self, items: Vec<LayoutPhoto>, active: usize, reference: Option<usize>) {
        if self.items == items && self.active == active && self.reference == reference {
            return;
        }
        let from = self.motion.as_ref().map(GalleryMotion::sample);
        if self.extent.is_none() && self.active / LAYOUT_PAGE_SIZE != active / LAYOUT_PAGE_SIZE {
            self.cancel_canvas_gesture();
            self.canvas.selected.clear();
        }
        self.items = items;
        self.active = active;
        self.reference = reference;
        if let Some(from) = from {
            self.start(from);
        }
    }

    pub fn switch(&mut self, mode: LayoutMode, instant: bool) {
        if mode == self.mode {
            return;
        }
        let from = self.poses();
        self.cancel_canvas_gesture();
        self.mode = mode;
        self.drag = None;
        self.motion = None;
        if !instant {
            self.start(from);
        }
    }

    fn start(&mut self, from: Vec<GalleryPose>) {
        let mut to = self.destination();
        if self.mode == LayoutMode::Focus
            && let Some(photo) = to.first().copied()
        {
            to = gallery_focus_destination(&from, photo);
        }
        self.motion = Some(GalleryMotion::morph(from, to, self.active as u128, false));
    }

    pub fn settle(&mut self) {
        self.motion = None;
    }
    pub fn tick(&mut self, seconds: f32) -> bool {
        let Some(motion) = &mut self.motion else {
            return false;
        };
        if motion.advance(seconds) {
            self.motion = None;
        }
        true
    }
    #[must_use]
    pub fn poses(&self) -> Vec<GalleryPose> {
        self.motion
            .as_ref()
            .map_or_else(|| self.destination(), GalleryMotion::sample)
    }
    #[must_use]
    pub fn hit(&self, point: [f32; 2]) -> Option<usize> {
        let [x, y] = point.map(f64::from);
        self.poses()
            .iter()
            .rev()
            .find(|pose| {
                pose.opacity > 0.05
                    && (pose.rect.min_x..pose.rect.max_x).contains(&x)
                    && (pose.rect.min_y..pose.rect.max_y).contains(&y)
            })
            .and_then(|pose| usize::try_from(pose.key).ok())
    }
    fn camera_mut(&mut self) -> &mut Camera {
        self.motion = None;
        self.cameras.entry(self.mode).or_insert_with(|| Camera {
            viewport_px: Vec2::from_array(self.size),
            ..Camera::default()
        })
    }
    #[must_use]
    pub const fn dragging(&self) -> bool {
        self.drag.is_some() || self.canvas.editing()
    }
    #[must_use]
    pub fn zoom_percent(&self) -> f64 {
        self.cameras.get(&self.mode).map_or(100.0, |c| 100.0 * c.zoom())
    }
    pub fn command(&mut self, command: crate::PhotoViewCommand) -> bool {
        use crate::PhotoViewCommand as C;
        if self.canvas.editing() {
            return match command {
                C::DragTo { position } => self.canvas_move(position),
                C::DragEnd => self.cancel_canvas_gesture(),
                _ => false,
            };
        }
        match command {
            C::DragStart { position } => self.drag = Some(position),
            C::DragTo { position } => {
                let Some(last) = self.drag.replace(position) else {
                    self.drag = None;
                    return false;
                };
                self.pan([position[0] - last[0], position[1] - last[1]]);
            }
            C::DragEnd => return self.drag.take().is_some(),
            C::ZoomBy { anchor, delta_log2 } => {
                self.zoom(anchor.unwrap_or_else(|| self.size.map(|v| v * 0.5)), delta_log2);
            }
            C::PanBy { delta } => self.pan(delta),
            C::Fit | C::ActualSize { .. } | C::ToggleFit { .. } => self.reset_camera(),
        }
        true
    }
    pub fn pan(&mut self, delta: [f32; 2]) {
        self.camera_mut().pan_screen_delta(Vec2::from_array(delta));
    }
    pub fn zoom(&mut self, point: [f32; 2], stops: f64) {
        let min = if self.mode == LayoutMode::Canvas && self.extent.is_some() {
            -24.0
        } else {
            -2.0
        };
        self.camera_mut()
            .zoom_at_with_limits(Vec2::from_array(point), stops, [min, 3.0]);
    }
    pub fn reset_camera(&mut self) {
        if self.mode == LayoutMode::Canvas
            && let Some(r) = self.extent
        {
            self.frame_canvas(r);
            return;
        }
        self.cameras.remove(&self.mode);
        self.motion = None;
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "grid cell indices and viewport dimensions are positive and bounded"
    )]
    fn virtual_grid_poses(&self) -> Vec<GalleryPose> {
        let [w, h] = self.size.map(f64::from);
        let count = self.items.len();
        if count == 0 || w < 2.0 || h < 2.0 {
            return Vec::new();
        }
        let target_cell = 220.0_f64;
        let columns = ((w / target_cell).floor() as usize).clamp(2, 8).min(count);
        let cell_w = w / columns as f64;
        let cell_h = cell_w * 0.82;
        let pad = (cell_w.min(cell_h) * 0.05).clamp(2.0, 12.0);
        let inner_w = (-2.0_f64).mul_add(pad, cell_w).max(1.0);
        let inner_h = (-2.0_f64).mul_add(pad, cell_h).max(1.0);
        let cam = self.cameras.get(&LayoutMode::Grid);
        let overscan = cell_h;
        let mut poses = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            let col = i % columns;
            let row = i / columns;
            let aspect = item.aspect.clamp(0.001, 1000.0);
            let iw = inner_w.min(inner_h * aspect);
            let ih = iw / aspect;
            let base = WorldRect::from_center_size(
                [(col as f64 + 0.5) * cell_w, (row as f64 + 0.5) * cell_h],
                [iw, ih],
            );
            let rect = cam.map_or(base, |cam| {
                let center = base.center();
                let z = cam.zoom();
                WorldRect::from_center_size(
                    [
                        (w.mul_add(-0.5, center[0]) - cam.world_center.x).mul_add(z, w * 0.5),
                        (h.mul_add(-0.5, center[1]) - cam.world_center.y).mul_add(z, h * 0.5),
                    ],
                    [base.width() * z, base.height() * z],
                )
            });
            if rect.max_y < -overscan
                || rect.min_y > h + overscan
                || rect.max_x < -overscan
                || rect.min_x > w + overscan
            {
                continue;
            }
            poses.push(GalleryPose {
                key: item.index as u128,
                rect,
                opacity: 1.0,
                active: item.index == self.active,
            });
        }
        poses.sort_by_key(|pose| pose.active);
        poses
    }

    #[allow(clippy::cast_precision_loss, reason = "a page contains at most 24 photos")]
    fn destination(&self) -> Vec<GalleryPose> {
        if self.virtual_grid && self.mode == LayoutMode::Grid {
            return self.virtual_grid_poses();
        }
        let [w, h] = self.size.map(f64::from);
        let page = self.active / LAYOUT_PAGE_SIZE;
        let mut items: Vec<_> = self
            .items
            .iter()
            .filter(|item| {
                if self.mode == LayoutMode::Canvas && self.extent.is_some() {
                    self.window.contains_key(&item.index)
                } else {
                    item.index / LAYOUT_PAGE_SIZE == page
                }
            })
            .collect();
        if self.mode == LayoutMode::Focus {
            items.retain(|p| p.index == self.active);
        }
        if self.mode == LayoutMode::Compare {
            let reference = self.reference.filter(|&r| r != self.active).or_else(|| {
                items
                    .iter()
                    .find(|p| p.index > self.active)
                    .or_else(|| items.iter().rev().find(|p| p.index < self.active))
                    .map(|p| p.index)
            });
            items = self
                .items
                .iter()
                .filter(|p| p.index == self.active || Some(p.index) == reference)
                .collect();
        }
        if self.mode == LayoutMode::Compare {
            items.sort_by_key(|p| p.index);
        }
        let count = items.len();
        if count == 0 {
            return Vec::new();
        }
        let columns = match self.mode {
            LayoutMode::Focus => 1,
            LayoutMode::Compare => {
                if w >= h {
                    count
                } else {
                    1
                }
            }
            LayoutMode::Grid | LayoutMode::Canvas => (1..=count)
                .find(|&cols| cols as f64 / count.div_ceil(cols) as f64 >= w / h.max(1.0))
                .unwrap_or(count),
        };
        let rows = count.div_ceil(columns);
        let cell = [w / columns as f64, h / rows as f64];
        let mut heights = vec![0.0_f64; columns];
        let mut poses = Vec::with_capacity(count);
        for (i, item) in items.into_iter().enumerate() {
            let aspect = item.aspect.clamp(0.001, 1000.0);
            let mut col = i % columns;
            let row = i / columns;
            let pad = (cell[0].min(cell[1]) * 0.05).clamp(1.0, 12.0);
            let width = (-2.0_f64).mul_add(pad, cell[0]).max(1.0);
            let height = (-2.0_f64).mul_add(pad, cell[1]).max(1.0);
            let iw = width.min(height * aspect);
            let ih = iw / aspect;
            let rect = match self.mode {
                LayoutMode::Focus => self
                    .focus
                    .unwrap_or_else(|| WorldRect::from_center_size([w * 0.5, h * 0.5], [iw, ih])),
                LayoutMode::Canvas if self.extent.is_some() => {
                    let r = self.window[&item.index];
                    let world = if self.overview {
                        r
                    } else if let Some(p) = self.canvas.placement(item.index) {
                        WorldRect::from_center_size(p.center, [p.width, p.width / aspect])
                    } else {
                        let width = r.width().min(r.height() * aspect);
                        WorldRect::from_center_size(r.center(), [width, width / aspect])
                    };
                    world.translated(w * 0.5, h * 0.5)
                }
                LayoutMode::Canvas => {
                    col = (0..columns)
                        .min_by(|&a, &b| heights[a].total_cmp(&heights[b]))
                        .unwrap_or(col);
                    let y = heights[col] + pad;
                    let canvas_width = width.min(1.6 * height * aspect);
                    let canvas_height = canvas_width / aspect;
                    heights[col] = y + canvas_height + pad;
                    self.canvas.placement(item.index).map_or_else(
                        || {
                            WorldRect::from_xywh(
                                (col as f64).mul_add(cell[0], pad),
                                y,
                                canvas_width,
                                canvas_height,
                            )
                        },
                        |place| {
                            WorldRect::from_center_size(
                                [
                                    0.5_f64.mul_add(w, place.center[0]),
                                    0.5_f64.mul_add(h, place.center[1]),
                                ],
                                [place.width, place.width / aspect],
                            )
                        },
                    )
                }
                _ => WorldRect::from_center_size(
                    [(col as f64 + 0.5) * cell[0], (row as f64 + 0.5) * cell[1]],
                    [iw, ih],
                ),
            };
            let rect = self.cameras.get(&self.mode).map_or(rect, |cam| {
                let center = rect.center();
                let z = cam.zoom();
                WorldRect::from_center_size(
                    [
                        (w.mul_add(-0.5, center[0]) - cam.world_center.x).mul_add(z, w * 0.5),
                        (h.mul_add(-0.5, center[1]) - cam.world_center.y).mul_add(z, h * 0.5),
                    ],
                    [rect.width() * z, rect.height() * z],
                )
            });
            poses.push(GalleryPose {
                key: item.index as u128,
                rect,
                opacity: 1.0,
                active: item.index == self.active,
            });
        }
        poses.sort_by_key(|pose| pose.active);
        poses
    }
}
