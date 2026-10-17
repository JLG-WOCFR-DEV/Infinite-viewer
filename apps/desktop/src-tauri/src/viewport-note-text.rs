//! Bounded host admission between the font worker and the native renderer.
use crate::viewport_note_plan::{Content, Plan, Tile};
use board_text::{MAX_BATCH_TILES, TextCompletion, TextWorker};
use renderer_wgpu::{BoardTextUpload, SyntheticRenderer};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Notice {
    #[default]
    Clear,
    Reduced,
    Unavailable,
}

#[cfg(test)]
#[path = "viewport-note-text-tests.rs"]
mod tests;
#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeSnapshot {
    pub board_id: Option<uuid::Uuid>,
    pub revision: Option<u64>,
    pub notice: Notice,
}
#[derive(Default)]
pub struct NoteText {
    pub content: HashMap<u128, Content>,
    worker: Option<TextWorker>,
    scope: u128,
    generation: u64,
    tiles: Vec<Tile>,
    desired: HashSet<u128>,
    inflight: HashSet<u128>,
    failed: HashSet<u128>,
    missing: HashSet<u128>,
    held: Option<TextCompletion>,
    worker_failed: bool,
    plan_failed: bool,
    reduced: bool,
    emitted: Notice,
    emitted_scope: u128,
}
impl NoteText {
    pub fn reconcile(
        &mut self,
        plan: Plan,
        renderer: &mut SyntheticRenderer,
        queue: &wgpu::Queue,
    ) -> Result<(), String> {
        let descriptors = plan.tiles.iter().map(|tile| tile.gpu).collect::<Vec<_>>();
        renderer.set_board_text_tiles(queue, plan.scope, &descriptors)?;
        if self.scope != plan.scope {
            if let Some(worker) = &self.worker {
                let _ = worker.replace(Vec::new());
            }
            self.inflight.clear();
            self.failed.clear();
            self.missing.clear();
            self.held = None;
            // An unexpected worker termination needs a new document scope to restart.
            if self.worker_failed {
                self.worker = None;
                self.worker_failed = false;
            }
        }
        self.scope = plan.scope;
        self.reduced = plan.reduced;
        self.plan_failed = false;
        self.desired = plan.tiles.iter().map(|tile| tile.gpu.key).collect();
        self.failed.retain(|key| self.desired.contains(key));
        self.missing.retain(|key| self.desired.contains(key));
        if self
            .held
            .as_ref()
            .is_some_and(|held| !self.desired.contains(&held.key))
        {
            self.held = None;
        }
        self.tiles = plan.tiles;
        Ok(())
    }
    pub const fn fail_plan(&mut self) {
        self.plan_failed = true;
    }

    pub fn pump(&mut self, renderer: &SyntheticRenderer, notify: &Arc<tokio::sync::Notify>) {
        if !self.inflight.is_empty() || self.held.is_some() || self.worker_failed || self.plan_failed {
            return;
        }
        let requests = self
            .tiles
            .iter()
            .filter(|tile| {
                !renderer.board_text_tile_ready(self.scope, tile.gpu.key)
                    && !self.failed.contains(&tile.gpu.key)
            })
            .take(MAX_BATCH_TILES)
            .map(|tile| tile.request.clone())
            .collect::<Vec<_>>();
        if requests.is_empty() {
            return;
        }
        if self.worker.is_none() {
            let notify = Arc::clone(notify);
            if let Ok(worker) = TextWorker::new(move || notify.notify_one()) {
                self.worker = Some(worker);
            } else {
                self.worker_failed = true;
                return;
            }
        }
        let pending = requests.iter().map(|request| request.key).collect();
        if let Some(worker) = &self.worker {
            match worker.replace(requests) {
                Ok(generation) => {
                    self.generation = generation;
                    self.inflight = pending;
                }
                Err(_) => self.worker_failed = true,
            }
        }
    }

    /// Holds at most one completion outside the worker's eight-result queue.
    pub fn poll(&mut self) -> bool {
        if self.held.is_some() {
            return true;
        }
        for _ in 0..MAX_BATCH_TILES {
            let result = self.worker.as_ref().map(TextWorker::try_next);
            match result {
                Some(Ok(Some(completion))) => self.accept(completion),
                Some(Err(_)) => {
                    self.worker_failed = true;
                    self.inflight.clear();
                    break;
                }
                _ => break,
            }
            if self.held.is_some() {
                return true;
            }
        }
        false
    }
    fn accept(&mut self, completion: TextCompletion) {
        if completion.generation != self.generation {
            return;
        }
        self.inflight.remove(&completion.key);
        if !self.desired.contains(&completion.key) {
            return;
        }
        let valid = completion.result.as_ref().is_ok_and(|tile| {
            tile.key == completion.key
                && self
                    .tiles
                    .iter()
                    .any(|desired| desired.gpu.key == completion.key && desired.gpu.size_px == tile.size_px)
        });
        if !valid {
            self.failed.insert(completion.key);
            return;
        }
        if completion
            .result
            .as_ref()
            .is_ok_and(|tile| tile.missing_glyphs > 0)
        {
            self.missing.insert(completion.key);
        }
        self.held = Some(completion);
    }

    /// At most one nonempty texture upload; stale/empty completions are drained with a batch bound.
    pub fn upload_one(
        &mut self,
        renderer: &mut SyntheticRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) {
        let before = renderer.upload_budget_snapshot().used_uploads;
        for _ in 0..MAX_BATCH_TILES {
            if !self.poll() {
                break;
            }
            let Some(completion) = self.held.take() else { break };
            let result = completion
                .result
                .as_ref()
                .map_err(|_| "note raster failed")
                .and_then(|tile| {
                    renderer
                        .upload_board_text_tile(device, queue, self.scope, completion.key, &tile.rgba)
                        .map_err(|_| "note upload failed")
                });
            match result {
                Ok(BoardTextUpload::Deferred) => {
                    self.held = Some(completion);
                    break;
                }
                Ok(BoardTextUpload::Accepted | BoardTextUpload::Stale) => {}
                Err(_) => {
                    self.failed.insert(completion.key);
                }
            }
            if renderer.upload_budget_snapshot().used_uploads > before {
                break;
            }
        }
    }
    pub fn notice(&self) -> Notice {
        if self.plan_failed || self.worker_failed || !self.failed.is_empty() || !self.missing.is_empty() {
            Notice::Unavailable
        } else if self.reduced {
            Notice::Reduced
        } else {
            Notice::Clear
        }
    }
    pub fn take_notice(&mut self) -> Option<Notice> {
        let notice = self.notice();
        if notice == self.emitted && self.scope == self.emitted_scope {
            None
        } else {
            self.emitted = notice;
            self.emitted_scope = self.scope;
            Some(notice)
        }
    }
    pub fn snapshot(&self, renderer: &SyntheticRenderer) -> serde_json::Value {
        serde_json::json!({"desiredTiles":self.tiles.len(),"readyTiles":self.tiles.iter().filter(|tile|renderer.board_text_tile_ready(self.scope,tile.gpu.key)).count(),"inflightTiles":self.inflight.len(),"heldTiles":usize::from(self.held.is_some()),"failedTiles":self.failed.len(),"missingGlyphTiles":self.missing.len(),"notice":self.notice()})
    }
}
