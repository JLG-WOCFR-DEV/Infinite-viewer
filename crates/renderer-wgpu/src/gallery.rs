//! Native presentation geometry. Texture ownership stays in the renderer throughout transitions.

use super::{
    Camera, HashMap, HashSet, LayoutMode, RenderInstance, SceneAsset, SceneView, SyntheticRenderer,
    WorldRect, canvas_layout_rect_map, generate_scene_instances, scene_rect_for_asset,
};
use viewport_engine::{GalleryMotion, GalleryPose, gallery_focus_destination};

#[derive(Debug, Clone, Default)]
pub struct GallerySnapshot {
    pub poses: Vec<GalleryPose>,
    assets: Vec<SceneAsset>,
}

#[derive(Debug, Clone, Copy, Default)]
struct GalleryViewport {
    camera: Camera,
    origin: [f64; 2],
}

impl GalleryViewport {
    fn to_screen(self, world: [f64; 4]) -> WorldRect {
        let zoom = self.camera.log2_zoom.exp2();
        WorldRect::from_xywh(
            (world[0] - self.camera.world_center.x).mul_add(
                zoom,
                f64::from(self.camera.viewport_px.x).mul_add(0.5, self.origin[0]),
            ),
            (world[1] - self.camera.world_center.y).mul_add(
                zoom,
                f64::from(self.camera.viewport_px.y).mul_add(0.5, self.origin[1]),
            ),
            world[2] * zoom,
            world[3] * zoom,
        )
    }

    fn to_world(self, screen: WorldRect) -> [f64; 4] {
        let zoom = self.camera.log2_zoom.exp2();
        [
            (f64::from(self.camera.viewport_px.x).mul_add(-0.5, screen.min_x - self.origin[0]) / zoom
                + self.camera.world_center.x),
            (f64::from(self.camera.viewport_px.y).mul_add(-0.5, screen.min_y - self.origin[1]) / zoom
                + self.camera.world_center.y),
            (screen.width() / zoom),
            (screen.height() / zoom),
        ]
    }
}

#[derive(Default)]
pub struct GalleryPresentation {
    viewport: GalleryViewport,
    motion: Option<GalleryMotion>,
    assets: HashMap<u128, SceneAsset>,
    focus: bool,
    needs_refresh: bool,
}

impl SyntheticRenderer {
    /// Capture what is actually displayed, including an interrupted motion and hidden neighbours.
    #[must_use]
    pub fn gallery_snapshot(&self) -> GallerySnapshot {
        let poses = self
            .gallery
            .motion
            .as_ref()
            .map_or_else(|| self.gallery_layout_poses(), GalleryMotion::sample);
        let mut assets = self.gallery.assets.clone();
        assets.extend(self.scene_assets.iter().map(|asset| (asset.asset_key, *asset)));
        GallerySnapshot {
            poses,
            assets: assets.into_values().collect(),
        }
    }

    fn gallery_layout_poses(&self) -> Vec<GalleryPose> {
        let canvas = canvas_layout_rect_map(self.layout_mode, &self.scene_assets);
        self.scene_assets
            .iter()
            .filter(|asset| self.layout_mode != LayoutMode::Focus || asset.active)
            .map(|asset| {
                let rect = scene_rect_for_asset(self.layout_mode, asset, asset.layout_index, 0, &canvas);
                GalleryPose {
                    key: asset.asset_key,
                    rect: self.gallery.viewport.to_screen(rect),
                    opacity: 1.0,
                    active: asset.active,
                }
            })
            .collect()
    }

    pub fn hold_gallery(&mut self, snapshot: GallerySnapshot) {
        self.gallery.focus = self.layout_mode == LayoutMode::Focus;
        self.gallery.assets = snapshot
            .assets
            .into_iter()
            .map(|asset| (asset.asset_key, asset))
            .collect();
        self.gallery.motion = Some(GalleryMotion::hold(snapshot.poses));
    }

    pub fn scale_gallery(&mut self, anchor: [f64; 2], factor: f64) {
        let mut snapshot = self.gallery_snapshot();
        snapshot.poses = snapshot
            .poses
            .into_iter()
            .map(|pose| pose.scaled(anchor, factor))
            .collect();
        self.gallery.focus = false;
        self.hold_gallery(snapshot);
    }

    pub fn translate_gallery(&mut self, delta: [f64; 2]) {
        if let Some(motion) = &mut self.gallery.motion {
            motion.translate(delta);
        }
    }

    pub fn begin_gallery_reflow(&mut self, from: GallerySnapshot, duration: f32) {
        let to = self.gallery_layout_poses();
        self.hold_gallery(from.clone());
        self.gallery.focus = false;
        self.gallery.motion = Some(GalleryMotion::between(from.poses, to, duration));
    }

    pub fn begin_gallery_focus(&mut self, from: GallerySnapshot, opening: bool, duration: f32) {
        let layout = self.gallery_layout_poses();
        let photo = if opening { &layout } else { &from.poses }
            .iter()
            .find(|pose| pose.active)
            .copied();
        let Some(photo) = photo else {
            self.cancel_gallery();
            return;
        };
        let (start, to) = if opening {
            let to = gallery_focus_destination(&from.poses, photo);
            (from.poses.clone(), to)
        } else {
            let mut start = gallery_focus_destination(&layout, photo);
            // Interrupted opening: use actual opacity and geometry for every existing neighbour.
            let displayed: HashMap<_, _> = from.poses.iter().map(|pose| (pose.key, *pose)).collect();
            for pose in &mut start {
                if let Some(previous) = displayed.get(&pose.key) {
                    *pose = *previous;
                }
            }
            (start, layout)
        };
        self.hold_gallery(from);
        for asset in self.gallery.assets.values_mut() {
            asset.active = asset.asset_key == photo.key;
        }
        self.gallery.focus = true;
        self.gallery.motion = Some(GalleryMotion::between(start, to, duration));
    }

