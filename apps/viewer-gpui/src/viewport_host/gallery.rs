//! The native gallery retains one page of HDR thumbnails and at most one comparison reference.
use super::ViewportHost;
use crate::image_service::{ImageService, Ticket};
use media_transport::Cancellation;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use viewport_engine::{LayoutMode, LayoutPhoto, PhotoLayouts};
use viewport_renderer::{ImageUploader, Limits, SceneTile, UploadedImage, prepare};

struct Thumbnail {
    texture: UploadedImage,
    aspect: f64,
    follows_headroom: bool,
}
pub struct ThumbnailJob {
    overview: bool,
    edge: u32,
    generation: u64,
    index: usize,
    path: PathBuf,
    images: ImageService,
    uploader: ImageUploader,
    headroom: f32,
    cancel: Cancellation,
}
pub struct ThumbnailResult {
    generation: u64,
    index: usize,
    thumbnail: Option<Thumbnail>,
}

impl ThumbnailJob {
    pub fn run(self) -> ThumbnailResult {
        let thumbnail = self
            .images
            .gallery_image(&self.path, &self.cancel)
            .ok()
            .and_then(|image| {
                let aspect = f64::from(image.width()) / f64::from(image.height());
                let mut prepared = prepare(
                    &image,
                    self.headroom,
                    Limits {
                        max_pixels: u64::from(self.edge).pow(2),
                        max_edge: self.edge,
                    },
                )
                .ok()?;
                if self.overview {
                    prepared = prepared.dominant_swatch();
                }
                Some(Thumbnail {
                    texture: self.uploader.upload(&prepared),
                    aspect,
                    follows_headroom: prepared.follows_headroom(),
                })
            });
        ThumbnailResult {
            generation: self.generation,
            index: self.index,
            thumbnail,
        }
    }
}

const MAX_IN_FLIGHT_THUMBNAILS: usize = 4;

#[derive(Default)]
pub(super) struct Gallery {
    pub(super) layouts: PhotoLayouts,
    overview: bool,
    collection: u64,
    generation: u64,
    entries: Vec<(usize, PathBuf)>,
    active: usize,
    reference: Option<usize>,
    pub(super) ticket: Option<Ticket>,
    thumbnails: HashMap<usize, Thumbnail>,
    failed: HashSet<usize>,
    in_flight: HashMap<usize, Cancellation>,
    headroom: Option<f32>,
    pub(super) focus_pending: bool,
}

impl Gallery {
    fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        for (_, cancel) in self.in_flight.drain() {
            cancel.cancel();
        }
    }
    fn refresh(&mut self, active_aspect: Option<f64>) {
        let photos = self
            .entries
            .iter()
            .map(|(index, _)| LayoutPhoto {
                index: *index,
                aspect: active_aspect
                    .filter(|_| *index == self.active)
                    .or_else(|| self.thumbnails.get(index).map(|t| t.aspect))
                    .unwrap_or(1.5),
            })
            .collect();
        self.layouts.items(photos, self.active, self.reference);
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "screen-space rectangles use f64 in the engine and f32 in the shader"
    )]
    pub(super) fn tiles(&self, full: Option<&UploadedImage>, scale: f32) -> Option<Vec<SceneTile>> {
        if !(self.layouts.needs_scene() || self.focus_pending && full.is_none()) {
            return None;
        }
        Some(
            self.layouts
                .poses()
                .into_iter()
                .filter_map(|pose| {
                    let index = usize::try_from(pose.key).ok()?;
                    let texture = full
                        .filter(|_| index == self.active && !self.layouts.canvas_overview())
                        .or_else(|| self.thumbnails.get(&index).map(|t| &t.texture))
                        .cloned();
                    let r = pose.rect;
                    Some(SceneTile {
                        texture,
                        rect: [r.min_x, r.min_y, r.width(), r.height()].map(|v| v as f32 * scale),
                        opacity: pose.opacity,
                        active: if self.layouts.mode() == LayoutMode::Canvas && !self.layouts.moving() {
                            self.layouts.canvas_selected(index)
                        } else {
                            pose.active
                        },
                    })
                })
                .collect(),
        )
    }
}

