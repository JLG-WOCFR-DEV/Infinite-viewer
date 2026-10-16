use super::{LayoutMode, ViewportHost, ViewportInputEvent, ViewportSyncPayload};
use renderer_wgpu::GallerySnapshot;
use viewport_engine::{GALLERY_DENSITY_SETTLE_SECONDS, GALLERY_FOCUS_SECONDS, GALLERY_REFLOW_SECONDS};

pub(super) struct PendingGalleryFocus {
    pub snapshot: GallerySnapshot,
    pub opening: bool,
}

pub(super) struct PendingGridDensity {
    remaining: f32,
    anchor: Option<(u128, f64, f64)>,
}

impl ViewportHost {
    pub(super) fn prepare_gallery_layout(&mut self, payload: &ViewportSyncPayload) {
        let previous = self.last_payload.layout_mode;
        if payload.reduced_motion {
            self.renderer.tick_gallery(&self.queue, f32::MAX);
            if self.grid_density_pending.take().is_some() {
                self.renderer.cancel_gallery();
                self.refresh_grid_layout(true);
            }
        }
        if previous == payload.layout_mode {
            return;
        }
        if self.grid_density_pending.is_some() {
            self.settle_grid_density();
        }
        self.gallery_focus_pending = None;
        if matches!(
            (previous, payload.layout_mode),
            (LayoutMode::Grid, LayoutMode::Focus) | (LayoutMode::Focus, LayoutMode::Grid)
        ) {
            let snapshot = self.renderer.gallery_snapshot();
            if !snapshot.poses.is_empty() {
                self.renderer.hold_gallery(snapshot.clone());
                self.gallery_focus_pending = Some(PendingGalleryFocus {
                    snapshot,
                    opening: payload.layout_mode == LayoutMode::Focus,
                });
            }
        } else {
            self.renderer.cancel_gallery();
        }
    }

    pub(super) fn prepare_gallery_frame(&mut self) {
        let payload = &self.last_payload;
        self.renderer.set_gallery_viewport(
            self.controller.camera,
            [f64::from(payload.viewport.x), f64::from(payload.viewport.y)],
        );
        let ready = self
            .gallery_focus_pending
            .as_ref()
            .is_some_and(|pending| !pending.opening || self.fitted_focus_asset.is_some());
        if ready && let Some(pending) = self.gallery_focus_pending.take() {
            let duration = if payload.reduced_motion {
                0.0
            } else {
                GALLERY_FOCUS_SECONDS
            };
            self.renderer
                .begin_gallery_focus(pending.snapshot, pending.opening, duration);
            if payload.reduced_motion {
                self.renderer.tick_gallery(&self.queue, 0.0);
            }
        }
        self.renderer.prepare_gallery_frame(&self.queue);
    }

    pub(super) fn interrupt_gallery_input(&mut self, event: ViewportInputEvent) {
        if self.last_payload.layout_mode != LayoutMode::Focus {
            return;
        }
        if matches!(
            event,
            ViewportInputEvent::PointerDown { .. }
                | ViewportInputEvent::ScrollPan { .. }
                | ViewportInputEvent::Zoom { .. }
        ) && let Some(camera) = self.renderer.gallery_displayed_camera()
        {
            self.controller.set_camera(camera);
            self.gallery_focus_pending = None;
            self.renderer.cancel_gallery();
        }
    }

