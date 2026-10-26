//! Errors of the renderer's public API.
//!
//! Each message is the text the API returned as a `String` before the errors were typed, so callers that
//! show or log the message see the same words.

/// A request the renderer rejected. The previous renderer state stays intact.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    #[error("preview dimensions must be greater than zero")]
    EmptyPreview,
    #[error("preview {width}x{height} exceeds photo-detail {max_edge}x{max_edge}")]
    PreviewTooLarge { width: u32, height: u32, max_edge: u32 },
    #[error("preview LOD must be greater than zero")]
    ZeroPreviewLod,
    #[error("preview byte length mismatch: expected {expected}, got {actual}")]
    PreviewLength { expected: u64, actual: usize },
    #[error("invalid overview marks")]
    InvalidOverviewMarks,
    #[error("invalid native resize handles")]
    InvalidResizeHandles,
    #[error("invalid native marquee bounds")]
    InvalidMarquee,
    #[error("invalid native document visuals")]
    InvalidBoardVisuals,
    #[error("native note text capacity exceeded")]
    BoardTextCapacity,
    #[error("invalid native note text tiles")]
    InvalidBoardTextTiles,
    #[error("native note text texture capacity exceeded")]
    BoardTextTextureCapacity,
    #[error("invalid native note text pixels")]
    InvalidBoardTextPixels,
    #[error("color point is outside the photo")]
    ColorPointOutside,
    #[error("photo texture is unavailable")]
    PhotoTextureUnavailable,
    #[error("photo color readback timed out")]
    ColorReadbackTimeout,
    #[error("photo color readback is unavailable")]
    ColorReadbackUnavailable,
    #[error("photo color readback failed")]
    ColorReadbackFailed,
}

/// Callers that still carry `String` errors, such as the frozen V1 shell, keep using `?`.
impl From<RenderError> for String {
    fn from(error: RenderError) -> Self {
        error.to_string()
    }
}
