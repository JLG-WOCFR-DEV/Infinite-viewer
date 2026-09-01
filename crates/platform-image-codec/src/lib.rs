//! Safe platform decoder boundaries that are shared by the scanner and media worker.

#[cfg(windows)]
mod windows_heif;

#[cfg(windows)]
pub use windows_heif::{DecodedHeif, HeifDecodeError, HeifMetadata, decode_heif, inspect_heif};
