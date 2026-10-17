use super::geometry::{self, Geometry};
use crate::viewport_board_runtime::MAX_BOARD_RESIDENT_NODES;

/// A fixed 1,024-bit mask per resident note. Only later, intersecting opaque notes are candidates.
pub(super) struct Candidates {
    words: [u64; MAX_BOARD_RESIDENT_NODES.div_ceil(64)],
    any: bool,
}
impl Candidates {
    /// A completely hidden note is omitted before attempting any raster resolution.
    pub(super) fn prepare(index: usize, note: &Geometry, all: &[Option<Geometry>]) -> Option<Self> {
        let corners = note.corners([0.0, 0.0, 1.0, 1.0]);
        let mut result = Self {
            words: [0; MAX_BOARD_RESIDENT_NODES.div_ceil(64)],
            any: false,
        };
        for (offset, candidate) in all[index + 1..].iter().enumerate() {
            let Some(candidate) = candidate else { continue };
            if !candidate.intersects(note) {
                continue;
            }
            if candidate.covers(&corners, note.bounds) {
                return None;
            }
            let key = index + 1 + offset;
            result.words[key / 64] |= 1 << (key % 64);
            result.any = true;
        }
        Some(result)
    }
    pub(super) fn covers(&self, note: &Geometry, local: [f64; 4], all: &[Option<Geometry>]) -> bool {
        if !self.any {
            return false;
        }
        let corners = note.corners(local);
        let bounds = geometry::bounds(&corners);
        self.words.iter().enumerate().any(|(index, word)| {
            let mut word = *word;
            while word != 0 {
                let bit = word.trailing_zeros() as usize;
                let key = index * 64 + bit;
                if all[key].is_some_and(|candidate| candidate.covers(&corners, bounds)) {
                    return true;
                }
                word &= word - 1;
            }
            false
        })
    }
}
