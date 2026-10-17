//! Bounded note-text tiles. No Tauri, document storage, camera or image-codec dependency.
mod raster;
mod worker;
pub use raster::TextRasterizer;
use std::sync::Arc;
pub use worker::{TextCompletion, TextWorker};

pub const MAX_TEXT_BYTES: usize = 8_192;
pub const MAX_TILE_EDGE: u16 = 512;
pub const MAX_BATCH_TILES: usize = 8;
pub const FONT_SIZE: f32 = 16.0;
pub const LINE_HEIGHT: f32 = 22.0;
pub const TEXT_PADDING: f32 = 12.0;

/// A caller-owned identity binds a tile to its document, text, theme and local region.
/// Origin is in raster pixels relative to the note's upper-left corner, independent of world position.
#[derive(Clone, Debug)]
pub struct TextTileRequest {
    pub key: u128,
    pub text: Arc<str>,
    pub note_size: [f32; 2],
    pub origin_px: [f64; 2],
    pub scale: f32,
    pub size_px: [u16; 2],
    pub foreground: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TextError {
    #[error("invalid note text tile")]
    InvalidRequest,
    #[error("note text work limit reached")]
    Capacity,
    #[error("note text work superseded")]
    Superseded,
    #[error("note text worker unavailable")]
    WorkerUnavailable,
    #[error("note text raster unavailable")]
    RasterUnavailable,
}

impl TextTileRequest {
    /// Validate before allocating pixels or submitting work.
    /// # Errors
    /// Rejects invalid text, geometry, scale or tile dimensions.
    pub fn validate(&self) -> Result<(), TextError> {
        if self.text.len() > MAX_TEXT_BYTES
            || self
                .text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            || self
                .note_size
                .iter()
                .any(|v| !v.is_finite() || !(1.0..=1_000_000_000.0).contains(v))
            || self
                .origin_px
                .iter()
                .any(|v| !v.is_finite() || v.abs() > 1.0e12 || v.fract() != 0.0)
            || !self.scale.is_finite()
            || !(1.0 / 64.0..=32.0).contains(&self.scale)
            || self.size_px.iter().any(|&v| v == 0 || v > MAX_TILE_EDGE)
        {
            return Err(TextError::InvalidRequest);
        }
        Ok(())
    }
}

/// Straight-alpha sRGB pixels, including color glyphs. Never transported through UI commands.
#[derive(Debug)]
pub struct TextTile {
    pub key: u128,
    pub size_px: [u16; 2],
    pub rgba: Vec<u8>,
    pub missing_glyphs: usize,
    pub layout_lines: usize,
}

#[cfg(test)]
mod bench;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "worker-bench.rs"]
mod worker_bench;