    #[must_use]
    pub fn gallery_is_animating(&self) -> bool {
        self.gallery
            .motion
            .as_ref()
            .is_some_and(GalleryMotion::is_animating)
    }

    pub fn tick_gallery(&mut self, queue: &wgpu::Queue, seconds: f32) -> bool {
        let was_animating = self.gallery_is_animating();
        if self
            .gallery
            .motion
            .as_mut()
            .is_some_and(|motion| motion.advance(seconds))
        {
            self.cancel_gallery();
            // Release retained detail/thumbnail textures only after the image has returned.
            self.set_scene(queue, &self.scene_assets.clone());
        }
        was_animating
    }

    pub fn cancel_gallery(&mut self) {
        self.gallery.needs_refresh |= self.gallery.motion.is_some();
        self.gallery.motion = None;
        self.gallery.assets.clear();
        self.gallery.focus = false;
    }

    pub const fn set_gallery_viewport(&mut self, camera: Camera, origin: [f64; 2]) {
        self.gallery.viewport = GalleryViewport { camera, origin };
    }

    pub fn prepare_gallery_frame(&mut self, queue: &wgpu::Queue) {
        if self.gallery.motion.is_some() || self.gallery.needs_refresh {
            self.rebuild_instances(queue, self.stats.instance_count.max(1));
            self.gallery.needs_refresh = false;
        }
    }

    /// Continue a direct pan/zoom at the active image's displayed pose, without snapping to its target.
    #[must_use]
    pub fn gallery_displayed_camera(&self) -> Option<Camera> {
        let pose = self
            .gallery
            .motion
            .as_ref()?
            .sample()
            .into_iter()
            .find(|pose| pose.active)?;
        let rect = self.asset_rect(pose.key)?;
        let zoom = pose.rect.width() / rect[2].max(f64::EPSILON);
        let center = pose.rect.center();
        let mut camera = self.gallery.viewport.camera;
        camera.log2_zoom = zoom.log2();
        camera.world_center.x = rect[2].mul_add(0.5, rect[0])
            - f64::from(camera.viewport_px.x).mul_add(-0.5, center[0] - self.gallery.viewport.origin[0])
                / zoom;
        camera.world_center.y = rect[3].mul_add(0.5, rect[1])
            - f64::from(camera.viewport_px.y).mul_add(-0.5, center[1] - self.gallery.viewport.origin[1])
                / zoom;
        Some(camera)
    }

    pub(super) const fn gallery_has_presentation(&self) -> bool {
        self.gallery.motion.is_some()
    }

    pub(super) fn gallery_hit_test(&self, point: [f64; 2]) -> Option<u128> {
        let motion = self.gallery.motion.as_ref()?;
        let point = self.gallery.viewport.to_screen([point[0], point[1], 0.0, 0.0]);
        motion
            .sample()
            .into_iter()
            .rev()
            .find(|pose| {
                pose.opacity > 0.01
                    && (self.layout_mode != LayoutMode::Focus || pose.active)
                    && pose.rect.intersects(point)
            })
            .map(|pose| pose.key)
    }

    pub(super) fn gallery_media_key(&self, instance_key: u128) -> Option<u128> {
        self.gallery
            .assets
            .get(&instance_key)
            .map(|asset| asset.media_key)
    }

    pub(super) fn retain_gallery_textures(&self, resident: &mut HashSet<u128>, detail: &mut HashSet<u128>) {
        for asset in self.gallery.assets.values() {
            resident.insert(asset.media_key);
            if self.gallery.focus && asset.active {
                detail.insert(asset.media_key);
            }
        }
    }

    pub(super) fn gallery_instances(&self) -> Option<Vec<RenderInstance>> {
        let motion = self.gallery.motion.as_ref()?;
        let current: HashMap<_, _> = self
            .scene_assets
            .iter()
            .map(|asset| (asset.asset_key, asset))
            .collect();
        let mut poses = Vec::new();
        let assets: Vec<_> = motion
            .sample()
            .into_iter()
            .filter_map(|pose| {
                if pose.opacity <= 0.001 {
                    return None;
                }
                let mut asset = *current
                    .get(&pose.key)
                    .copied()
                    .or_else(|| self.gallery.assets.get(&pose.key))?;
                asset.grid_rect = Some(self.gallery.viewport.to_world(pose.rect));
                asset.active = pose.active;
                asset.selected &= !self.gallery.focus;
                poses.push(pose);
                Some(asset)
            })
            .take(self.capacity as usize)
            .collect();
        let mut instances = generate_scene_instances(
            SceneView {
                layout_mode: LayoutMode::Grid,
                origin: self.render_origin,
            },
            &assets,
            &self.atlas_allocations,
            1.0,
            self.compare_detail,
            self.photo_detail.as_ref(),
            &self.placeholder_colors,
        );
        for (instance, pose) in instances.iter_mut().zip(poses) {
            instance.color[3] *= pose.opacity;
        }
        Some(instances)
    }
}
