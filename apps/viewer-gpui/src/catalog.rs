//! The catalogue, read directly from the core (`catalog-store`), without IPC and without writing (lot P1.6).

use std::path::Path;

use catalog_store::CatalogStore;

use crate::error::ViewerError;

/// Recent sources listed in the sidebar.
const RECENT_SOURCES: usize = 64;

/// What the chrome shows of the catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogSummary {
    pub photos: u64,
    pub sources: u64,
    /// Recently scanned sources, most recent first.
    pub recent_sources: Vec<SourceSummary>,
}

/// One source of the sidebar: its folder name and the photos found in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceSummary {
    pub name: String,
    pub photos: u64,
}

/// Opens the catalogue at `path` read-only and summarises it. Runs off the UI thread.
///
/// # Errors
///
/// Returns [`ViewerError::CatalogMissing`] when there is no file, and the typed catalogue errors otherwise.
pub fn read_summary(path: &Path) -> Result<CatalogSummary, ViewerError> {
    if !path.is_file() {
        return Err(ViewerError::CatalogMissing);
    }
    let store = CatalogStore::open_read_only(path)?;
    let recent_sources = store
        .recent_library_roots(RECENT_SOURCES)?
        .into_iter()
        .map(|root| SourceSummary {
            name: root.path.file_name().map_or_else(
                || root.path.to_string_lossy().into_owned(),
                |name| name.to_string_lossy().into_owned(),
            ),
            photos: root.total as u64,
        })
        .collect();
    Ok(CatalogSummary {
        photos: store.asset_count()?,
        sources: store.library_root_count()?,
        recent_sources,
    })
}

/// `count` with French digit grouping (narrow no-break space): `12 345`.
#[must_use]
pub fn group_digits(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3 * 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('\u{202f}');
        }
        grouped.push(digit);
    }
    grouped
}

/// `count` and `noun`, in the French singular for 0 and 1: `0 photo`, `2 photos`.
#[must_use]
pub fn counted(count: u64, noun: &str) -> String {
    let plural = if count > 1 { "s" } else { "" };
    format!("{} {noun}{plural}", group_digits(count))
}

impl CatalogSummary {
    /// The status bar line: `1 204 photos · 3 sources`.
    #[must_use]
    pub fn status_line(&self) -> String {
        format!(
            "{} · {} · catalogue en lecture seule",
            counted(self.photos, "photo"),
            counted(self.sources, "source")
        )
    }
}
