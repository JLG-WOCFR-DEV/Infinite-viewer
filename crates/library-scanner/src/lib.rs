use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::fs;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU8, Ordering},
};
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_jpeg2000_codec::MAX_JPEG2000_SOURCE_BYTES;
use atlas_native_file_id::{NativeFileIdKey, NativeFileIdProbe, probe_path};
use atlas_native_path_key::{MAX_PAYLOAD_LEN, NativePathKey};
use atlas_psd_codec::MAX_PSD_SOURCE_BYTES;
use atlas_raw_preview_codec::{MAX_RAW_SOURCE_BYTES, RawFormat};
use image::metadata::Orientation;
use image::{ImageDecoder, ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;
use walkdir::{DirEntry, WalkDir};

const CANDIDATE_RUN_CAPACITY: usize = 16_384;
const MAX_CANDIDATE_RUNS: usize = 64;
const MAX_SCAN_BATCH_SIZE: usize = 4_096;
const MAX_PENDING_ENUMERATION_ISSUES: usize = 256;
const MAX_SOURCE_PIXELS: u64 = 250_000_000;

mod capture_date;
mod scan_admission;
mod watch;
mod watch_lifecycle;
pub use scan_admission::{
    MAX_SCAN_REQUESTS, MAX_SOURCE_SCAN_REQUESTS, ScanAdmissionError, ScanAdmissionRegistry,
    ScanAdmissionSnapshot, ScanAdmissionStage, ScanAdmissionToken,
};
pub use watch_lifecycle::{MAX_WATCHED_ROOTS, WatchLease, WatchRegistry, WatchScanGuard};

pub use watch::{
    RootWatchCoalescer, RootWatcher, WatchEventKind, WatchRecordOutcome, WatchSnapshot, WatchStartError,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ScanDepth {
    Direct,
    Recursive,
}

impl ScanDepth {
    /// Maps the historical recursive flag onto a typed depth.
    #[must_use]
    pub const fn from_recursive(recursive: bool) -> Self {
        if recursive { Self::Recursive } else { Self::Direct }
    }

    /// Stable SQL/token form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Recursive => "recursive",
        }
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedAsset {
    pub asset_id: Uuid,
    pub root_id: Uuid,
    /// Exact native BLOB key. This is the forward-compatible filesystem identity.
    pub absolute_path_key: NativePathKey,
    /// Display-only text for native UI. Never use this as identity or persistence input.
    pub absolute_path_display: String,
    /// Exact native BLOB key relative to the scanned root.
    pub relative_path_key: NativePathKey,
    /// Display-only text for native UI. Never use this as identity or persistence input.
    pub relative_path_display: String,
    /// Transitional legacy string consumed by the current catalogue schema.
    pub absolute_path: String,
    /// Transitional legacy string consumed by the current catalogue schema and `asset_id` fallback.
    pub relative_path: String,
    pub file_name: String,
    pub media_type: String,
    pub width: u32,
    pub height: u32,
    /// When the photo was taken, from its EXIF block: the camera's own clock reading, written as if it were UTC,
    /// in Unix milliseconds. `None` when the file does not say, never a guess from the file's own dates.
    pub captured_at_ms: Option<i64>,
    pub byte_size: u64,
    pub modified_at_ms: i64,
    /// Exact whole seconds captured from the same metadata observation as `modified_at_ms`.
    pub modified_at_seconds: i64,
    /// Exact subsecond nanoseconds captured from the filesystem, never reconstructed from millis.
    pub modified_at_nanoseconds: u32,
    /// Exact native filesystem identity when the filesystem supports it. This is distinct from
    /// the legacy text field and is never serialized through the scanner boundary.
    pub file_id_key: Option<NativeFileIdKey>,
    /// Transitional display/compatibility identity. New catalogue logic must prefer
    /// [`Self::file_id_key`].
    pub file_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedPath {
    /// Exact native BLOB key relative to the scanned root.
    pub relative_path_key: NativePathKey,
    /// Display-only text; `observed_paths` remains for the current TEXT catalogue migration.
    pub relative_path_display: String,
    pub file_id_key: Option<NativeFileIdKey>,
    pub byte_size: u64,
    pub modified_at_ms: i64,
    /// Exact whole seconds captured from the filesystem metadata observation.
    pub modified_at_seconds: i64,
    /// Exact subsecond nanoseconds, never reconstructed from `modified_at_ms`.
    pub modified_at_nanoseconds: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanIssue {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanReport {
    pub scan_id: Uuid,
    pub root_id: Uuid,
    /// Exact native BLOB key for the canonical scan root.
    pub root_path_key: NativePathKey,
    pub root_file_id_key: Option<NativeFileIdKey>,
    /// Display-only root path.
    pub root_path_display: String,
    /// Transitional legacy root text used by the v6 catalogue.
    pub root_path: String,
    pub started_at_ms: i64,
    pub completed_at_ms: i64,
    pub discovered_count: usize,
    pub skipped_count: usize,
    pub reconciliation_safe: bool,
    pub assets: Vec<ScannedAsset>,
    /// Exact native observations to be adopted by the catalogue BLOB migration.
    pub observed_path_keys: Vec<ObservedPath>,
    /// Transitional legacy observations used by the current TEXT catalogue schema.
    pub observed_paths: Vec<String>,
    pub issues: Vec<ScanIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanProgress {
    pub scan_id: Uuid,
    pub root_id: Uuid,
    pub root_path_key: NativePathKey,
    pub root_file_id_key: Option<NativeFileIdKey>,
    pub root_path_display: String,
    pub root_path: String,
    pub started_at_ms: i64,
    pub processed_count: usize,
    pub total_count: usize,
    pub discovered_count: usize,
    pub skipped_count: usize,
    pub issue_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanBatch {
    pub progress: ScanProgress,
    /// Number of candidates already processed when this batch began.
    pub start_processed_count: usize,
    pub assets: Vec<ScannedAsset>,
    pub observed_path_keys: Vec<ObservedPath>,
    pub observed_paths: Vec<String>,
    pub issues: Vec<ScanIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanCompletion {
    pub progress: ScanProgress,
    pub completed_at_ms: i64,
    pub reconciliation_safe: bool,
    pub scan_depth: ScanDepth,
}

#[derive(Debug)]
pub struct ScanSession {
    canonical_root: PathBuf,
    scan_id: Uuid,
    root_id: Uuid,
    root_path_key: NativePathKey,
    root_file_id_key: Option<NativeFileIdKey>,
    root_path_display: String,
    root_path: String,
    started_at_ms: i64,
    candidates: CandidateSpool,
    next_candidate: usize,
    discovered_count: usize,
    skipped_count: usize,
    issue_count: usize,
    reconciliation_safe: bool,
    pending_issues: Vec<ScanIssue>,
    scan_depth: ScanDepth,
}

#[derive(Debug)]
struct CandidateSpoolBuilder {
    buffer: Vec<NativePathKey>,
    runs: Vec<File>,
    total_count: usize,
    run_capacity: usize,
    max_runs: usize,
}

impl CandidateSpoolBuilder {
    fn new() -> Self {
        Self::with_limits(CANDIDATE_RUN_CAPACITY, MAX_CANDIDATE_RUNS)
    }

    fn with_limits(run_capacity: usize, max_runs: usize) -> Self {
        Self {
            buffer: Vec::with_capacity(run_capacity.max(1)),
            runs: Vec::new(),
            total_count: 0,
            run_capacity: run_capacity.max(1),
            max_runs: max_runs.max(2),
        }
    }

    fn push(&mut self, relative_path: &Path) -> Result<(), ScanError> {
        let key = NativePathKey::from_relative_path(relative_path)
            .map_err(|error| ScanError::NativePath(error.to_string()))?;
        self.buffer.push(key);
        self.total_count = self.total_count.saturating_add(1);
        if self.buffer.len() >= self.run_capacity {
            self.flush_run()?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<CandidateSpool, ScanError> {
        self.flush_run()?;
        Ok(CandidateSpool {
            merger: RunMerger::new(self.runs)?,
            replay: VecDeque::new(),
            total_count: self.total_count,
        })
    }

    fn flush_run(&mut self) -> Result<(), ScanError> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        self.buffer.sort_unstable();
        let mut file = tempfile::tempfile()?;
        {
            let mut writer = BufWriter::new(&mut file);
            for key in self.buffer.drain(..) {
                write_candidate_key(&mut writer, &key)?;
            }
            writer.flush()?;
        }
        file.seek(SeekFrom::Start(0))?;
        self.runs.push(file);
        if self.runs.len() >= self.max_runs {
            self.collapse_runs()?;
        }
        Ok(())
    }

    fn collapse_runs(&mut self) -> Result<(), ScanError> {
        let mut merger = RunMerger::new(std::mem::take(&mut self.runs))?;
        let mut file = tempfile::tempfile()?;
        {
            let mut writer = BufWriter::new(&mut file);
            while let Some(key) = merger.next_key()? {
                write_candidate_key(&mut writer, &key)?;
            }
            writer.flush()?;
        }
        file.seek(SeekFrom::Start(0))?;
        self.runs.push(file);
        Ok(())
    }
}

#[derive(Debug)]
struct CandidateSpool {
    merger: RunMerger,
    replay: VecDeque<NativePathKey>,
    total_count: usize,
}

impl CandidateSpool {
    fn next_key(&mut self) -> Result<Option<NativePathKey>, ScanError> {
        self.replay
            .pop_front()
            .map_or_else(|| self.merger.next_key(), |key| Ok(Some(key)))
    }

    fn requeue_front(&mut self, keys: Vec<NativePathKey>) {
        for key in keys.into_iter().rev() {
            self.replay.push_front(key);
        }
    }

    const fn len(&self) -> usize {
        self.total_count
    }
}

#[derive(Debug)]
struct RunMerger {
    readers: Vec<BufReader<File>>,
    heads: BinaryHeap<Reverse<(NativePathKey, usize)>>,
}

impl RunMerger {
    fn new(files: Vec<File>) -> Result<Self, ScanError> {
        let mut readers = files.into_iter().map(BufReader::new).collect::<Vec<_>>();
        let mut heads = BinaryHeap::new();
        for (index, reader) in readers.iter_mut().enumerate() {
            if let Some(key) = read_candidate_key(reader)? {
                heads.push(Reverse((key, index)));
            }
        }
        Ok(Self { readers, heads })
    }

    fn next_key(&mut self) -> Result<Option<NativePathKey>, ScanError> {
        let Some(Reverse((key, index))) = self.heads.pop() else {
            return Ok(None);
        };
        if let Some(next) = read_candidate_key(&mut self.readers[index])? {
            self.heads.push(Reverse((next, index)));
        }
        Ok(Some(key))
    }
}

fn write_candidate_key(writer: &mut impl Write, key: &NativePathKey) -> Result<(), ScanError> {
    let blob = key.as_blob();
    let length = u32::try_from(blob.len())
        .map_err(|_| ScanError::NativePath("candidate path key exceeds the spool record limit".to_owned()))?;
    writer.write_all(&length.to_le_bytes())?;
    writer.write_all(blob)?;
    Ok(())
}

fn read_candidate_key(reader: &mut impl Read) -> Result<Option<NativePathKey>, ScanError> {
    let mut length = [0_u8; 4];
    let read = reader.read(&mut length[..1])?;
    if read == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut length[1..])?;
    let length = usize::try_from(u32::from_le_bytes(length))
        .map_err(|_| ScanError::NativePath("candidate spool length does not fit usize".to_owned()))?;
    if length > MAX_PAYLOAD_LEN.saturating_add(12) {
        return Err(ScanError::NativePath(
            "candidate spool record exceeds the native path limit".to_owned(),
        ));
    }
    let mut blob = vec![0_u8; length];
    reader.read_exact(&mut blob)?;
    NativePathKey::from_blob(blob)
        .map(Some)
        .map_err(|error| ScanError::NativePath(error.to_string()))
}

fn scan_batch_target(requested: usize) -> usize {
    requested.clamp(1, MAX_SCAN_BATCH_SIZE)
}

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("scan root does not exist or is not a directory: {0}")]
    InvalidRoot(String),
    #[error("scan root I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("system timestamp does not fit into the catalogue range")]
    TimestampOverflow,
    #[error("native path key could not be created: {0}")]
    NativePath(String),
    #[error("scan root native file identity could not be read: {0}")]
    NativeFileIdentity(String),
    #[error("scan {scan_id} was cancelled")]
    Cancelled { scan_id: Uuid },
    #[error(
        "scan session is incomplete: processed {processed_count} of {total_count} candidates with {pending_issue_count} pending issues"
    )]
    IncompleteSession {
        processed_count: usize,
        total_count: usize,
        pending_issue_count: usize,
    },
}

#[derive(Debug, Clone, Default)]
pub struct ScanCancellationToken {
    state: Arc<AtomicU8>,
}

impl ScanCancellationToken {
    #[must_use]
    pub fn cancel(&self) -> bool {
        self.state
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.state.load(Ordering::Acquire) == 1
    }

    /// Claims the finalization boundary unless cancellation won the race.
    #[must_use]
    pub fn try_begin_completion(&self) -> bool {
        self.state
            .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

impl ScanSession {
    /// Enumerates a root and creates a bounded scan session.
    ///
    /// # Errors
    ///
    /// Returns an error when the root cannot be resolved or read, is not a directory, or the start
    /// timestamp cannot be represented by the catalogue schema.
    pub fn start(root: &Path, options: ScanOptions) -> Result<Self, ScanError> {
        Self::start_with_id(root, options, Uuid::new_v4())
    }

    /// Enumerates a root for a caller-provided scan identity.
    ///
    /// # Errors
    ///
    /// Returns an error under the same conditions as [`Self::start`].
    pub fn start_with_id(root: &Path, options: ScanOptions, scan_id: Uuid) -> Result<Self, ScanError> {
        Self::start_cancellable(root, options, scan_id, &ScanCancellationToken::default())
    }

    /// Enumerates a root while observing cooperative cancellation.
    ///
    /// # Errors
    ///
    /// Returns an error when the scan is cancelled or the root cannot be enumerated.
    pub fn start_cancellable(
        root: &Path,
        options: ScanOptions,
        scan_id: Uuid,
        cancellation: &ScanCancellationToken,
    ) -> Result<Self, ScanError> {
        if cancellation.is_cancelled() {
            return Err(ScanError::Cancelled { scan_id });
        }
        let canonical_root = root.canonicalize()?;
        if !canonical_root.is_dir() {
            return Err(ScanError::InvalidRoot(root.display().to_string()));
        }

        let started_at_ms = now_ms()?;
        let root_path_key = NativePathKey::from_absolute_path(&canonical_root)
            .map_err(|error| ScanError::NativePath(error.to_string()))?;
        let root_file_id_key = match probe_path(&canonical_root)
            .map_err(|error| ScanError::NativeFileIdentity(error.to_string()))?
        {
            NativeFileIdProbe::Supported(key) => Some(key),
            NativeFileIdProbe::Unsupported(_) => None,
        };
        let root_path_display = root_path_key.display_lossy();
        // V21E will replace this legacy root identity with the persistent catalogue UUID. Keeping
        // it during the additive scanner transition avoids duplicating every existing UTF-8 root.
        let root_id = stable_uuid(root_path_display.as_bytes());
        let root_path = root_path_display.clone();
        let max_depth = if options.recursive { usize::MAX } else { 1 };
        let mut candidates = CandidateSpoolBuilder::new();
        let mut pending_issues = Vec::new();
        let mut enumeration_issue_count = 0_usize;
        let mut reconciliation_safe = root_file_id_key.is_some();
        let mut skipped_count = 0_usize;
        let walker = WalkDir::new(&canonical_root)
            .follow_links(false)
            .max_depth(max_depth)
            .into_iter()
            .filter_entry(|entry| options.include_hidden || !is_hidden_entry(entry, &canonical_root));

        for entry in walker {
            if cancellation.is_cancelled() {
                return Err(ScanError::Cancelled { scan_id });
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    reconciliation_safe = false;
                    enumeration_issue_count = enumeration_issue_count.saturating_add(1);
                    if pending_issues.len() < MAX_PENDING_ENUMERATION_ISSUES {
                        pending_issues.push(ScanIssue {
                            path: error
                                .path()
                                .map_or_else(String::new, |path| path.to_string_lossy().into_owned()),
                            message: error.to_string(),
                        });
                    }
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            if let Some(limit) = options.max_entries
                && candidates.total_count >= limit
            {
                reconciliation_safe = false;
                break;
            }
            if has_supported_extension(entry.path()) {
                let relative_path = entry
                    .path()
                    .strip_prefix(&canonical_root)
                    .map_err(|error| ScanError::InvalidRoot(error.to_string()))?;
                candidates.push(relative_path)?;
            } else {
                skipped_count = skipped_count.saturating_add(1);
            }
        }
        let candidates = candidates.finish()?;
        let issue_count = enumeration_issue_count;

        Ok(Self {
            canonical_root,
            scan_id,
            root_id,
            root_path_key,
            root_file_id_key,
            root_path_display,
            root_path,
            started_at_ms,
            candidates,
            next_candidate: 0,
            discovered_count: 0,
            skipped_count,
            issue_count,
            reconciliation_safe,
            pending_issues,
            scan_depth: ScanDepth::from_recursive(options.recursive),
        })
    }

    #[must_use]
    pub fn progress(&self) -> ScanProgress {
        ScanProgress {
            scan_id: self.scan_id,
            root_id: self.root_id,
            root_path_key: self.root_path_key.clone(),
            root_file_id_key: self.root_file_id_key.clone(),
            root_path_display: self.root_path_display.clone(),
            root_path: self.root_path.clone(),
            started_at_ms: self.started_at_ms,
            processed_count: self.next_candidate,
            total_count: self.candidates.len(),
            discovered_count: self.discovered_count,
            skipped_count: self.skipped_count,
            issue_count: self.issue_count,
        }
    }

    /// Scans at most one bounded batch of candidates.
    pub fn next_batch(&mut self, batch_size: usize) -> Option<ScanBatch> {
        self.next_batch_cancellable(batch_size, &ScanCancellationToken::default())
            .ok()
            .flatten()
    }

    /// Scans at most one bounded batch while observing cooperative cancellation between files.
    ///
    /// # Errors
    ///
    /// Returns [`ScanError::Cancelled`] without advancing progress when cancellation is observed.
    pub fn next_batch_cancellable(
        &mut self,
        batch_size: usize,
        cancellation: &ScanCancellationToken,
    ) -> Result<Option<ScanBatch>, ScanError> {
        if cancellation.is_cancelled() {
            return Err(ScanError::Cancelled {
                scan_id: self.scan_id,
            });
        }
        if self.next_candidate >= self.candidates.len() && self.pending_issues.is_empty() {
            return Ok(None);
        }

        let batch_target = scan_batch_target(batch_size);
        let batch_end = self
            .next_candidate
            .saturating_add(batch_target)
            .min(self.candidates.len());
        let start_processed_count = self.next_candidate;
        let mut assets = Vec::with_capacity(batch_end.saturating_sub(self.next_candidate));
        let mut observed_path_keys = Vec::with_capacity(batch_end.saturating_sub(self.next_candidate));
        let mut observed_paths = Vec::with_capacity(batch_end.saturating_sub(self.next_candidate));
        let mut issues = std::mem::take(&mut self.pending_issues);
        let carried_issue_count = issues.len();
        let mut consumed_keys = Vec::with_capacity(batch_end.saturating_sub(self.next_candidate));
        while self.next_candidate.saturating_add(consumed_keys.len()) < batch_end {
            if cancellation.is_cancelled() {
                self.pending_issues = issues.drain(..carried_issue_count).collect();
                self.candidates.requeue_front(consumed_keys);
                return Err(ScanError::Cancelled {
                    scan_id: self.scan_id,
                });
            }
            let Some(relative_path_key) = self.candidates.next_key()? else {
                return Err(ScanError::IncompleteSession {
                    processed_count: self.next_candidate.saturating_add(consumed_keys.len()),
                    total_count: self.candidates.len(),
                    pending_issue_count: self.pending_issues.len(),
                });
            };
            let relative_path = relative_path_key
                .to_path_buf()
                .map_err(|error| ScanError::NativePath(error.to_string()))?;
            let path = self.canonical_root.join(&relative_path);
            consumed_keys.push(relative_path_key);
            let file_observation = match observe_file(&path, &relative_path) {
                Ok(observation) => observation,
                Err(message) => {
                    self.reconciliation_safe = false;
                    issues.push(ScanIssue {
                        path: path.to_string_lossy().into_owned(),
                        message,
                    });
                    continue;
                }
            };
            observed_paths.push(file_observation.observed.relative_path_display.clone());
            observed_path_keys.push(file_observation.observed.clone());
            if let Some(message) = &file_observation.probe_issue {
                self.reconciliation_safe = false;
                issues.push(ScanIssue {
                    path: path.to_string_lossy().into_owned(),
                    message: message.clone(),
                });
            }
            match scan_file(&self.canonical_root, self.root_id, &path, &file_observation) {
                Ok(asset) => assets.push(asset),
                Err(message) => issues.push(ScanIssue {
                    path: path.to_string_lossy().into_owned(),
                    message,
                }),
            }
        }
        self.next_candidate = batch_end;
        self.discovered_count = self.discovered_count.saturating_add(assets.len());
        self.issue_count = self
            .issue_count
            .saturating_add(issues.len().saturating_sub(carried_issue_count));

        Ok(Some(ScanBatch {
            progress: self.progress(),
            start_processed_count,
            assets,
            observed_path_keys,
            observed_paths,
            issues,
        }))
    }

    /// Completes a fully consumed scan session.
    ///
    /// # Errors
    ///
    /// Returns an error when candidates remain or the completion timestamp cannot be represented.
    pub fn finish(self) -> Result<ScanCompletion, ScanError> {
        if self.next_candidate != self.candidates.len() || !self.pending_issues.is_empty() {
            return Err(ScanError::IncompleteSession {
                processed_count: self.next_candidate,
                total_count: self.candidates.len(),
                pending_issue_count: self.pending_issues.len(),
            });
        }
        Ok(ScanCompletion {
            progress: self.progress(),
            completed_at_ms: now_ms()?,
            reconciliation_safe: self.reconciliation_safe,
            scan_depth: self.scan_depth,
        })
    }
}

/// Scans a library root for supported image assets.
///
/// # Errors
///
/// Returns an error when the root cannot be resolved or read, is not a directory, or a scan
/// timestamp cannot be represented by the catalogue schema.
pub fn scan_root(root: &Path, options: ScanOptions) -> Result<ScanReport, ScanError> {
    let mut session = ScanSession::start(root, options)?;
    let mut assets = Vec::new();
    let mut observed_path_keys = Vec::new();
    let mut observed_paths = Vec::new();
    let mut issues = Vec::new();
    while let Some(mut batch) = session.next_batch(usize::MAX) {
        assets.append(&mut batch.assets);
        observed_path_keys.append(&mut batch.observed_path_keys);
        observed_paths.append(&mut batch.observed_paths);
        issues.append(&mut batch.issues);
    }
    let completion = session.finish()?;
    Ok(ScanReport {
        scan_id: completion.progress.scan_id,
        root_id: completion.progress.root_id,
        root_path_key: completion.progress.root_path_key,
        root_file_id_key: completion.progress.root_file_id_key,
        root_path_display: completion.progress.root_path_display,
        root_path: completion.progress.root_path,
        started_at_ms: completion.progress.started_at_ms,
        completed_at_ms: completion.completed_at_ms,
        discovered_count: assets.len(),
        skipped_count: completion.progress.skipped_count,
        reconciliation_safe: completion.reconciliation_safe,
        assets,
        observed_path_keys,
        observed_paths,
        issues,
    })
}

struct FileObservation {
    observed: ObservedPath,
    native_paths: NativePathFields,
    metadata: fs::Metadata,
    file_id: Option<String>,
    probe_issue: Option<String>,
}

fn observe_file(path: &Path, relative_path: &Path) -> Result<FileObservation, String> {
    let native_paths = native_path_fields(path, relative_path)?;
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    let modified_at = metadata.modified().map_err(|error| error.to_string())?;
    let (modified_at_seconds, modified_at_nanoseconds) = native_timestamp(modified_at)
        .ok_or_else(|| "file timestamp does not fit into the native timestamp range".to_owned())?;
    let modified_at_ms = timestamp_to_milliseconds(modified_at_seconds, modified_at_nanoseconds)
        .ok_or_else(|| "file timestamp milliseconds do not fit into i64".to_owned())?;
    let (file_id_key, probe_issue) = match probe_path(path) {
        Ok(NativeFileIdProbe::Supported(key)) => (Some(key), None),
        Ok(NativeFileIdProbe::Unsupported(_)) => (None, None),
        Err(error) => (None, Some(error.to_string())),
    };
    Ok(FileObservation {
        observed: ObservedPath {
            relative_path_key: native_paths.relative_key.clone(),
            relative_path_display: native_paths.relative_display.clone(),
            file_id_key,
            byte_size: metadata.len(),
            modified_at_ms,
            modified_at_seconds,
            modified_at_nanoseconds,
        },
        native_paths,
        file_id: platform_file_id(&metadata),
        metadata,
        probe_issue,
    })
}

fn timestamp_to_milliseconds(seconds: i64, nanoseconds: u32) -> Option<i64> {
    seconds
        .checked_mul(1_000)
        .and_then(|milliseconds| milliseconds.checked_add(i64::from(nanoseconds / 1_000_000)))
}

fn native_timestamp(time: SystemTime) -> Option<(i64, u32)> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => Some((i64::try_from(duration.as_secs()).ok()?, duration.subsec_nanos())),
        Err(error) => {
            let duration = error.duration();
            let seconds = i64::try_from(duration.as_secs()).ok()?;
            let nanoseconds = duration.subsec_nanos();
            if nanoseconds == 0 {
                Some((seconds.checked_neg()?, 0))
            } else {
                Some((
                    seconds.checked_neg()?.checked_sub(1)?,
                    1_000_000_000 - nanoseconds,
                ))
            }
        }
    }
}

fn scan_file(
    root: &Path,
    root_id: Uuid,
    path: &Path,
    observation: &FileObservation,
) -> Result<ScannedAsset, String> {
    let relative_path = path.strip_prefix(root).map_err(|error| error.to_string())?;
    // The current catalogue still stores UTF-8 TEXT and derives fallback `asset_id`s from it.
    // V21E migrates this compatibility path to the exact BLOB keys above.
    let relative_path_text = normalized_relative_path(relative_path);
    let metadata = &observation.metadata;
    let modified_at_ms = observation.observed.modified_at_ms;
    let file_id = &observation.file_id;
    let file_id_key = &observation.observed.file_id_key;

    let InspectedImage {
        media_type,
        width,
        height,
        captured_at_ms,
    } = inspect_image(path)?;

    // Keep the v6 compatibility identity until V21F owns reconciliation. In particular, do not
    // derive asset IDs from `file_id_key`: a file ID can be reused after deletion and hard links
    // intentionally share one.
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
        absolute_path_key: observation.native_paths.absolute_key.clone(),
        absolute_path_display: observation.native_paths.absolute_display.clone(),
        relative_path_key: observation.native_paths.relative_key.clone(),
        relative_path_display: observation.native_paths.relative_display.clone(),
        absolute_path: observation.native_paths.absolute_display.clone(),
        relative_path: relative_path_text,
        file_name: path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        media_type,
        width,
        height,
        captured_at_ms,
        byte_size: metadata.len(),
        modified_at_ms,
        modified_at_seconds: observation.observed.modified_at_seconds,
        modified_at_nanoseconds: observation.observed.modified_at_nanoseconds,
        file_id_key: file_id_key.clone(),
        file_id: file_id.clone(),
    })
}

struct NativePathFields {
    absolute_key: NativePathKey,
    absolute_display: String,
    relative_key: NativePathKey,
    relative_display: String,
}

fn native_path_fields(path: &Path, relative_path: &Path) -> Result<NativePathFields, String> {
    let absolute_key = NativePathKey::from_absolute_path(path).map_err(|error| error.to_string())?;
    let relative_key = NativePathKey::from_relative_path(relative_path).map_err(|error| error.to_string())?;
    Ok(NativePathFields {
        absolute_display: absolute_key.display_lossy(),
        relative_display: relative_key.display_lossy(),
        absolute_key,
        relative_key,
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

pub(crate) fn has_supported_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            let extension = extension.to_ascii_lowercase();
            matches!(
                extension.as_str(),
                "apng"
                    | "avif"
                    | "bmp"
                    | "dds"
                    | "dng"
                    | "exr"
                    | "ff"
                    | "gif"
                    | "hdr"
                    | "ico"
                    | "jfif"
                    | "j2c"
                    | "j2k"
                    | "jpeg"
                    | "jpg"
                    | "jpg2"
                    | "jp2"
                    | "jpc"
                    | "jpf"
                    | "jxl"
                    | "cr2"
                    | "cr3"
                    | "nef"
                    | "nrw"
                    | "arw"
                    | "sr2"
                    | "srf"
                    | "raf"
                    | "orf"
                    | "rw2"
                    | "pef"
                    | "srw"
                    | "pam"
                    | "pbm"
                    | "pgm"
                    | "png"
                    | "pnm"
                    | "ppm"
                    | "psb"
                    | "psd"
                    | "qoi"
                    | "svg"
                    | "svgz"
                    | "tga"
                    | "tif"
                    | "tiff"
                    | "webp"
            ) || (cfg!(any(target_os = "macos", target_os = "linux", windows))
                && matches!(extension.as_str(), "heic" | "heics" | "heif" | "hif"))
        })
}

static JPEG_XL_HOOK: OnceLock<()> = OnceLock::new();

fn register_jpeg_xl_decoder() {
    JPEG_XL_HOOK.get_or_init(|| {
        let _ = jxl_oxide::integration::register_image_decoding_hook();
    });
}

/// What the scan reads from one image file, without decoding its pixels.
struct InspectedImage {
    media_type: String,
    width: u32,
    height: u32,
    captured_at_ms: Option<i64>,
}

impl InspectedImage {
    fn undated(media_type: &str, width: u32, height: u32) -> Self {
        Self {
            media_type: media_type.to_owned(),
            width,
            height,
            captured_at_ms: None,
        }
    }
}

fn inspect_image(path: &Path) -> Result<InspectedImage, String> {
    if let Some(format) = raw_format(path) {
        let byte_len = fs::metadata(path).map_err(|error| error.to_string())?.len();
        if byte_len > MAX_RAW_SOURCE_BYTES as u64 {
            return Err("RAW source exceeds the configured byte limit".to_owned());
        }
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        let metadata = atlas_raw_preview_codec::inspect_raw_preview(&bytes, format, MAX_SOURCE_PIXELS)
            .map_err(|error| error.to_string())?;
        let orientation =
            Orientation::from_exif(metadata.orientation_exif).unwrap_or(Orientation::NoTransforms);
        let (width, height) = oriented_dimensions(metadata.width, metadata.height, orientation);
        return Ok(InspectedImage {
            captured_at_ms: capture_date::from_raw(&bytes),
            ..InspectedImage::undated(format.media_type(), width, height)
        });
    }

    if is_jpeg2000_extension(path) {
        let byte_len = fs::metadata(path).map_err(|error| error.to_string())?.len();
        if byte_len > MAX_JPEG2000_SOURCE_BYTES as u64 {
            return Err("JPEG 2000 source exceeds the configured byte limit".to_owned());
        }
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        let metadata = atlas_jpeg2000_codec::inspect_jpeg2000(&bytes, MAX_SOURCE_PIXELS)
            .map_err(|error| error.to_string())?;
        return Ok(InspectedImage::undated(
            metadata.format.media_type(),
            metadata.width,
            metadata.height,
        ));
    }

    if has_extension(path, "psd") || has_extension(path, "psb") {
        let byte_len = fs::metadata(path).map_err(|error| error.to_string())?.len();
        if byte_len > MAX_PSD_SOURCE_BYTES as u64 {
            return Err("Photoshop source exceeds the configured byte limit".to_owned());
        }
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        let metadata =
            atlas_psd_codec::inspect_psd(&bytes, MAX_SOURCE_PIXELS).map_err(|error| error.to_string())?;
        return Ok(InspectedImage::undated(
            "image/vnd.adobe.photoshop",
            metadata.width,
            metadata.height,
        ));
    }

    if has_extension(path, "svg") || has_extension(path, "svgz") {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        let metadata = if has_extension(path, "svgz") {
            atlas_svg_codec::inspect_svgz(&bytes, MAX_SOURCE_PIXELS)
        } else {
            atlas_svg_codec::inspect_svg(&bytes, MAX_SOURCE_PIXELS)
        }
        .map_err(|error| error.to_string())?;
        return Ok(InspectedImage::undated(
            "image/svg+xml",
            metadata.width,
            metadata.height,
        ));
    }

    register_jpeg_xl_decoder();
    let reader = ImageReader::open(path)
        .map_err(|error| error.to_string())?
        .with_guessed_format()
        .map_err(|error| error.to_string())?;

    if matches!(reader.format(), Some(ImageFormat::Avif)) {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        let metadata =
            atlas_avif_codec::inspect_avif(&bytes, MAX_SOURCE_PIXELS).map_err(|error| error.to_string())?;
        return Ok(InspectedImage::undated(
            "image/avif",
            metadata.width,
            metadata.height,
        ));
    }

    #[cfg(target_os = "macos")]
    if reader.format().is_none() && has_heif_extension(path) {
        return inspect_apple_heif(path);
    }

    #[cfg(any(windows, target_os = "linux"))]
    if reader.format().is_none() && has_heif_extension(path) {
        return inspect_platform_heif(path);
    }

    let media_type = match reader.format() {
        Some(format) => supported_media_type(format)
            .ok_or_else(|| format!("unsupported decoded image format: {format:?}"))?,
        None if has_extension(path, "jxl") => "image/jxl",
        None => return Err("image format could not be identified".to_owned()),
    };
    let is_tiff = matches!(reader.format(), Some(ImageFormat::Tiff));
    let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
    // Read before the orientation, which the JPEG decoder then takes from the same pass over the header.
    let captured_at_ms = if is_tiff {
        // The TIFF decoder does not expose EXIF, but the file itself is the structure EXIF uses.
        File::open(path)
            .ok()
            .and_then(|file| capture_date::from_tiff(BufReader::new(file)))
    } else {
        decoder
            .exif_metadata()
            .ok()
            .flatten()
            .and_then(|block| capture_date::from_exif(&block))
    };
    let (source_width, source_height) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (width, height) = oriented_dimensions(source_width, source_height, orientation);
    Ok(InspectedImage {
        captured_at_ms,
        ..InspectedImage::undated(media_type, width, height)
    })
}

fn has_extension(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(expected))
}

fn raw_format(path: &Path) -> Option<RawFormat> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .and_then(RawFormat::from_extension)
}

fn is_jpeg2000_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "j2c" | "j2k" | "jp2" | "jpc" | "jpf" | "jpg2"
            )
        })
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn has_heif_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "heic" | "heics" | "heif" | "hif"
            )
        })
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn heif_media_type(path: &Path) -> &'static str {
    if has_extension(path, "heics") {
        "image/heic-sequence"
    } else if has_extension(path, "heif") || has_extension(path, "hif") {
        "image/heif"
    } else {
        "image/heic"
    }
}

