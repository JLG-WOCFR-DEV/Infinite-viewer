use std::fs;
use std::path::{Component, Path};
use std::time::{SystemTime, UNIX_EPOCH};

use image::metadata::Orientation;
use image::{ImageDecoder, ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;
use walkdir::{DirEntry, WalkDir};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanOptions {
    pub recursive: bool,
    pub include_hidden: bool,
    pub max_entries: Option<usize>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            include_hidden: false,
            max_entries: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScannedAsset {
    pub asset_id: Uuid,
    pub root_id: Uuid,
    pub absolute_path: String,
    pub relative_path: String,
    pub file_name: String,
    pub media_type: String,
    pub width: u32,
    pub height: u32,
    pub byte_size: u64,
    pub modified_at_ms: i64,
    pub file_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanIssue {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub root_id: Uuid,
    pub root_path: String,
    pub started_at_ms: i64,
    pub completed_at_ms: i64,
    pub discovered_count: usize,
    pub skipped_count: usize,
    pub assets: Vec<ScannedAsset>,
    pub issues: Vec<ScanIssue>,
}

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("scan root does not exist or is not a directory: {0}")]
    InvalidRoot(String),
    #[error("scan root I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("system timestamp does not fit into the catalogue range")]
    TimestampOverflow,
}

/// Scans a library root for supported image assets.
///
/// # Errors
///
/// Returns an error when the root cannot be resolved or read, is not a directory, or a scan
/// timestamp cannot be represented by the catalogue schema.
pub fn scan_root(root: &Path, options: ScanOptions) -> Result<ScanReport, ScanError> {
    let canonical_root = root.canonicalize()?;
    if !canonical_root.is_dir() {
        return Err(ScanError::InvalidRoot(root.display().to_string()));
    }

    let started_at_ms = now_ms()?;
    let root_id = stable_uuid(canonical_root.to_string_lossy().as_bytes());
    let max_depth = if options.recursive { usize::MAX } else { 1 };
    let mut assets = Vec::new();
    let mut issues = Vec::new();
    let mut skipped_count = 0_usize;

    let walker = WalkDir::new(&canonical_root)
        .follow_links(false)
        .max_depth(max_depth)
        .into_iter()
        .filter_entry(|entry| options.include_hidden || !is_hidden_entry(entry, &canonical_root));

    for entry in walker {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                issues.push(ScanIssue {
                    path: error
                        .path()
                        .map_or_else(String::new, |path| path.to_string_lossy().into_owned()),
                    message: error.to_string(),
                });
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        if let Some(limit) = options.max_entries
            && assets.len() >= limit
        {
            break;
        }

        let path = entry.path();
        if !has_supported_extension(path) {
            skipped_count = skipped_count.saturating_add(1);
            continue;
        }

        match scan_file(&canonical_root, root_id, path) {
            Ok(asset) => assets.push(asset),
            Err(message) => issues.push(ScanIssue {
                path: path.to_string_lossy().into_owned(),
                message,
            }),
        }
    }

    assets.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    let completed_at_ms = now_ms()?;
    Ok(ScanReport {
        root_id,
        root_path: canonical_root.to_string_lossy().into_owned(),
        started_at_ms,
        completed_at_ms,
        discovered_count: assets.len(),
        skipped_count,
        assets,
        issues,
    })
}

fn scan_file(root: &Path, root_id: Uuid, path: &Path) -> Result<ScannedAsset, String> {
    let relative_path = path.strip_prefix(root).map_err(|error| error.to_string())?;
    let relative_path_text = normalized_relative_path(relative_path);
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    let modified_at_ms = metadata
        .modified()
        .map_err(|error| error.to_string())?
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_millis();
    let modified_at_ms =
        i64::try_from(modified_at_ms).map_err(|_| "file timestamp does not fit into i64".to_owned())?;
    let file_id = platform_file_id(&metadata);

    let reader = ImageReader::open(path)
        .map_err(|error| error.to_string())?
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let format = reader
        .format()
        .ok_or_else(|| "image format could not be identified".to_owned())?;
    let media_type = match format {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        _ => return Err(format!("unsupported decoded image format: {format:?}")),
    };
    let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
    let (source_width, source_height) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (width, height) = oriented_dimensions(source_width, source_height, orientation);

    let mut identity = Vec::new();
    identity.extend_from_slice(root_id.as_bytes());
    identity.push(0);
    if let Some(file_id) = &file_id {
        identity.extend_from_slice(b"file-id:");
        identity.extend_from_slice(file_id.as_bytes());
    } else {
        identity.extend_from_slice(b"relative-path:");
        identity.extend_from_slice(relative_path_text.as_bytes());
    }

    Ok(ScannedAsset {
        asset_id: stable_uuid(&identity),
        root_id,
        absolute_path: path.to_string_lossy().into_owned(),
        relative_path: relative_path_text,
        file_name: path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        media_type: media_type.to_owned(),
        width,
        height,
        byte_size: metadata.len(),
        modified_at_ms,
        file_id,
    })
}

const fn oriented_dimensions(width: u32, height: u32, orientation: Orientation) -> (u32, u32) {
    match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        Orientation::NoTransforms
        | Orientation::Rotate180
        | Orientation::FlipHorizontal
        | Orientation::FlipVertical => (width, height),
    }
}

fn has_supported_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png"))
}

fn is_hidden_entry(entry: &DirEntry, root: &Path) -> bool {
    if entry.path() == root {
        return false;
    }
    entry.file_name().to_string_lossy().starts_with('.')
}

fn normalized_relative_path(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(value) => Some(value.to_string_lossy()),
            Component::CurDir | Component::ParentDir | Component::RootDir | Component::Prefix(_) => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn stable_uuid(input: &[u8]) -> Uuid {
    let digest = blake3::hash(input);
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest.as_bytes()[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

fn now_ms() -> Result<i64, ScanError> {
    let duration = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(duration.as_millis()).map_err(|_| ScanError::TimestampOverflow)
}

#[cfg(unix)]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the Unix and non-Unix cfg variants intentionally expose one optional file-ID interface"
)]
fn platform_file_id(metadata: &fs::Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    Some(format!("{}:{}", metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
const fn platform_file_id(_metadata: &fs::Metadata) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use image::{ImageBuffer, ImageFormat, Rgba};
    use tempfile::tempdir;

    use super::{ScanOptions, scan_root};

    #[test]
    fn scans_supported_images_and_preserves_stable_ids() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let nested = directory.path().join("nested");
        std::fs::create_dir_all(&nested)?;
        let image_path = nested.join("sample.png");
        let image = ImageBuffer::from_pixel(120, 80, Rgba([10_u8, 20, 30, 255]));
        image.save_with_format(&image_path, ImageFormat::Png)?;
        std::fs::write(directory.path().join("ignored.txt"), b"not an image")?;

        let first = scan_root(directory.path(), ScanOptions::default())?;
        let second = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(first.assets.len(), 1);
        assert_eq!(first.assets[0].relative_path, "nested/sample.png");
        assert_eq!((first.assets[0].width, first.assets[0].height), (120, 80));
        assert_eq!(first.assets[0].asset_id, second.assets[0].asset_id);
        assert_eq!(first.skipped_count, 1);
        Ok(())
    }

    #[test]
    fn hides_dot_directories_by_default() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let hidden = directory.path().join(".cache");
        std::fs::create_dir_all(&hidden)?;
        let image = ImageBuffer::from_pixel(16, 16, Rgba([0_u8, 0, 0, 255]));
        image.save_with_format(hidden.join("hidden.png"), ImageFormat::Png)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert!(report.assets.is_empty());
        Ok(())
    }
}
