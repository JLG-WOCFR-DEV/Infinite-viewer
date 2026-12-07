//! Identity and data locations of the v2 preview.
//!
//! They differ from the V1, so the two apps run side by side (decision D2): the preview has its own bundle ID,
//! data directory and log, and only reads the V1 catalogue.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::error::ViewerError;

/// Name shown in the menu bar, the window title and the About dialog.
pub const APP_NAME: &str = "Infinite Viewer Preview";
/// Bundle identifier of the preview, also the name of its data directory.
pub const BUNDLE_ID: &str = "fr.jlgwocfr.infinite-viewer.preview";
/// Bundle identifier of the V1 (`apps/desktop/src-tauri/tauri.conf.json`), whose data directory holds the catalogue.
pub const V1_BUNDLE_ID: &str = "fr.jlgwocfr.infinite-viewer";
/// Overrides the preview data directory, for tests and fixtures.
pub const DATA_DIR_ENV: &str = "INFINITE_VIEWER_PREVIEW_DATA_DIR";
/// Overrides the catalogue to read, for tests and fixtures.
pub const CATALOG_ENV: &str = "INFINITE_VIEWER_PREVIEW_CATALOG";

/// Where the preview keeps its files and where it reads the catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// The preview's own data directory.
    pub data: PathBuf,
    /// Rotating diagnostic log, under [`Self::data`].
    pub logs: PathBuf,
    /// The decoded preview cache (lot A2), in the platform's cache directory: it can always be rebuilt, so it
    /// stays out of backups.
    pub previews: PathBuf,
    /// The V1 catalogue, opened read-only.
    pub catalog: PathBuf,
}

impl Paths {
    /// Resolves the locations from the environment `env` (`std::env::var_os` in the app).
    ///
    /// The platform data root matches the one Tauri gives the V1: `~/Library/Application Support` on macOS,
    /// `%APPDATA%` on Windows, `$XDG_DATA_HOME` or `~/.local/share` elsewhere. The cache root is `~/Library/Caches`,
    /// `%LOCALAPPDATA%`, and `$XDG_CACHE_HOME` or `~/.cache`. A data directory override keeps everything under it.
    ///
    /// # Errors
    ///
    /// Returns [`ViewerError::NoDataDirectory`] when neither an override nor the platform root is available.
    pub fn resolve(env: impl Fn(&str) -> Option<OsString>) -> Result<Self, ViewerError> {
        let root = platform_data_root(&env);
        let data = absolute(env(DATA_DIR_ENV))
            .or_else(|| root.as_ref().map(|root| root.join(BUNDLE_ID)))
            .ok_or(ViewerError::NoDataDirectory)?;
        let catalog = absolute(env(CATALOG_ENV))
            .or_else(|| root.as_ref().map(|root| v1_catalog(root)))
            .ok_or(ViewerError::NoDataDirectory)?;
        let platform_cache =
            || platform_cache_root(&env).map_or_else(|| data.join("cache"), |root| root.join(BUNDLE_ID));
        let cache = absolute(env(DATA_DIR_ENV)).map_or_else(platform_cache, |data| data.join("cache"));
        Ok(Self {
            logs: data.join("logs"),
            previews: cache.join("previews"),
            data,
            catalog,
        })
    }
}

/// The V1 catalogue under a platform data root (`apps/desktop/src-tauri/src/catalog_migration.rs`).
#[must_use]
pub fn v1_catalog(root: &Path) -> PathBuf {
    root.join(V1_BUNDLE_ID)
        .join("catalog")
        .join("infinite-viewer.sqlite3")
}

fn absolute(value: Option<OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

fn platform_cache_root(env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        absolute(env("HOME")).map(|home| home.join("Library").join("Caches"))
    } else if cfg!(target_os = "windows") {
        absolute(env("LOCALAPPDATA"))
    } else {
        absolute(env("XDG_CACHE_HOME")).or_else(|| absolute(env("HOME")).map(|home| home.join(".cache")))
    }
}

fn platform_data_root(env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        absolute(env("HOME")).map(|home| home.join("Library").join("Application Support"))
    } else if cfg!(target_os = "windows") {
        absolute(env("APPDATA"))
    } else {
        absolute(env("XDG_DATA_HOME"))
            .or_else(|| absolute(env("HOME")).map(|home| home.join(".local").join("share")))
    }
}