#[cfg(target_os = "macos")]
fn inspect_apple_heif(path: &Path) -> Result<InspectedImage, String> {
    let source = imageio::ImageSource::from_path(path).map_err(|error| error.to_string())?;
    if source.frame_count() == 0 {
        return Err("HEIF source contains no images".to_owned());
    }
    let properties = source.properties_at_index(0).map_err(|error| error.to_string())?;
    let width = apple_image_dimension(&properties, "PixelWidth")?;
    let height = apple_image_dimension(&properties, "PixelHeight")?;
    let orientation = properties
        .i64("Orientation")
        .map_err(|error| error.to_string())?
        .and_then(|value| u8::try_from(value).ok())
        .and_then(Orientation::from_exif)
        .unwrap_or(Orientation::NoTransforms);
    let (width, height) = oriented_dimensions(width, height, orientation);
    Ok(InspectedImage {
        captured_at_ms: apple_capture_date(&properties),
        ..InspectedImage::undated(heif_media_type(path), width, height)
    })
}

#[cfg(target_os = "macos")]
fn apple_capture_date(properties: &imageio::ImageProperties) -> Option<i64> {
    let exif = properties.dictionary("{Exif}").ok()??;
    let date = exif.string("DateTimeOriginal").ok()??;
    let fraction = exif.string("SubsecTimeOriginal").ok().flatten();
    capture_date::from_text(date.as_bytes(), fraction.as_deref().map(str::as_bytes))
}

