//! v2 cache of decoded previews (phase 2, P2.5; decision D13).
//!
//! An entry is a working-space preview: f16 pixels at most `max_edge` on a side, with their `SourceEncoding` and their
//! gain map, losslessly compressed. It holds nothing about a display, so a change of screen or headroom invalidates
//! nothing: the gain map stays separate and the output pass applies it. Full-resolution pixels are never cached.
//!
//! - **Key:** the BLAKE3 digest of the file, the maximum edge, and [`PIPELINE_VERSION`].
//! - **Damage:** an entry that fails its digest is removed and reported as a miss. A cache can always be rebuilt.
//! - **Budget:** least recently used entries go first, by file date, which a hit refreshes.
//!
//! The storage is `cache-store`'s, under a root of its own: the V1 cache is untouched.

mod entry;
mod resize;
mod store;

pub use resize::{preview, preview_size};
pub use store::{PreviewCache, PreviewKey, Stored};

use thiserror::Error;

/// Bump when decoding or colour conversion changes the samples of any file, or when the entry format changes. Entries
/// of other versions are removed when the cache opens.
pub const PIPELINE_VERSION: u32 = 3;
/// Decision D13.
pub const DEFAULT_MAX_EDGE: u32 = 2048;
/// Decision D13: 2 GiB.
pub const DEFAULT_BUDGET_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// A cache failure. A damaged entry is not one: it is a miss.
#[derive(Debug, Error)]
pub enum CacheError {
    #[error(transparent)]
    Store(#[from] cache_store::CacheError),
    #[error("cache I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("the entry cannot be built: {0}")]
    Entry(String),
    #[error(transparent)]
    Contract(#[from] decoded_image::ContractError),
}
