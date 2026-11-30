//! Resolves durable native-path edits to the current session’s spatial IDs.
use crate::{canvas_store::Snapshot, photo_session::PhotoSession};
use std::{collections::HashMap, path::PathBuf};
use viewport_engine::{CanvasIndex, WorldRect};

pub struct Index {
    pub tree: CanvasIndex,
    paths: HashMap<PathBuf, usize>,
    revision: Option<i64>,
    pub total: usize,
}

impl Index {
    pub fn build(photos: &PhotoSession, total: usize) -> rusqlite::Result<Self> {
        let paths = (0..total).filter_map(|i| Some((photos.path_at(i)?, i))).collect();
        Ok(Self {
            tree: CanvasIndex::build(total)?,
            paths,
            revision: None,
            total,
        })
    }
    pub fn sync(&mut self, state: &Snapshot) -> rusqlite::Result<()> {
        if self.revision != Some(state.revision) {
            let rects = state
                .placements
                .iter()
                .filter_map(|(path, p)| {
                    let i = *self.paths.get(path)?;
                    // Old journal rows have no aspect. Enclose even the tallest supported portrait.
                    let aspect = state
                        .aspects
                        .get(path)
                        .copied()
                        .unwrap_or(0.001)
                        .clamp(0.001, 1000.0);
                    Some((
                        i,
                        WorldRect::from_center_size(p.center, [p.width, p.width / aspect]),
                    ))
                })
                .collect();
            self.tree.update(rects)?;
            self.revision = Some(state.revision);
        }
        Ok(())
    }
}
