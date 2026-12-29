//! Offline similarity bench of the roadmap's jalon S. Spike S0 compares references that need no model download:
//! a perceptual hash with a colour histogram, the capture time with a perceptual hash, and Apple's Vision feature
//! prints. It reads a folder of photos and a manifest; it never opens the catalogue and the app does not use it.

pub mod cluster;
pub mod corpus;
pub mod evaluate;
#[cfg(target_os = "macos")]
pub mod feature_print;
pub mod features;
pub mod metrics;
pub mod picture;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum LabError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Decode(#[from] media_decode::DecodeError),
    #[error("{0}")]
    Image(#[from] image::ImageError),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("manifest line {line}: {why}")]
    Manifest { line: usize, why: &'static str },
    #[error("Vision: {0}")]
    Vision(String),
    #[error("{0}")]
    Usage(String),
}

pub type Result<T> = std::result::Result<T, LabError>;