impl Drop for Gallery {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl ViewportHost {
    pub(crate) fn configure_gallery(
        &mut self,
        collection: u64,
        entries: Vec<(usize, PathBuf)>,
        active: usize,
        reference: Option<usize>,
    ) {
        let g = &mut self.gallery;
        if collection != g.collection {
            let generation = g.generation.wrapping_add(1);
            let ticket = g.ticket;
            *g = Gallery::default();
            g.collection = collection;
            g.generation = generation;
            g.ticket = ticket;
        }
        let overview = g.layouts.canvas_overview();
        if g.overview != overview {
            g.cancel();
            g.thumbnails.clear();
            g.failed.clear();
            g.overview = overview;
        }
        if g.entries != entries {
            if g.entries.iter().any(|(index, path)| {
                g.layouts.canvas_selected(*index)
                    && !entries
                        .iter()
                        .any(|(new_index, new_path)| new_index == index && new_path == path)
            }) {
                g.layouts.clear_canvas_selection();
            }
            g.cancel();
            g.thumbnails.retain(|idx, _| {
                entries
                    .iter()
                    .any(|(i, p)| i == idx && g.entries.iter().any(|(old, path)| old == i && path == p))
            });
            g.failed.clear();
            g.entries = entries;
        }
        g.active = active;
        g.reference = reference;
        self.refresh_gallery();
        self.force = true;
    }
    pub(super) fn refresh_gallery(&mut self) {
        let aspect = self
            .viewed
            .as_ref()
            .filter(|(ticket, _)| Some(*ticket) == self.gallery.ticket)
            .map(|(_, img)| f64::from(img.width()) / f64::from(img.height()));
        self.gallery.refresh(aspect);
    }
    pub(crate) const fn gallery_request(&mut self, ticket: Ticket) {
        self.gallery.ticket = Some(ticket);
    }
    #[must_use]
    pub const fn layout_mode(&self) -> LayoutMode {
        self.gallery.layouts.mode()
    }
    pub(crate) fn switch_layout(&mut self, mode: LayoutMode, instant: bool) {
        self.layout_geometry();
        self.gallery.focus_pending = mode == LayoutMode::Focus;
        self.gallery.layouts.switch(mode, instant);
        self.force = true;
        self.present_async();
    }
    pub const fn canvas_layouts(&self) -> &PhotoLayouts {
        &self.gallery.layouts
    }
    pub(crate) const fn canvas_layouts_mut(&mut self) -> &mut PhotoLayouts {
        &mut self.gallery.layouts
    }
    pub(crate) fn hit_photo(&self, point: [f32; 2]) -> Option<usize> {
        self.gallery.layouts.hit(point)
    }
    pub(crate) fn next_thumbnail(&mut self) -> Option<ThumbnailJob> {
        let g = &mut self.gallery;
        let layer = self.layer.as_ref()?;
        let headroom = layer.surface.headroom().effective();
        if g.headroom.is_some_and(|h| (h - headroom).abs() > f32::EPSILON) {
            // Regular thumbnails evaluate gain maps on the GPU directly from `target.headroom`;
            // only baked 1x1 overview swatches need re-preparation when headroom changes.
            if g.overview {
                g.cancel();
                g.thumbnails.retain(|_, t| !t.follows_headroom);
                g.failed.clear();
            }
            self.force = true;
        }
        g.headroom = Some(headroom);
        if !g.layouts.needs_scene() || g.in_flight.len() >= MAX_IN_FLIGHT_THUMBNAILS {
            return None;
        }
        let (index, path) = g
            .entries
            .iter()
            .filter(|(i, _)| {
                g.layouts.mode() != LayoutMode::Compare || *i == g.active || Some(*i) == g.reference
            })
            .filter(|(i, _)| {
                !g.thumbnails.contains_key(i) && !g.failed.contains(i) && !g.in_flight.contains_key(i)
            })
            .min_by_key(|(i, _)| (*i != g.active, Some(*i) != g.reference, i.abs_diff(g.active)))?;
        let images = self.images.clone()?;
        let cancel = Cancellation::default();
        g.in_flight.insert(*index, cancel.clone());
        Some(ThumbnailJob {
            overview: g.overview,
            edge: if g.overview {
                32
            } else if g.layouts.spatial_canvas() {
                384
            } else {
                768
            },
            generation: g.generation,
            index: *index,
            path: path.clone(),
            images,
            uploader: layer
                .images
                .uploader(layer.surface.device(), layer.surface.queue()),
            headroom,
            cancel,
        })
    }
    pub(crate) fn accept_thumbnail(&mut self, result: ThumbnailResult) {
        let g = &mut self.gallery;
        if g.generation != result.generation {
            return;
        }
        g.in_flight.remove(&result.index);
        if let Some(thumbnail) = result.thumbnail {
            g.thumbnails.insert(result.index, thumbnail);
        } else {
            g.failed.insert(result.index);
        }
        self.refresh_gallery();
        self.force = true;
    }
    #[cfg(feature = "autotest")]
    pub(crate) fn rendered_photo_count(&self) -> usize {
        self.layer.as_ref().map_or(0, |layer| layer.images.photo_count())
    }
    pub(crate) fn missing_thumbnails(&self) -> usize {
        self.gallery.failed.len()
    }
}