    pub(super) fn change_grid_density(&mut self, target: f64, anchor: [f64; 2]) {
        let previous = self.grid_target_height;
        self.grid_target_height = target.clamp(64.0, 512.0);
        if self.last_payload.reduced_motion {
            self.grid_density_pending = None;
            self.renderer.cancel_gallery();
            self.refresh_grid_layout(true);
            return;
        }
        let factor = self.grid_target_height / previous;
        if (factor - 1.0).abs() < f64::EPSILON {
            return;
        }
        let snapshot = self.renderer.gallery_snapshot();
        let anchor_item = snapshot
            .poses
            .iter()
            .filter(|pose| pose.opacity > 0.5)
            .min_by(|left, right| {
                let distance = |pose: &viewport_engine::GalleryPose| {
                    let center = pose.rect.center();
                    (center[0] - anchor[0]).hypot(center[1] - anchor[1])
                };
                distance(left).total_cmp(&distance(right))
            })
            .map(|pose| {
                (
                    pose.key,
                    ((anchor[1] - pose.rect.min_y) / pose.rect.height().max(1.0)).clamp(0.0, 1.0),
                    anchor[1],
                )
            });
        self.renderer.scale_gallery(anchor, factor);
        self.grid_density_pending = Some(PendingGridDensity {
            remaining: GALLERY_DENSITY_SETTLE_SECONDS,
            anchor: anchor_item,
        });
    }

    pub(super) fn tick_gallery_motion(&mut self, seconds: f32) -> bool {
        let changed = self.renderer.tick_gallery(&self.queue, seconds);
        let Some(pending) = &mut self.grid_density_pending else {
            return changed;
        };
        pending.remaining -= seconds;
        if pending.remaining <= 0.0 {
            self.settle_grid_density();
        }
        true
    }

    pub(super) fn scroll_gallery(&mut self, delta_y: f64) {
        self.renderer.translate_gallery([0.0, delta_y]);
        if let Some(pending) = &mut self.grid_density_pending
            && let Some((_, _, screen_y)) = &mut pending.anchor
        {
            *screen_y += delta_y;
        }
    }

    fn settle_grid_density(&mut self) {
        let Some(pending) = self.grid_density_pending.take() else {
            return;
        };
        let snapshot = self.renderer.gallery_snapshot();
        self.refresh_grid_layout(true);
        if let Some((key, fraction, screen_y)) = pending.anchor
            && let Some(rect) = self.renderer.asset_rect(key)
        {
            self.controller.camera.world_center.y = rect[3].mul_add(fraction, rect[1])
                - f64::from(self.controller.camera.viewport_px.y)
                    .mul_add(-0.5, screen_y - f64::from(self.last_payload.viewport.y));
            self.constrain_grid_camera();
        }
        self.renderer.set_gallery_viewport(
            self.controller.camera,
            [
                f64::from(self.last_payload.viewport.x),
                f64::from(self.last_payload.viewport.y),
            ],
        );
        self.renderer
            .begin_gallery_reflow(snapshot, GALLERY_REFLOW_SECONDS);
    }
}

#[cfg(feature = "e2e")]
impl ViewportHost {
    pub fn e2e_gallery_trace(&mut self, action: &str) -> Result<serde_json::Value, String> {
        match action {
            "start" => {
                self.gallery_trace = Some(Vec::new());
                Ok(serde_json::Value::Null)
            }
            "read" => Ok(serde_json::json!(self.gallery_trace.take().unwrap_or_default())),
            "status" => Ok(serde_json::json!({ "animating": self.is_animating(),
                "pending": self.gallery_focus_pending.is_some(),
                "frames": self.gallery_trace.as_ref().map_or(0, Vec::len) })),
            _ => Err("unknown gallery trace action".to_owned()),
        }
    }

    pub(super) fn record_gallery_trace(&mut self) {
        let Some(trace) = &mut self.gallery_trace else {
            return;
        };
        if trace.len() >= 240 {
            return;
        }
        let snapshot = self.renderer.gallery_snapshot();
        trace.push(serde_json::json!({
            "layout": self.last_payload.layout_mode,
            "frame": self.renderer.stats().frame_index,
            "motion": self.renderer.gallery_is_animating(),
            "densityPending": self.grid_density_pending.is_some(),
            "viewport": self.last_payload.viewport,
            "poses": snapshot.poses.iter().take(64).map(|pose| serde_json::json!({
                "key": pose.key.to_string(), "rect": pose.rect.to_xywh(),
                "opacity": pose.opacity, "active": pose.active,
            })).collect::<Vec<_>>()
        }));
    }
}
