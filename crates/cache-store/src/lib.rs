use std::fmt;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(transparent)]
pub struct ContentHash(blake3::Hash);

impl ContentHash {
    /// Parses a hexadecimal BLAKE3 digest.
    ///
    /// # Errors
    ///
    /// Returns [`CacheError::InvalidContentHash`] when `value` is not a valid
    /// BLAKE3 digest.
    pub fn parse(value: impl Into<String>) -> Result<Self, CacheError> {
        let value = value.into();
        blake3::Hash::from_hex(&value)
            .map(Self)
            .map_err(|_| CacheError::InvalidContentHash(value))
    }

    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(blake3::hash(bytes))
    }

    #[must_use]
    pub const fn as_hash(&self) -> &blake3::Hash {
        &self.0
    }

    fn prefix_segments(&self) -> (String, String) {
        let bytes = self.0.as_bytes();
        (format!("{:02x}", bytes[0]), format!("{:02x}", bytes[1]))
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum ColorTarget {
    Srgb,
    DisplayP3,
    ExtendedSrgb,
}

impl ColorTarget {
    const fn path_segment(self) -> &'static str {
        match self {
            Self::Srgb => "srgb",
            Self::DisplayP3 => "display-p3",
            Self::ExtendedSrgb => "extended-srgb",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum CacheRepresentation {
    Thumbnail,
    FocusPreview,
    VideoFrame,
    Waveform,
}

impl CacheRepresentation {
    const fn path_segment(self) -> &'static str {
        match self {
            Self::Thumbnail => "thumbnail",
            Self::FocusPreview => "focus-preview",
            Self::VideoFrame => "video-frame",
            Self::Waveform => "waveform",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum CacheFormat {
    Webp,
    Jpeg,
    Png,
    Avif,
    Rgba,
}

impl CacheFormat {
    const fn extension(self) -> &'static str {
        match self {
            Self::Webp => "webp",
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Avif => "avif",
            Self::Rgba => "rgba",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub content_hash: ContentHash,
    pub geometry_revision: u64,
    pub decoder_revision: u32,
    pub color_target: ColorTarget,
    pub representation: CacheRepresentation,
    pub lod: u16,
    pub format: CacheFormat,
}

impl CacheKey {
    /// Creates a cache key for a derived representation.
    ///
    /// # Errors
    ///
    /// Returns [`CacheError::InvalidLod`] when `lod` is zero.
    pub const fn new(
        content_hash: ContentHash,
        geometry_revision: u64,
        decoder_revision: u32,
        color_target: ColorTarget,
        representation: CacheRepresentation,
        lod: u16,
        format: CacheFormat,
    ) -> Result<Self, CacheError> {
        if lod == 0 {
            return Err(CacheError::InvalidLod(lod));
        }

        Ok(Self {
            content_hash,
            geometry_revision,
            decoder_revision,
            color_target,
            representation,
            lod,
            format,
        })
    }

    #[must_use]
    pub fn relative_path(&self) -> PathBuf {
        let hash = self.content_hash.to_string();
        let (prefix_a, prefix_b) = self.content_hash.prefix_segments();
        PathBuf::from(prefix_a)
            .join(prefix_b)
            .join(hash)
            .join(format!("g{:04}", self.geometry_revision))
            .join(format!("decoder-{}", self.decoder_revision))
            .join(self.color_target.path_segment())
            .join(self.representation.path_segment())
            .join(format!("lod-{}.{}", self.lod, self.format.extension()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    pub path: PathBuf,
    pub byte_size: u64,
    pub payload_hash: ContentHash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheFileRecord {
    pub relative_path: PathBuf,
    pub byte_size: u64,
    pub modified_at: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaPreview {
    pub width: u32,
    pub height: u32,
    pub stride_bytes: u32,
    pub pixels: Vec<u8>,
}

/// Channel counts sent to the chrome. The `WebView` never receives pixels.
pub const PHOTO_HISTOGRAM_BINS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaHistogram {
    pub luma: [u32; PHOTO_HISTOGRAM_BINS],
    pub red: [u32; PHOTO_HISTOGRAM_BINS],
    pub green: [u32; PHOTO_HISTOGRAM_BINS],
    pub blue: [u32; PHOTO_HISTOGRAM_BINS],
}

impl RgbaHistogram {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            luma: [0; PHOTO_HISTOGRAM_BINS],
            red: [0; PHOTO_HISTOGRAM_BINS],
            green: [0; PHOTO_HISTOGRAM_BINS],
            blue: [0; PHOTO_HISTOGRAM_BINS],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteDisposition {
    Created,
    AlreadyPresent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheWriteOutcome {
    pub entry: CacheEntry,
    pub disposition: WriteDisposition,
}

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("content hash must be a 64-character hexadecimal BLAKE3 digest: {0}")]
    InvalidContentHash(String),
    #[error("LOD must be greater than zero, received {0}")]
    InvalidLod(u16),
    #[error("cache I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to publish temporary cache file: {0}")]
    Persist(std::io::Error),
    #[error("cache entry is corrupt: expected {expected}, received {actual}")]
    CorruptEntry {
        expected: ContentHash,
        actual: ContentHash,
    },
    #[error("cache key collision at {path}: existing payload {existing}, incoming payload {incoming}")]
    KeyCollision {
        path: PathBuf,
        existing: ContentHash,
        incoming: ContentHash,
    },
    #[error("cache byte size exceeds the supported integer range")]
    ByteSizeOverflow,
    #[error("cache relative path is unsafe: {0}")]
    InvalidRelativePath(PathBuf),
    #[error("cache path escaped the configured root: {0}")]
    PathEscapedRoot(PathBuf),
    #[error("RGBA preview payload is invalid: {0}")]
    InvalidRgbaPreview(&'static str),
}

#[derive(Debug, Clone)]
pub struct CacheStore {
    root: PathBuf,
}

impl CacheStore {
    /// Opens a cache rooted at `root`, creating the directory when necessary.
    ///
    /// # Errors
    ///
    /// Returns [`CacheError::Io`] when the root cannot be created or
    /// canonicalized.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, CacheError> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        let root = fs::canonicalize(root)?;
        Ok(Self { root })
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn entry_path(&self, key: &CacheKey) -> PathBuf {
        self.root.join(key.relative_path())
    }

    /// Writes `payload` without replacing an existing cache entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the destination cannot be prepared or published,
    /// the payload size cannot be represented, or the key already identifies a
    /// different payload.
    pub fn write_atomic(&self, key: &CacheKey, payload: &[u8]) -> Result<CacheWriteOutcome, CacheError> {
        Self::write_destination(self.entry_path(key), payload)
    }

    /// Writes `payload` at a path relative to the cache root, for a cache with its own keys. As
    /// [`Self::write_atomic`], it never replaces an existing entry.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::write_atomic`], and an error for an unsafe relative path.
    pub fn write_relative(
        &self,
        relative_path: &Path,
        payload: &[u8],
    ) -> Result<CacheWriteOutcome, CacheError> {
        validate_relative_path(relative_path)?;
        Self::write_destination(self.root.join(relative_path), payload)
    }

    fn write_destination(destination: PathBuf, payload: &[u8]) -> Result<CacheWriteOutcome, CacheError> {
        let payload_hash = ContentHash::from_bytes(payload);

        if destination.exists() {
            return Self::compare_existing(&destination, payload_hash);
        }

        let parent = destination
            .parent()
            .ok_or_else(|| std::io::Error::other("cache destination has no parent directory"))?;
        fs::create_dir_all(parent)?;

        let mut temporary = NamedTempFile::new_in(parent)?;
        temporary.write_all(payload)?;
        temporary.flush()?;
        temporary.as_file().sync_all()?;

        match temporary.persist_noclobber(&destination) {
            Ok(file) => {
                file.sync_all()?;
                Ok(CacheWriteOutcome {
                    entry: CacheEntry {
                        path: destination,
                        byte_size: payload_size(payload)?,
                        payload_hash,
                    },
                    disposition: WriteDisposition::Created,
                })
            }
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                drop(error.file);
                Self::compare_existing(&destination, payload_hash)
            }
            Err(error) => Err(CacheError::Persist(error.error)),
        }
    }

    /// Reads a cache entry and verifies its payload hash.
    ///
    /// # Errors
    ///
    /// Returns [`CacheError::Io`] when the entry cannot be read, or
    /// [`CacheError::CorruptEntry`] when its digest differs from
    /// `expected_payload_hash`.
    pub fn read_verified(
        &self,
        key: &CacheKey,
        expected_payload_hash: &ContentHash,
    ) -> Result<Vec<u8>, CacheError> {
        let bytes = fs::read(self.entry_path(key))?;
        let actual = ContentHash::from_bytes(&bytes);
        if &actual == expected_payload_hash {
            Ok(bytes)
        } else {
            Err(CacheError::CorruptEntry {
                expected: expected_payload_hash.clone(),
                actual,
            })
        }
    }

    /// Returns metadata for a cache entry when it exists.
    ///
    /// # Errors
    ///
    /// Returns [`CacheError::Io`] when an existing entry cannot be read.
    pub fn probe(&self, key: &CacheKey) -> Result<Option<CacheEntry>, CacheError> {
        let path = self.entry_path(key);
        if !path.exists() {
            return Ok(None);
        }

        let (byte_size, payload_hash) = hash_file(&path)?;
        Ok(Some(CacheEntry {
            path,
            byte_size,
            payload_hash,
        }))
    }

    /// Reads a file identified by a path relative to the cache root.
    ///
    /// # Errors
    ///
    /// Returns an error when the relative path is unsafe, escapes the cache
    /// root, or cannot be resolved or read.
    pub fn read_relative(&self, relative_path: &Path) -> Result<Vec<u8>, CacheError> {
        let path = self.resolve_existing_relative(relative_path)?;
        fs::read(path).map_err(CacheError::Io)
    }

    /// Returns metadata for a relative cache file when it exists.
    ///
    /// # Errors
    ///
    /// Returns an error when the relative path is unsafe, escapes the cache
    /// root, or the existing file cannot be read.
    pub fn probe_relative(&self, relative_path: &Path) -> Result<Option<CacheEntry>, CacheError> {
        validate_relative_path(relative_path)?;
        let candidate = self.root.join(relative_path);
        if !candidate.exists() {
            return Ok(None);
        }
        let path = self.resolve_existing_relative(relative_path)?;
        let (byte_size, payload_hash) = hash_file(&path)?;
        Ok(Some(CacheEntry {
            path,
            byte_size,
            payload_hash,
        }))
    }

    /// Lists all regular files below the cache root.
    ///
    /// # Errors
    ///
    /// Returns an error when the cache tree cannot be traversed or file
    /// metadata cannot be read safely relative to the root.
    pub fn list_files(&self) -> Result<Vec<CacheFileRecord>, CacheError> {
        let mut files = Vec::new();
        collect_cache_files(&self.root, &self.root, &mut files)?;
        files.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
        Ok(files)
    }

    /// Removes empty directories below the cache root.
    ///
    /// # Errors
    ///
    /// Returns [`CacheError::Io`] when the directory tree cannot be traversed
    /// or an empty directory cannot be removed.
    pub fn remove_empty_directories(&self) -> Result<usize, CacheError> {
        remove_empty_directories_below(&self.root, &self.root)
    }

    /// Removes a file identified by a path relative to the cache root.
    ///
    /// # Errors
    ///
    /// Returns an error when the relative path is unsafe, escapes the cache
    /// root, or the existing file cannot be resolved or removed.
    pub fn remove_relative(&self, relative_path: &Path) -> Result<bool, CacheError> {
        validate_relative_path(relative_path)?;
        let candidate = self.root.join(relative_path);
        if !candidate.exists() {
            return Ok(false);
        }
        let path = self.resolve_existing_relative(relative_path)?;
        match fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(CacheError::Io(error)),
        }
    }

    /// Removes the cache entry identified by `key`.
    ///
    /// # Errors
    ///
    /// Returns [`CacheError::Io`] when the entry cannot be removed for a reason
    /// other than it not existing.
    pub fn invalidate(&self, key: &CacheKey) -> Result<bool, CacheError> {
        let path = self.entry_path(key);
        match fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(CacheError::Io(error)),
        }
    }

    fn resolve_existing_relative(&self, relative_path: &Path) -> Result<PathBuf, CacheError> {
        validate_relative_path(relative_path)?;
        let path = fs::canonicalize(self.root.join(relative_path))?;
        if !path.starts_with(&self.root) {
            return Err(CacheError::PathEscapedRoot(path));
        }
        Ok(path)
    }

    fn compare_existing(
        destination: &Path,
        incoming_hash: ContentHash,
    ) -> Result<CacheWriteOutcome, CacheError> {
        let (byte_size, existing_hash) = hash_file(destination)?;
        if existing_hash != incoming_hash {
            return Err(CacheError::KeyCollision {
                path: destination.to_path_buf(),
                existing: existing_hash,
                incoming: incoming_hash,
            });
        }

        Ok(CacheWriteOutcome {
            entry: CacheEntry {
                path: destination.to_path_buf(),
                byte_size,
                payload_hash: existing_hash,
            },
            disposition: WriteDisposition::AlreadyPresent,
        })
    }
}

const RGBA_PREVIEW_MAGIC: &[u8; 8] = b"ATLRGBA1";
const RGBA_PREVIEW_HEADER_LEN: usize = 28;

/// Encodes tightly packed RGBA8 pixels into the cache preview format.
///
/// # Errors
///
/// Returns an error when the image dimensions, stride, or pixel length do not
/// describe a valid tightly packed RGBA8 image, or when the payload size cannot
/// be represented.
pub fn encode_rgba_preview(
    width: u32,
    height: u32,
    stride_bytes: u32,
    pixels: &[u8],
) -> Result<Vec<u8>, CacheError> {
    validate_rgba_layout(width, height, stride_bytes, pixels.len())?;
    let pixel_len = u64::try_from(pixels.len()).map_err(|_| CacheError::ByteSizeOverflow)?;
    let mut payload = Vec::with_capacity(RGBA_PREVIEW_HEADER_LEN.saturating_add(pixels.len()));
    payload.extend_from_slice(RGBA_PREVIEW_MAGIC);
    payload.extend_from_slice(&width.to_le_bytes());
    payload.extend_from_slice(&height.to_le_bytes());
    payload.extend_from_slice(&stride_bytes.to_le_bytes());
    payload.extend_from_slice(&pixel_len.to_le_bytes());
    payload.extend_from_slice(pixels);
    Ok(payload)
}

/// Decodes a cache preview payload into tightly packed RGBA8 pixels.
///
/// # Errors
///
/// Returns an error when the header or pixel payload is malformed, the layout
/// is not tightly packed RGBA8, or a declared size cannot be represented.
pub fn decode_rgba_preview(payload: &[u8]) -> Result<RgbaPreview, CacheError> {
    if payload.len() < RGBA_PREVIEW_HEADER_LEN {
        return Err(CacheError::InvalidRgbaPreview("header is truncated"));
    }
    if payload.get(..RGBA_PREVIEW_MAGIC.len()) != Some(RGBA_PREVIEW_MAGIC) {
        return Err(CacheError::InvalidRgbaPreview("magic does not match"));
    }
    let width = read_u32(payload, 8)?;
    let height = read_u32(payload, 12)?;
    let stride_bytes = read_u32(payload, 16)?;
    let pixel_len = read_u64(payload, 20)?;
    let pixel_len = usize::try_from(pixel_len).map_err(|_| CacheError::ByteSizeOverflow)?;
    let expected_payload_len = RGBA_PREVIEW_HEADER_LEN
        .checked_add(pixel_len)
        .ok_or(CacheError::ByteSizeOverflow)?;
    if payload.len() != expected_payload_len {
        return Err(CacheError::InvalidRgbaPreview(
            "pixel payload length does not match header",
        ));
    }
    validate_rgba_layout(width, height, stride_bytes, pixel_len)?;
    Ok(RgbaPreview {
        width,
        height,
        stride_bytes,
        pixels: payload[RGBA_PREVIEW_HEADER_LEN..].to_vec(),
    })
}

/// Builds 64-bin luma and RGB counts from a tightly packed RGBA8 preview.
#[must_use]
pub fn photo_histogram_from_rgba(preview: &RgbaPreview) -> Option<RgbaHistogram> {
    if preview.width == 0 || preview.height == 0 {
        return None;
    }
    let stride = usize::try_from(preview.stride_bytes).ok()?;
    let width = usize::try_from(preview.width).ok()?;
    let height = usize::try_from(preview.height).ok()?;
    let row_bytes = width.checked_mul(4)?;
    if stride < row_bytes {
        return None;
    }
    let mut histogram = RgbaHistogram::empty();
    for row in 0..height {
        let start = row.checked_mul(stride)?;
        let end = start.checked_add(row_bytes)?;
        let pixels = preview.pixels.get(start..end)?;
        for pixel in pixels.as_chunks::<4>().0 {
            let red = pixel[0];
            let green = pixel[1];
            let blue = pixel[2];
            increment_histogram_bin(&mut histogram.red, red);
            increment_histogram_bin(&mut histogram.green, green);
            increment_histogram_bin(&mut histogram.blue, blue);
            increment_histogram_bin(&mut histogram.luma, rec709_luma(red, green, blue));
        }
    }
    Some(histogram)
}

fn rec709_luma(red: u8, green: u8, blue: u8) -> u8 {
    let weighted = (u32::from(red) * 77 + u32::from(green) * 150 + u32::from(blue) * 29) >> 8;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "Rec.709 weights sum to 256 so the shifted luma stays in 0..=255"
    )]
    {
        weighted as u8
    }
}

fn increment_histogram_bin(bins: &mut [u32; PHOTO_HISTOGRAM_BINS], channel: u8) {
    let Some(count) = bins.get_mut(usize::from(channel >> 2)) else {
        return;
    };
    *count = count.saturating_add(1);
}

fn validate_rgba_layout(
    width: u32,
    height: u32,
    stride_bytes: u32,
    pixel_len: usize,
) -> Result<(), CacheError> {
    if width == 0 || height == 0 {
        return Err(CacheError::InvalidRgbaPreview("dimensions must be positive"));
    }
    let minimum_stride = width
        .checked_mul(4)
        .ok_or(CacheError::InvalidRgbaPreview("stride overflow"))?;
    if stride_bytes != minimum_stride {
        return Err(CacheError::InvalidRgbaPreview(
            "only tightly packed RGBA8 is supported",
        ));
    }
    let expected_len = u64::from(stride_bytes)
        .checked_mul(u64::from(height))
        .ok_or(CacheError::InvalidRgbaPreview("pixel length overflow"))?;
    if u64::try_from(pixel_len).unwrap_or(u64::MAX) != expected_len {
        return Err(CacheError::InvalidRgbaPreview(
            "pixel length does not match dimensions",
        ));
    }
    Ok(())
}

fn read_u32(payload: &[u8], offset: usize) -> Result<u32, CacheError> {
    let bytes = payload
        .get(offset..offset.saturating_add(4))
        .ok_or(CacheError::InvalidRgbaPreview("u32 field is truncated"))?;
    let array: [u8; 4] = bytes
        .try_into()
        .map_err(|_| CacheError::InvalidRgbaPreview("u32 field has invalid size"))?;
    Ok(u32::from_le_bytes(array))
}

fn read_u64(payload: &[u8], offset: usize) -> Result<u64, CacheError> {
    let bytes = payload
        .get(offset..offset.saturating_add(8))
        .ok_or(CacheError::InvalidRgbaPreview("u64 field is truncated"))?;
    let array: [u8; 8] = bytes
        .try_into()
        .map_err(|_| CacheError::InvalidRgbaPreview("u64 field has invalid size"))?;
    Ok(u64::from_le_bytes(array))
}

fn validate_relative_path(relative_path: &Path) -> Result<(), CacheError> {
    if relative_path.as_os_str().is_empty()
        || relative_path.is_absolute()
        || relative_path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(CacheError::InvalidRelativePath(relative_path.to_path_buf()));
    }
    Ok(())
}

fn hash_file(path: &Path) -> Result<(u64, ContentHash), CacheError> {
    let mut file = fs::File::open(path)?;
    let byte_size = file.metadata()?.len();
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0_u8; 64 * 1024].into_boxed_slice();

    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok((byte_size, ContentHash(hasher.finalize())))
}

fn collect_cache_files(
    root: &Path,
    directory: &Path,
    files: &mut Vec<CacheFileRecord>,
) -> Result<(), CacheError> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            collect_cache_files(root, &path, files)?;
        } else if file_type.is_file() {
            let relative_path = path
                .strip_prefix(root)
                .map_err(|_| CacheError::PathEscapedRoot(path.clone()))?
                .to_path_buf();
            validate_relative_path(&relative_path)?;
            let metadata = entry.metadata()?;
            files.push(CacheFileRecord {
                relative_path,
                byte_size: metadata.len(),
                modified_at: metadata.modified().ok(),
            });
        }
    }
    Ok(())
}

fn remove_empty_directories_below(root: &Path, directory: &Path) -> Result<usize, CacheError> {
    let mut removed = 0;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if !file_type.is_dir() || file_type.is_symlink() {
            continue;
        }
        let child = entry.path();
        removed += remove_empty_directories_below(root, &child)?;
        if child != root && fs::read_dir(&child)?.next().is_none() {
            fs::remove_dir(&child)?;
            removed += 1;
        }
    }
    Ok(removed)
}

fn payload_size(payload: &[u8]) -> Result<u64, CacheError> {
    u64::try_from(payload.len()).map_err(|_| CacheError::ByteSizeOverflow)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        CacheError, CacheFormat, CacheKey, CacheRepresentation, CacheStore, ColorTarget, ContentHash,
        PHOTO_HISTOGRAM_BINS, RgbaPreview, WriteDisposition, decode_rgba_preview, encode_rgba_preview,
        photo_histogram_from_rgba,
    };

    fn test_key() -> Result<CacheKey, CacheError> {
        CacheKey::new(
            ContentHash::from_bytes(b"source image"),
            4,
            3,
            ColorTarget::Srgb,
            CacheRepresentation::Thumbnail,
            640,
            CacheFormat::Webp,
        )
    }

    #[test]
    fn writes_reads_and_reuses_identical_payloads() -> Result<(), CacheError> {
        let directory = tempfile::tempdir()?;
        let store = CacheStore::open(directory.path())?;
        let key = test_key()?;
        let payload = b"encoded thumbnail";

        let created = store.write_atomic(&key, payload)?;
        assert_eq!(created.disposition, WriteDisposition::Created);
        assert!(created.entry.path.ends_with("lod-640.webp"));

        let reused = store.write_atomic(&key, payload)?;
        assert_eq!(reused.disposition, WriteDisposition::AlreadyPresent);
        assert_eq!(reused.entry.payload_hash, created.entry.payload_hash);

        let read = store.read_verified(&key, &created.entry.payload_hash)?;
        assert_eq!(read, payload);
        Ok(())
    }

    #[test]
    fn rejects_nondeterministic_output_for_same_key() -> Result<(), CacheError> {
        let directory = tempfile::tempdir()?;
        let store = CacheStore::open(directory.path())?;
        let key = test_key()?;
        store.write_atomic(&key, b"first payload")?;

        let result = store.write_atomic(&key, b"different payload");
        assert!(matches!(result, Err(CacheError::KeyCollision { .. })));
        Ok(())
    }

    #[test]
    fn invalidation_is_idempotent() -> Result<(), CacheError> {
        let directory = tempfile::tempdir()?;
        let store = CacheStore::open(directory.path())?;
        let key = test_key()?;
        store.write_atomic(&key, b"payload")?;

        assert!(store.invalidate(&key)?);
        assert!(!store.invalidate(&key)?);
        assert!(store.probe(&key)?.is_none());
        Ok(())
    }

    #[test]
    fn rejects_unsafe_content_hashes() {
        let result = ContentHash::parse("../../escape");
        assert!(matches!(result, Err(CacheError::InvalidContentHash(_))));
    }

    #[test]
    fn rgba_preview_container_round_trips() -> Result<(), CacheError> {
        let pixels = vec![17_u8; 4 * 3 * 2];
        let payload = encode_rgba_preview(3, 2, 12, &pixels)?;
        let decoded = decode_rgba_preview(&payload)?;
        assert_eq!(decoded.width, 3);
        assert_eq!(decoded.height, 2);
        assert_eq!(decoded.stride_bytes, 12);
        assert_eq!(decoded.pixels, pixels);
        Ok(())
    }

    #[test]
    fn histogram_from_a_red_preview_peaks_in_red_and_luma() -> Result<(), &'static str> {
        let pixels = [220_u8, 8, 8, 255, 220, 8, 8, 255];
        let histogram = photo_histogram_from_rgba(&RgbaPreview {
            width: 2,
            height: 1,
            stride_bytes: 8,
            pixels: pixels.to_vec(),
        })
        .ok_or("red preview should produce bins")?;
        let red_bin = usize::from(220_u8 >> 2);
        let luma = u8::try_from((u32::from(220_u8) * 77 + u32::from(8_u8) * 150 + u32::from(8_u8) * 29) >> 8)
            .map_err(|_| "luma fits u8")?;
        assert_eq!(histogram.red[red_bin], 2);
        assert_eq!(histogram.green[usize::from(8_u8 >> 2)], 2);
        assert_eq!(histogram.blue[usize::from(8_u8 >> 2)], 2);
        assert_eq!(histogram.luma[usize::from(luma >> 2)], 2);
        assert_eq!(histogram.red.iter().sum::<u32>(), 2);
        assert_eq!(histogram.luma.len(), PHOTO_HISTOGRAM_BINS);
        Ok(())
    }

    #[test]
    fn histogram_rejects_an_empty_preview() {
        assert!(
            photo_histogram_from_rgba(&RgbaPreview {
                width: 0,
                height: 1,
                stride_bytes: 4,
                pixels: Vec::new(),
            })
            .is_none()
        );
    }

    #[test]
    fn rejects_parent_traversal_in_relative_reads() -> Result<(), CacheError> {
        let directory = tempfile::tempdir()?;
        let store = CacheStore::open(directory.path())?;
        let result = store.read_relative(Path::new("../outside.rgba"));
        assert!(matches!(result, Err(CacheError::InvalidRelativePath(_))));
        Ok(())
    }

    #[test]
    fn lists_probes_and_prunes_cache_files() -> Result<(), CacheError> {
        let directory = tempfile::tempdir()?;
        let store = CacheStore::open(directory.path())?;
        let relative = Path::new("aa/bb/orphan.rgba");
        std::fs::create_dir_all(store.root().join("aa/bb/empty"))?;
        std::fs::write(store.root().join(relative), b"orphan")?;

        let files = store.list_files()?;
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].relative_path, relative);
        assert_eq!(files[0].byte_size, 6);
        assert_eq!(
            store.probe_relative(relative)?.map(|entry| entry.byte_size),
            Some(6)
        );

        assert!(store.remove_relative(relative)?);
        assert!(store.remove_empty_directories()? >= 2);
        assert!(store.list_files()?.is_empty());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_in_relative_reads() -> Result<(), CacheError> {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        let outside_file = outside.path().join("outside.rgba");
        std::fs::write(&outside_file, b"outside")?;
        symlink(&outside_file, directory.path().join("link.rgba"))?;

        let store = CacheStore::open(directory.path())?;
        let result = store.read_relative(Path::new("link.rgba"));
        assert!(matches!(result, Err(CacheError::PathEscapedRoot(_))));
        Ok(())
    }

    #[test]
    fn relative_writes_share_the_store_and_its_safety() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let store = CacheStore::open(directory.path())?;
        let relative = Path::new("p1/ab/entry.bin");
        let written = store.write_relative(relative, b"payload")?;
        assert_eq!(written.disposition, WriteDisposition::Created);
        assert_eq!(store.read_relative(relative)?, b"payload");
        assert_eq!(
            store.write_relative(relative, b"payload")?.disposition,
            WriteDisposition::AlreadyPresent
        );
        assert!(matches!(
            store.write_relative(relative, b"different"),
            Err(CacheError::KeyCollision { .. })
        ));
        assert!(store.write_relative(Path::new("../outside"), b"x").is_err());
        assert!(store.write_relative(Path::new("/absolute"), b"x").is_err());
        Ok(())
    }
}