#[cfg(target_os = "macos")]
fn apple_image_dimension(properties: &imageio::ImageProperties, key: &str) -> Result<u32, String> {
    properties
        .i64(key)
        .map_err(|error| error.to_string())?
        .and_then(|value| u32::try_from(value).ok())
        .filter(|dimension| *dimension > 0)
        .ok_or_else(|| format!("HEIF {key} is missing or invalid"))
}

#[cfg(any(windows, target_os = "linux"))]
fn inspect_platform_heif(path: &Path) -> Result<InspectedImage, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let metadata = atlas_platform_image_codec::inspect_heif(&bytes, MAX_SOURCE_PIXELS)
        .map_err(|error| error.to_string())?;
    let orientation = Orientation::from_exif(metadata.orientation_exif).unwrap_or(Orientation::NoTransforms);
    let (width, height) = oriented_dimensions(metadata.width, metadata.height, orientation);
    Ok(InspectedImage::undated(heif_media_type(path), width, height))
}

const fn supported_media_type(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Avif => Some("image/avif"),
        ImageFormat::Bmp => Some("image/bmp"),
        ImageFormat::Dds => Some("image/vnd-ms.dds"),
        ImageFormat::Farbfeld => Some("image/x-farbfeld"),
        ImageFormat::Gif => Some("image/gif"),
        ImageFormat::Hdr => Some("image/vnd.radiance"),
        ImageFormat::Ico => Some("image/x-icon"),
        ImageFormat::Jpeg => Some("image/jpeg"),
        ImageFormat::OpenExr => Some("image/x-exr"),
        ImageFormat::Png => Some("image/png"),
        ImageFormat::Pnm => Some("image/x-portable-anymap"),
        ImageFormat::Qoi => Some("image/x-qoi"),
        ImageFormat::Tga => Some("image/x-targa"),
        ImageFormat::Tiff => Some("image/tiff"),
        ImageFormat::WebP => Some("image/webp"),
        _ => None,
    }
}

