//! Safe platform decoder boundaries that are shared by the scanner and media worker.

#[cfg(target_os = "macos")]
mod apple_float;
#[cfg(target_os = "linux")]
mod linux_heif;
#[cfg(windows)]
mod windows_heif;

#[cfg(target_os = "macos")]
pub use apple_float::{
    AppleFloatError, AppleFloatSamples, AppleGainMap, AppleGainMapKind, DecodedAppleFloat, apple_gain_map,
    decode_apple_float, decode_apple_float_hdr, decode_apple_float_samples, decode_apple_float_thumbnail,
};
#[cfg(target_os = "linux")]
pub use linux_heif::{DecodedHeif, HeifDecodeError, HeifMetadata, decode_heif, inspect_heif};
#[cfg(windows)]
pub use windows_heif::{DecodedHeif, HeifDecodeError, HeifMetadata, decode_heif, inspect_heif};