pub(crate) fn is_hidden_relative_path(path: &Path) -> bool {
    path.components().any(|component| match component {
        Component::Normal(value) => value.to_string_lossy().starts_with('.'),
        Component::CurDir | Component::ParentDir | Component::RootDir | Component::Prefix(_) => false,
    })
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
    use base64::Engine as _;
    use std::fs::{self, FileTimes};
    use std::path::Path;
    #[cfg(unix)]
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    use image::{ImageBuffer, ImageFormat, Rgba};
    use tempfile::tempdir;

    #[cfg(unix)]
    use super::native_path_fields;
    use super::{
        CANDIDATE_RUN_CAPACITY, CandidateSpoolBuilder, MAX_CANDIDATE_RUNS, MAX_SCAN_BATCH_SIZE,
        ScanCancellationToken, ScanError, ScanOptions, ScanSession, has_supported_extension,
        native_timestamp, scan_batch_target, scan_root, timestamp_to_milliseconds,
    };

    pub const JPEG_XL_FIXTURE: &[u8] = &[
        0xff, 0x0a, 0x30, 0x54, 0x10, 0x09, 0x08, 0x06, 0x01, 0x00, 0x78, 0x00, 0x4b, 0x38, 0x41, 0x3c, 0xb6,
        0x3a, 0x51, 0xfe, 0x00, 0x47, 0x1e, 0xa0, 0x85, 0xb8, 0x27, 0x1a, 0x48, 0x45, 0x84, 0x1b, 0x71, 0x4f,
        0xa8, 0x3e, 0x8e, 0x30, 0x03, 0x92, 0x84, 0x01,
    ];

    const AVIF_ALPHA_IROT_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/libavif-alpha-irot.avif.b64");
    const DDS_DXT1_FIXTURE_BASE64: &str = include_str!("../../../tests/fixtures/dds-dxt1-red-4x4.dds.b64");
    const DNG_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/dng-embedded-preview-32x32.dng.b64");
    const JP2_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/openjpeg-lossless-rgba-32x32.jp2.b64");
    const J2K_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/openjpeg-lossy-rgb-512x384.j2k.b64");
    const PSD_FIXTURE_BASE64: &str = include_str!("../../../tests/fixtures/photoshop-rle-32x32.psd.b64");
    const SVGZ_FIXTURE_BASE64: &str = include_str!("../../../tests/fixtures/svgz-red-40x20.svgz.b64");

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    const HEIC_FIXTURE_BASE64: &str = include_str!("../../../tests/fixtures/macos-imageio-tiny.heic.b64");

    #[test]
    fn native_timestamp_uses_floor_seconds_before_the_epoch() {
        let one_millisecond_before_epoch = UNIX_EPOCH
            .checked_sub(Duration::from_millis(1))
            .unwrap_or_else(|| unreachable!("the Unix epoch must support subtraction"));
        assert_eq!(
            native_timestamp(one_millisecond_before_epoch),
            Some((-1, 999_000_000))
        );
        assert_eq!(timestamp_to_milliseconds(-1, 999_000_000), Some(-1));
    }

    #[test]
    fn scanner_carries_filesystem_nanoseconds_without_millisecond_reconstruction()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let image_path = directory.path().join("exact.png");
        ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&image_path, ImageFormat::Png)?;
        let requested = UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789);
        let file = fs::OpenOptions::new().write(true).open(&image_path)?;
        file.set_times(FileTimes::new().set_modified(requested))?;
        let observed_time = fs::metadata(&image_path)?.modified()?;
        let expected = native_timestamp(observed_time).ok_or("fixture timestamp must fit")?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        let observation = report
            .observed_path_keys
            .first()
            .ok_or("missing exact scan observation")?;
        let asset = report.assets.first().ok_or("missing decoded asset")?;
        assert_eq!(
            (
                observation.modified_at_seconds,
                observation.modified_at_nanoseconds
            ),
            expected
        );
        assert_eq!(
            (asset.modified_at_seconds, asset.modified_at_nanoseconds),
            expected
        );
        assert_eq!(
            observation.modified_at_ms,
            timestamp_to_milliseconds(expected.0, expected.1).ok_or("fixture milliseconds must fit")?
        );
        Ok(())
    }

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
    fn recognizes_the_supported_image_extension_matrix() {
        for extension in [
            "apng", "arw", "avif", "bmp", "cr2", "cr3", "dds", "dng", "exr", "ff", "gif", "hdr", "ico",
            "jfif", "j2c", "j2k", "jpeg", "jpg", "jpg2", "jp2", "jpc", "jpf", "jxl", "nef", "nrw", "orf",
            "pam", "pbm", "pef", "pgm", "png", "pnm", "ppm", "psb", "psd", "qoi", "raf", "rw2", "sr2", "srf",
            "srw", "svg", "svgz", "tga", "tif", "tiff", "webp",
        ] {
            assert!(has_supported_extension(Path::new(&format!("image.{extension}"))));
            assert!(has_supported_extension(Path::new(&format!(
                "image.{}",
                extension.to_ascii_uppercase()
            ))));
        }
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        for extension in ["heic", "heics", "heif", "hif"] {
            assert!(has_supported_extension(Path::new(&format!("image.{extension}"))));
            assert!(has_supported_extension(Path::new(&format!(
                "image.{}",
                extension.to_ascii_uppercase()
            ))));
        }
        for extension in ["av2", "pdf", "txt"] {
            assert!(!has_supported_extension(Path::new(&format!("image.{extension}"))));
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        for extension in ["heic", "heics", "heif", "hif"] {
            assert!(!has_supported_extension(Path::new(&format!("image.{extension}"))));
        }
    }

    #[test]
    fn scans_webp_avif_and_jpeg_xl_as_first_class_assets() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let image = ImageBuffer::from_pixel(32, 20, Rgba([190_u8, 120, 30, 255]));
        for (name, format) in [
            ("sample.webp", ImageFormat::WebP),
            ("sample.avif", ImageFormat::Avif),
        ] {
            image.save_with_format(directory.path().join(name), format)?;
        }
        std::fs::write(directory.path().join("sample.jxl"), JPEG_XL_FIXTURE)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        let media_types = report
            .assets
            .iter()
            .map(|asset| asset.media_type.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            media_types,
            ["image/avif", "image/jxl", "image/webp"].into_iter().collect()
        );
        assert_eq!(report.skipped_count, 0);
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[test]
    fn scans_avif_using_its_transformed_display_dimensions() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let encoded =
            base64::engine::general_purpose::STANDARD.decode(AVIF_ALPHA_IROT_FIXTURE_BASE64.trim())?;
        std::fs::write(directory.path().join("alpha-rotated.avif"), encoded)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(report.assets.len(), 1, "scan issues: {:?}", report.issues);
        assert_eq!(report.assets[0].media_type, "image/avif");
        assert_eq!((report.assets[0].width, report.assets[0].height), (256, 512));
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[test]
    fn scans_svg_as_a_first_class_asset_without_loading_external_resources()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        std::fs::write(
            directory.path().join("vector.svg"),
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180">
                <rect width="320" height="180" fill="#ffcc44"/>
                <image href="/private/secret.png" width="100" height="100"/>
            </svg>"##,
        )?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(report.assets.len(), 1, "scan issues: {:?}", report.issues);
        assert_eq!(report.assets[0].media_type, "image/svg+xml");
        assert_eq!((report.assets[0].width, report.assets[0].height), (320, 180));
        assert_eq!(report.skipped_count, 0);
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[test]
    fn scans_svgz_and_dxt1_dds_as_first_class_assets() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let svgz = base64::engine::general_purpose::STANDARD.decode(SVGZ_FIXTURE_BASE64.trim())?;
        let dds = base64::engine::general_purpose::STANDARD.decode(DDS_DXT1_FIXTURE_BASE64.trim())?;
        std::fs::write(directory.path().join("compressed.svgz"), svgz)?;
        std::fs::write(directory.path().join("texture.dds"), dds)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(report.assets.len(), 2, "scan issues: {:?}", report.issues);
        let svgz = report
            .assets
            .iter()
            .find(|asset| asset.relative_path == "compressed.svgz")
            .ok_or("missing SVGZ asset")?;
        assert_eq!(svgz.media_type, "image/svg+xml");
        assert_eq!((svgz.width, svgz.height), (40, 20));
        let dds = report
            .assets
            .iter()
            .find(|asset| asset.relative_path == "texture.dds")
            .ok_or("missing DDS asset")?;
        assert_eq!(dds.media_type, "image/vnd-ms.dds");
        assert_eq!((dds.width, dds.height), (4, 4));
        assert_eq!(report.skipped_count, 0);
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[test]
    fn scans_a_dng_embedded_preview_as_a_first_class_asset() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let dng = base64::engine::general_purpose::STANDARD.decode(DNG_FIXTURE_BASE64.trim())?;
        std::fs::write(directory.path().join("camera.dng"), dng)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(report.assets.len(), 1, "scan issues: {:?}", report.issues);
        assert_eq!(report.assets[0].media_type, "image/x-adobe-dng");
        assert_eq!((report.assets[0].width, report.assets[0].height), (32, 32));
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[test]
    fn scans_jp2_and_raw_j2k_as_first_class_assets() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let jp2 = base64::engine::general_purpose::STANDARD
            .decode(JP2_FIXTURE_BASE64.split_whitespace().collect::<String>())?;
        let j2k = base64::engine::general_purpose::STANDARD
            .decode(J2K_FIXTURE_BASE64.split_whitespace().collect::<String>())?;
        std::fs::write(directory.path().join("lossless.jp2"), jp2)?;
        std::fs::write(directory.path().join("lossy.j2k"), j2k)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(report.assets.len(), 2, "scan issues: {:?}", report.issues);
        let jp2 = report
            .assets
            .iter()
            .find(|asset| asset.media_type == "image/jp2")
            .ok_or("missing JP2 asset")?;
        let j2k = report
            .assets
            .iter()
            .find(|asset| asset.media_type == "image/j2c")
            .ok_or("missing J2K asset")?;
        assert_eq!((jp2.width, jp2.height), (32, 32));
        assert_eq!((j2k.width, j2k.height), (512, 384));
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[test]
    fn scans_a_flattened_photoshop_document_as_a_first_class_asset() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempdir()?;
        let psd = base64::engine::general_purpose::STANDARD
            .decode(PSD_FIXTURE_BASE64.split_whitespace().collect::<String>())?;
        std::fs::write(directory.path().join("composition.psd"), psd)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(report.assets.len(), 1, "scan issues: {:?}", report.issues);
        assert_eq!(report.assets[0].media_type, "image/vnd.adobe.photoshop");
        assert_eq!((report.assets[0].width, report.assets[0].height), (32, 32));
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[test]
    fn malformed_dng_is_reported_without_aborting_the_scan() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        std::fs::write(directory.path().join("malformed.dng"), b"II*\0\x08\0\0\0")?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert!(report.assets.is_empty());
        assert_eq!(report.observed_path_keys.len(), 1);
        assert_eq!(report.issues.len(), 1);
        assert!(report.reconciliation_safe);
        Ok(())
    }

    #[test]
    fn malformed_psd_is_reported_without_aborting_the_scan() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        std::fs::write(directory.path().join("malformed.psd"), b"8BPS\0\x01")?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert!(report.assets.is_empty());
        assert_eq!(report.observed_path_keys.len(), 1);
        assert_eq!(report.issues.len(), 1);
        assert!(report.reconciliation_safe);
        Ok(())
    }

    #[test]
    fn malformed_svg_is_reported_without_aborting_the_scan() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        std::fs::write(directory.path().join("malformed.svg"), b"<svg")?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert!(report.assets.is_empty());
        assert_eq!(report.issues.len(), 1);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn scans_heic_as_a_first_class_asset_through_imageio() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("iphone.heic");
        let encoded = base64::engine::general_purpose::STANDARD.decode(HEIC_FIXTURE_BASE64.trim())?;
        std::fs::write(path, encoded)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(report.assets.len(), 1);
        assert_eq!(report.assets[0].media_type, "image/heic");
        assert_eq!((report.assets[0].width, report.assets[0].height), (512, 384));
        assert_eq!(report.skipped_count, 0);
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn scans_heic_as_a_first_class_asset_through_libheif() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("iphone.heic");
        let encoded = base64::engine::general_purpose::STANDARD.decode(HEIC_FIXTURE_BASE64.trim())?;
        std::fs::write(path, encoded)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(report.assets.len(), 1, "scan issues: {:?}", report.issues);
        assert_eq!(report.assets[0].media_type, "image/heic");
        assert_eq!((report.assets[0].width, report.assets[0].height), (512, 384));
        assert_eq!(report.skipped_count, 0);
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn scans_heic_as_a_first_class_asset_through_wic() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("iphone.heic");
        let encoded = base64::engine::general_purpose::STANDARD.decode(HEIC_FIXTURE_BASE64.trim())?;
        std::fs::write(path, encoded)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert_eq!(report.assets.len(), 1, "scan issues: {:?}", report.issues);
        assert_eq!(report.assets[0].media_type, "image/heic");
        assert_eq!((report.assets[0].width, report.assets[0].height), (512, 384));
        assert_eq!(report.skipped_count, 0);
        assert!(report.issues.is_empty(), "scan issues: {:?}", report.issues);
        Ok(())
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn malformed_heic_is_reported_without_aborting_the_scan() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        std::fs::write(
            directory.path().join("malformed.heic"),
            b"\0\0\0\x18ftypheic\0\0\0\0heic",
        )?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert!(report.assets.is_empty());
        assert_eq!(report.issues.len(), 1);
        Ok(())
    }

    #[test]
    fn malformed_avif_is_reported_without_aborting_the_scan() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("malformed.avif");
        let image = ImageBuffer::from_pixel(32, 20, Rgba([190_u8, 120, 30, 255]));
        image.save_with_format(&path, ImageFormat::Avif)?;
        let mut malformed = std::fs::read(&path)?;
        malformed.truncate(malformed.len().saturating_sub(7));
        std::fs::write(&path, malformed)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert!(report.assets.is_empty());
        assert_eq!(report.issues.len(), 1);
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

    #[test]
    fn candidate_spool_keeps_order_and_memory_fan_in_bounded_across_collapses()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut builder = CandidateSpoolBuilder::with_limits(2, 3);
        for name in [
            "09.png", "01.png", "08.png", "02.png", "07.png", "03.png", "06.png", "04.png", "05.png",
        ] {
            builder.push(std::path::Path::new(name))?;
            assert!(builder.buffer.len() <= 2);
            assert!(builder.runs.len() < 3);
        }
        let mut spool = builder.finish()?;
        assert_eq!(spool.len(), 9);
        assert!(spool.merger.readers.len() < 3);

        let mut names = Vec::new();
        while let Some(key) = spool.next_key()? {
            names.push(key.display_lossy());
        }
        assert_eq!(
            names,
            [
                "01.png", "02.png", "03.png", "04.png", "05.png", "06.png", "07.png", "08.png", "09.png"
            ]
        );
        Ok(())
    }

    #[test]
    fn candidate_spool_requeues_uncommitted_keys_and_caps_batch_backpressure()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut builder = CandidateSpoolBuilder::with_limits(2, 3);
        for name in ["a.png", "b.png", "c.png"] {
            builder.push(std::path::Path::new(name))?;
        }
        let mut spool = builder.finish()?;
        let first = spool.next_key()?.ok_or("first candidate missing")?;
        let second = spool.next_key()?.ok_or("second candidate missing")?;
        spool.requeue_front(vec![first, second]);

        let mut names = Vec::new();
        while let Some(key) = spool.next_key()? {
            names.push(key.display_lossy());
        }
        assert_eq!(names, ["a.png", "b.png", "c.png"]);
        assert_eq!(scan_batch_target(0), 1);
        assert_eq!(scan_batch_target(256), 256);
        assert_eq!(scan_batch_target(usize::MAX), MAX_SCAN_BATCH_SIZE);
        Ok(())
    }

    #[test]
    #[ignore = "release-only million-entry spool evidence"]
    fn million_candidate_spool_benchmark() -> Result<(), Box<dyn std::error::Error>> {
        const ENTRY_COUNT: usize = 1_000_000;
        const PEAK_WORKING_SET_BUDGET_BYTES: usize = 128 * 1024 * 1024;
        const SAMPLE_BLOCK: usize = 10_000;

        let output = std::env::var_os("INFINITE_VIEWER_SCAN_SPOOL_BENCH_OUTPUT")
            .or_else(|| std::env::var_os("ATLAS_SCAN_SPOOL_BENCH_OUTPUT"))
            .map(std::path::PathBuf::from)
            .ok_or("INFINITE_VIEWER_SCAN_SPOOL_BENCH_OUTPUT is required")?;
        let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")
            .or_else(|_| std::env::var("ATLAS_BENCH_MACHINE"))?;
        let git_output = std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .output()?;
        if !git_output.status.success() {
            return Err("git rev-parse HEAD failed".into());
        }
        let git_sha = String::from_utf8(git_output.stdout)?.trim().to_owned();
        let started = std::time::Instant::now();
        let mut builder = CandidateSpoolBuilder::new();
        let mut push_samples_us = Vec::with_capacity(ENTRY_COUNT / SAMPLE_BLOCK);
        let mut peak_buffered_candidates = 0_usize;
        let mut peak_run_files = 0_usize;
        for block in 0..(ENTRY_COUNT / SAMPLE_BLOCK) {
            let sample_started = std::time::Instant::now();
            for offset in 0..SAMPLE_BLOCK {
                let ordinal = ENTRY_COUNT
                    .saturating_sub(1)
                    .saturating_sub(block.saturating_mul(SAMPLE_BLOCK).saturating_add(offset));
                builder.push(std::path::Path::new(&format!("candidate-{ordinal:07}.png")))?;
                peak_buffered_candidates = peak_buffered_candidates.max(builder.buffer.len());
                peak_run_files = peak_run_files.max(builder.runs.len());
            }
            push_samples_us.push(sample_started.elapsed().as_micros());
        }
        let mut spool = builder.finish()?;
        let merge_reader_count = spool.merger.readers.len();
        let mut pop_samples_us = Vec::with_capacity(ENTRY_COUNT / SAMPLE_BLOCK);
        for block in 0..(ENTRY_COUNT / SAMPLE_BLOCK) {
            let sample_started = std::time::Instant::now();
            for offset in 0..SAMPLE_BLOCK {
                let ordinal = block.saturating_mul(SAMPLE_BLOCK).saturating_add(offset);
                let key = spool.next_key()?.ok_or("candidate spool ended early")?;
                assert_eq!(key.display_lossy(), format!("candidate-{ordinal:07}.png"));
            }
            pop_samples_us.push(sample_started.elapsed().as_micros());
        }
        assert!(spool.next_key()?.is_none());
        let peak_working_set_bytes = peak_working_set_bytes()?;
        let evidence_valid = !machine.trim().is_empty() && git_sha.len() == 40;
        let passed = !cfg!(debug_assertions)
            && evidence_valid
            && peak_working_set_bytes <= PEAK_WORKING_SET_BUDGET_BYTES
            && peak_buffered_candidates <= CANDIDATE_RUN_CAPACITY
            && peak_run_files < MAX_CANDIDATE_RUNS
            && merge_reader_count < MAX_CANDIDATE_RUNS;
        let report = serde_json::json!({
            "schemaVersion": 1,
            "profile": "scan-spool-1m",
            "machine": machine,
            "gitSha": git_sha,
            "generatedAtUnixMs": super::now_ms()?,
            "releaseBuild": !cfg!(debug_assertions),
            "evidenceValid": evidence_valid,
            "entryCount": ENTRY_COUNT,
            "runCapacity": CANDIDATE_RUN_CAPACITY,
            "maximumRunFiles": MAX_CANDIDATE_RUNS,
            "peakWorkingSetBudgetBytes": PEAK_WORKING_SET_BUDGET_BYTES,
            "peakWorkingSetBytes": peak_working_set_bytes,
            "peakBufferedCandidates": peak_buffered_candidates,
            "peakRunFiles": peak_run_files,
            "mergeReaderCount": merge_reader_count,
            "measuredDurationMs": started.elapsed().as_millis(),
            "passed": passed,
            "scenarios": [
                benchmark_samples("candidate-spool-push-10k", &mut push_samples_us),
                benchmark_samples("candidate-spool-pop-10k", &mut pop_samples_us),
            ],
        });
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(output, serde_json::to_vec_pretty(&report)?)?;
        assert!(passed);
        Ok(())
    }

    fn benchmark_samples(name: &str, samples: &mut [u128]) -> serde_json::Value {
        samples.sort_unstable();
        let measured_duration_us = samples.iter().copied().sum::<u128>();
        serde_json::json!({
            "name": name,
            "sampleCount": samples.len(),
            "quantileSampleCount": samples.len(),
            "measuredDurationMs": measured_duration_us / 1_000,
            "p50Us": percentile(samples, 50),
            "p95Us": percentile(samples, 95),
            "p99Us": percentile(samples, 99),
            "maxUs": samples.last().copied().unwrap_or_default(),
        })
    }

    fn percentile(samples: &[u128], percentile: usize) -> u128 {
        if samples.is_empty() {
            return 0;
        }
        let rank = samples.len().saturating_mul(percentile).saturating_add(99) / 100;
        samples[rank.saturating_sub(1).min(samples.len().saturating_sub(1))]
    }

    #[cfg(windows)]
    fn peak_working_set_bytes() -> Result<usize, Box<dyn std::error::Error>> {
        let query = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &query])
            .output()?;
        if !output.status.success() {
            return Err("PowerShell could not read the benchmark process working set".into());
        }
        Ok(String::from_utf8(output.stdout)?.trim().parse()?)
    }

    #[cfg(not(windows))]
    fn peak_working_set_bytes() -> Result<usize, Box<dyn std::error::Error>> {
        Err("peak working set evidence is only implemented for Windows".into())
    }

    #[test]
    fn batched_scan_reports_monotone_bounded_progress() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let image = ImageBuffer::from_pixel(16, 16, Rgba([0_u8, 0, 0, 255]));
        for index in 0..5 {
            image.save_with_format(
                directory.path().join(format!("image-{index}.png")),
                ImageFormat::Png,
            )?;
        }
        std::fs::write(directory.path().join("broken.png"), b"not an image")?;
        std::fs::write(directory.path().join("ignored.txt"), b"not an image")?;

        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        let scan_id = session.progress().scan_id;
        assert_eq!(session.progress().processed_count, 0);
        assert_eq!(session.progress().total_count, 6);
        assert_eq!(session.progress().skipped_count, 1);
        assert!(matches!(
            ScanSession::start(directory.path(), ScanOptions::default())?.finish(),
            Err(ScanError::IncompleteSession {
                processed_count: 0,
                total_count: 6,
                pending_issue_count: 0,
            })
        ));

        let mut processed_counts = Vec::new();
        let mut batch_sizes = Vec::new();
        let mut batch_starts = Vec::new();
        while let Some(batch) = session.next_batch(2) {
            assert_eq!(batch.progress.scan_id, scan_id);
            assert!(batch.start_processed_count <= batch.progress.processed_count);
            assert!(batch.progress.processed_count <= batch.progress.total_count);
            batch_starts.push(batch.start_processed_count);
            processed_counts.push(batch.progress.processed_count);
            batch_sizes.push(batch.assets.len());
        }
        let completion = session.finish()?;

        assert_eq!(processed_counts, vec![2, 4, 6]);
        assert_eq!(batch_starts, vec![0, 2, 4]);
        assert_eq!(batch_sizes.iter().sum::<usize>(), 5);
        assert_eq!(completion.progress.discovered_count, 5);
        assert_eq!(completion.progress.scan_id, scan_id);
        assert_eq!(completion.progress.issue_count, 1);
        assert_eq!(
            completion.progress.processed_count,
            completion.progress.total_count
        );
        Ok(())
    }

    #[test]
    fn cancellation_preserves_session_progress_for_a_deterministic_retry()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let image = ImageBuffer::from_pixel(16, 16, Rgba([0_u8, 0, 0, 255]));
        image.save_with_format(directory.path().join("image.png"), ImageFormat::Png)?;
        let scan_id = uuid::Uuid::new_v4();
        let cancellation = ScanCancellationToken::default();
        let mut session = ScanSession::start_with_id(directory.path(), ScanOptions::default(), scan_id)?;
        session.pending_issues.push(super::ScanIssue {
            path: directory.path().display().to_string(),
            message: "synthetic enumeration issue".to_owned(),
        });
        session.issue_count = 1;
        assert!(cancellation.cancel());

        assert!(matches!(
            session.next_batch_cancellable(256, &cancellation),
            Err(ScanError::Cancelled { scan_id: cancelled_id }) if cancelled_id == scan_id
        ));
        assert_eq!(session.progress().processed_count, 0);
        assert_eq!(session.pending_issues.len(), 1);

        let retry = session
            .next_batch_cancellable(256, &ScanCancellationToken::default())?
            .ok_or("expected retry batch")?;
        assert_eq!(retry.start_processed_count, 0);
        assert_eq!(retry.progress.processed_count, 1);
        assert_eq!(retry.assets.len(), 1);
        assert_eq!(retry.issues.len(), 1);
        Ok(())
    }

    #[test]
    fn issue_only_batch_advances_cursor_and_keeps_interval_contiguous()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let image_path = directory.path().join("vanished.png");
        ImageBuffer::from_pixel(8, 8, Rgba([0_u8, 0, 0, 255]))
            .save_with_format(&image_path, ImageFormat::Png)?;
        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        fs::remove_file(image_path)?;

        let batch = session.next_batch(256).ok_or("expected issue-only batch")?;
        assert_eq!(batch.start_processed_count, 0);
        assert_eq!(batch.progress.processed_count, 1);
        assert_eq!(batch.assets.len(), 0);
        assert_eq!(batch.issues.len(), 1);
        assert!(batch.start_processed_count <= batch.progress.processed_count);
        assert!(session.next_batch(256).is_none());
        Ok(())
    }

    #[test]
    fn cancellation_is_observed_before_enumeration_starts() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let scan_id = uuid::Uuid::new_v4();
        let cancellation = ScanCancellationToken::default();
        assert!(cancellation.cancel());

        assert!(matches!(
            ScanSession::start_cancellable(
                directory.path(),
                ScanOptions::default(),
                scan_id,
                &cancellation,
            ),
            Err(ScanError::Cancelled { scan_id: cancelled_id }) if cancelled_id == scan_id
        ));
        Ok(())
    }

    #[test]
    fn completion_and_cancellation_have_one_atomic_winner() {
        let completion_wins = ScanCancellationToken::default();
        assert!(completion_wins.try_begin_completion());
        assert!(!completion_wins.cancel());
        assert!(!completion_wins.is_cancelled());

        let cancellation_wins = ScanCancellationToken::default();
        assert!(cancellation_wins.cancel());
        assert!(!cancellation_wins.try_begin_completion());
        assert!(cancellation_wins.is_cancelled());
    }

    #[test]
    fn scan_session_cannot_finish_before_enumeration_issues_are_published()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        session.pending_issues.push(super::ScanIssue {
            path: directory.path().display().to_string(),
            message: "synthetic enumeration failure".to_owned(),
        });
        session.issue_count = 1;

        assert!(matches!(
            session.finish(),
            Err(ScanError::IncompleteSession {
                processed_count: 0,
                total_count: 0,
                pending_issue_count: 1,
            })
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn invalid_utf8_names_keep_distinct_native_keys_without_panicking()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::ffi::OsStringExt;

        let first_name = std::ffi::OsString::from_vec(vec![b'a', 0xff, b'.', b'p', b'n', b'g']);
        let second_name = std::ffi::OsString::from_vec(vec![b'a', 0xfe, b'.', b'p', b'n', b'g']);
        let root = Path::new("/library");
        let first = native_path_fields(&root.join(&first_name), Path::new(&first_name))?;
        let second = native_path_fields(&root.join(&second_name), Path::new(&second_name))?;
        assert_eq!(first.relative_display, second.relative_display);
        assert_ne!(first.relative_key, second.relative_key);
        assert_ne!(first.absolute_key, second.absolute_key);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn native_relative_key_round_trips_the_scanned_relative_path() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::ffi::OsStringExt;

        let name = std::ffi::OsString::from_vec(vec![b'r', 0xff, b'.', b'p', b'n', b'g']);
        let fields = native_path_fields(&Path::new("/library").join(&name), Path::new(&name))?;
        assert_eq!(fields.relative_key.to_path_buf()?, PathBuf::from(name));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn native_file_identity_survives_a_rename() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let before = directory.path().join("before.png");
        ImageBuffer::from_pixel(16, 16, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&before, ImageFormat::Png)?;
        let first = scan_root(directory.path(), ScanOptions::default())?;
        let after = directory.path().join("after.png");
        fs::rename(&before, &after)?;
        let second = scan_root(directory.path(), ScanOptions::default())?;

        assert_eq!(first.assets.len(), 1);
        assert_eq!(second.assets.len(), 1);
        assert_eq!(first.assets[0].file_id_key, second.assets[0].file_id_key);
        assert!(first.assets[0].file_id_key.is_some());
        assert_eq!(first.assets[0].file_id, second.assets[0].file_id);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn native_file_identity_matches_hard_links() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let original = directory.path().join("original.png");
        ImageBuffer::from_pixel(16, 16, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&original, ImageFormat::Png)?;
        let linked = directory.path().join("linked.png");
        fs::hard_link(&original, &linked)?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        let original = report
            .assets
            .iter()
            .find(|asset| asset.relative_path == "original.png")
            .ok_or("missing original scan observation")?;
        let linked = report
            .assets
            .iter()
            .find(|asset| asset.relative_path == "linked.png")
            .ok_or("missing hard-link scan observation")?;
        assert_eq!(original.file_id_key, linked.file_id_key);
        assert!(original.file_id_key.is_some());
        assert_eq!(original.file_id, linked.file_id);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn native_file_identity_changes_for_a_replacement_at_the_same_path()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let selected = directory.path().join("selected.png");
        ImageBuffer::from_pixel(16, 16, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&selected, ImageFormat::Png)?;
        let first = scan_root(directory.path(), ScanOptions::default())?;
        let original_key = first.assets[0]
            .file_id_key
            .clone()
            .ok_or("Unix observation must expose a native file identity")?;

        // Keep the old inode alive under a different name, so the replacement cannot reuse it.
        fs::rename(&selected, directory.path().join("archived.png"))?;
        ImageBuffer::from_pixel(16, 16, Rgba([3_u8, 2, 1, 255]))
            .save_with_format(&selected, ImageFormat::Png)?;
        let second = scan_root(directory.path(), ScanOptions::default())?;
        let replacement_key = second
            .assets
            .iter()
            .find(|asset| asset.relative_path == "selected.png")
            .and_then(|asset| asset.file_id_key.clone())
            .ok_or("replacement observation must expose a native file identity")?;
        assert_ne!(original_key, replacement_key);
        Ok(())
    }

    #[test]
    fn corrupt_image_keeps_complete_observation_but_reports_decode_issue()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let corrupt = directory.path().join("corrupt.png");
        fs::write(&corrupt, b"not an image")?;

        let report = scan_root(directory.path(), ScanOptions::default())?;
        assert!(report.assets.is_empty());
        assert_eq!(report.observed_path_keys.len(), 1);
        let observed = &report.observed_path_keys[0];
        assert_eq!(observed.relative_path_display, "corrupt.png");
        assert_eq!(observed.byte_size, 12);
        assert!(observed.modified_at_ms > 0);
        assert!(observed.file_id_key.is_some());
        assert_eq!(report.issues.len(), 1);
        assert!(!report.issues[0].message.is_empty());
        assert!(report.reconciliation_safe);
        Ok(())
    }

    #[test]
    fn deleted_after_enumeration_reports_issue_without_inventing_observation()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let image_path = directory.path().join("gone.png");
        ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&image_path, ImageFormat::Png)?;

        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        fs::remove_file(&image_path)?;
        let batch = session.next_batch(1).ok_or("expected deleted candidate batch")?;
        assert!(batch.assets.is_empty());
        assert!(batch.observed_path_keys.is_empty());
        assert_eq!(batch.issues.len(), 1);
        assert!(!session.reconciliation_safe);
        Ok(())
    }
}
