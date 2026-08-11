use std::{
    collections::{BTreeSet, HashSet},
    ffi::OsString,
    path::{Component, Path},
};

use atlas_native_file_id::{NativeFileIdKey, NativeFileIdPlatform};
use atlas_native_path_key::{NativePathKey, NativePathKind, NativePathPlatform};
use thiserror::Error;
use uuid::Uuid;

use crate::{MissingValuePolicy, RenameTemplate, RenameValues, RenderError, render_template};

/// Hard safety cap for one rename plan.
pub const MAX_RENAME_BATCH_ENTRIES: usize = 10_000;
const PLAN_HASH_DOMAIN: &[u8] = b"infinite-viewer/rename-plan/v1\0";

/// Exact filesystem modification time used as part of a mutation fence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeTimestamp {
    seconds: i64,
    nanoseconds: u32,
}

impl NativeTimestamp {
    /// Creates a normalized timestamp when nanoseconds are below one second.
    #[must_use]
    pub const fn new(seconds: i64, nanoseconds: u32) -> Option<Self> {
        if nanoseconds < 1_000_000_000 {
            Some(Self { seconds, nanoseconds })
        } else {
            None
        }
    }

    /// Returns whole seconds relative to the Unix epoch.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.seconds
    }

    /// Returns the normalized sub-second nanosecond field.
    #[must_use]
    pub const fn nanoseconds(self) -> u32 {
        self.nanoseconds
    }
}

/// Source identity captured by the catalogue/filesystem snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenameFingerprint {
    file_id: NativeFileIdKey,
    byte_size: u64,
    modified_at: NativeTimestamp,
}

impl RenameFingerprint {
    /// Creates a required native identity fence for rename 0.1.
    #[must_use]
    pub const fn new(file_id: NativeFileIdKey, byte_size: u64, modified_at: NativeTimestamp) -> Self {
        Self {
            file_id,
            byte_size,
            modified_at,
        }
    }

    /// Returns the native file identifier captured with this source.
    #[must_use]
    pub const fn file_id(&self) -> &NativeFileIdKey {
        &self.file_id
    }

    /// Returns the exact source size.
    #[must_use]
    pub const fn byte_size(&self) -> u64 {
        self.byte_size
    }

    /// Returns the exact source modification time.
    #[must_use]
    pub const fn modified_at(&self) -> NativeTimestamp {
        self.modified_at
    }
}

/// One catalogue selection submitted to the pure planner.
pub struct RenameCandidate {
    asset_id: Uuid,
    location_id: Uuid,
    source_path: NativePathKey,
    fingerprint: RenameFingerprint,
    stable_order: u64,
    values: RenameValues,
}

/// One immutable entry used to construct the exact inverse of a completed rename.
///
/// The current source is the completed operation's destination and `target_path` is its former
/// source. Exact native paths intentionally remain non-serializable and non-printable.
pub struct UndoRenameCandidate {
    asset_id: Uuid,
    location_id: Uuid,
    source_path: NativePathKey,
    target_path: NativePathKey,
    fingerprint: RenameFingerprint,
    stable_order: u64,
}

impl UndoRenameCandidate {
    /// Creates inverse planning evidence from one completed journal entry.
    #[must_use]
    pub const fn new(
        asset_id: Uuid,
        location_id: Uuid,
        source_path: NativePathKey,
        target_path: NativePathKey,
        fingerprint: RenameFingerprint,
        stable_order: u64,
    ) -> Self {
        Self {
            asset_id,
            location_id,
            source_path,
            target_path,
            fingerprint,
            stable_order,
        }
    }
}

impl RenameCandidate {
    /// Creates a candidate from an immutable catalogue/filesystem snapshot.
    #[must_use]
    pub const fn new(
        asset_id: Uuid,
        location_id: Uuid,
        source_path: NativePathKey,
        fingerprint: RenameFingerprint,
        stable_order: u64,
        values: RenameValues,
    ) -> Self {
        Self {
            asset_id,
            location_id,
            source_path,
            fingerprint,
            stable_order,
            values,
        }
    }

    /// Returns the exact absolute source key captured in the snapshot.
    #[must_use]
    pub const fn source_path(&self) -> &NativePathKey {
        &self.source_path
    }
}

/// Complete native occupancy snapshot used for exact no-clobber planning.
pub struct RenameSnapshot {
    candidates: Vec<RenameCandidate>,
    occupied_paths: BTreeSet<NativePathKey>,
}

impl RenameSnapshot {
    /// Creates a snapshot. Every candidate source must appear in `occupied_paths`.
    #[must_use]
    pub const fn new(candidates: Vec<RenameCandidate>, occupied_paths: BTreeSet<NativePathKey>) -> Self {
        Self {
            candidates,
            occupied_paths,
        }
    }
}

/// Bounded deterministic planning options.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlanOptions {
    /// First sequence number assigned after stable sorting.
    pub sequence_start: u64,
    /// Entry cap for this operation, never above [`MAX_RENAME_BATCH_ENTRIES`].
    pub max_entries: usize,
    /// Explicit behavior for missing optional template values.
    pub missing_value_policy: MissingValuePolicy,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self {
            sequence_start: 1,
            max_entries: MAX_RENAME_BATCH_ENTRIES,
            missing_value_policy: MissingValuePolicy::Error,
        }
    }
}

/// Whether a planned entry changes its exact native path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum PlanAction {
    /// Source and destination are exactly identical.
    Unchanged = 0,
    /// The entry must move through the future native executor.
    Rename = 1,
}

/// One immutable entry in a deterministic rename plan.
#[derive(Clone, Eq, PartialEq)]
pub struct RenamePlanEntry {
    asset_id: Uuid,
    location_id: Uuid,
    sequence: u64,
    source_path: NativePathKey,
    target_path: NativePathKey,
    target_name: NativePathKey,
    fingerprint: RenameFingerprint,
    action: PlanAction,
}

impl RenamePlanEntry {
    /// Returns the persistent asset identity.
    #[must_use]
    pub const fn asset_id(&self) -> Uuid {
        self.asset_id
    }

    /// Returns the persistent location identity.
    #[must_use]
    pub const fn location_id(&self) -> Uuid {
        self.location_id
    }

    /// Returns the stable sequence assigned by the planner.
    #[must_use]
    pub const fn sequence(&self) -> u64 {
        self.sequence
    }

    /// Returns the exact absolute source key.
    #[must_use]
    pub const fn source_path(&self) -> &NativePathKey {
        &self.source_path
    }

    /// Returns the exact absolute destination key.
    #[must_use]
    pub const fn target_path(&self) -> &NativePathKey {
        &self.target_path
    }

    /// Returns the exact one-component relative destination name.
    #[must_use]
    pub const fn target_name(&self) -> &NativePathKey {
        &self.target_name
    }

    /// Returns the source identity fence.
    #[must_use]
    pub const fn fingerprint(&self) -> &RenameFingerprint {
        &self.fingerprint
    }

    /// Returns whether this entry is unchanged or must be renamed.
    #[must_use]
    pub const fn action(&self) -> PlanAction {
        self.action
    }
}

/// Immutable, canonically hashed rename plan.
#[derive(Clone, Eq, PartialEq)]
pub struct RenamePlan {
    entries: Box<[RenamePlanEntry]>,
    hash: [u8; 32],
}

impl RenamePlan {
    /// Returns entries in stable planning order.
    #[must_use]
    pub fn entries(&self) -> &[RenamePlanEntry] {
        &self.entries
    }

    /// Returns the BLAKE3 plan hash used for preview confirmation and journaling.
    #[must_use]
    pub const fn hash(&self) -> [u8; 32] {
        self.hash
    }
}

/// A fail-closed deterministic planning error that never embeds native paths.
#[derive(Debug, Error)]
pub enum PlanError {
    /// No entries were selected.
    #[error("rename batch is empty")]
    EmptyBatch,
    /// The requested cap is zero or above the global hard cap.
    #[error("rename batch limit is invalid")]
    InvalidBatchLimit,
    /// The snapshot exceeds the requested entry cap.
    #[error("rename batch exceeds its entry limit")]
    BatchTooLarge,
    /// Adding the stable index would overflow the sequence range.
    #[error("rename sequence range overflows")]
    SequenceOverflow,
    /// Two entries identify the same persistent location.
    #[error("rename snapshot contains a duplicate location")]
    DuplicateLocation,
    /// An asset or location does not have a durable non-nil identity.
    #[error("rename snapshot contains an invalid persistent identity")]
    InvalidPersistentIdentity,
    /// Two entries identify the same exact source path.
    #[error("rename snapshot contains a duplicate source path")]
    DuplicateSource,
    /// A selected source is absent from the complete occupancy snapshot.
    #[error("rename source is absent from the occupancy snapshot")]
    MissingSource,
    /// A source key is not a current-platform absolute file path.
    #[error("rename source path is invalid")]
    InvalidSourcePath,
    /// The native file identifier and path were produced by different platforms.
    #[error("rename source identity platform is inconsistent")]
    InconsistentIdentityPlatform,
    /// Rendering did not produce exactly one native leaf component.
    #[error("rendered rename target is not one native leaf component")]
    InvalidTargetName,
    /// An exact inverse target is not a current-platform absolute sibling path.
    #[error("rename inverse target path is invalid")]
    InvalidUndoTarget,
    /// Two entries produce the same exact destination.
    #[error("rename plan contains duplicate exact destinations")]
    DuplicateTarget,
    /// A destination is occupied by an entry outside this rename set.
    #[error("rename destination is already occupied")]
    OccupiedTarget,
    /// Template variable resolution failed.
    #[error(transparent)]
    Render(#[from] RenderError),
}

/// Builds a stable, bounded, exact-path no-clobber rename plan without I/O.
///
/// Candidates are sorted by `stable_order`, exact source key and `location_id`.
/// Sequence numbers are then assigned and template values rendered. A target may
/// be occupied only when it is itself a selected source, which preserves swaps
/// and longer cycles for R05's staging analysis.
///
/// # Errors
///
/// Returns [`PlanError`] for invalid limits, duplicate identities, incomplete
/// occupancy, malformed native paths, rendering failures, duplicate targets,
/// external occupancy or sequence overflow.
pub fn plan_renames(
    template: &RenameTemplate,
    mut snapshot: RenameSnapshot,
    options: PlanOptions,
) -> Result<RenamePlan, PlanError> {
    validate_batch_limits(snapshot.candidates.len(), options.max_entries)?;
    snapshot.candidates.sort_by(|left, right| {
        left.stable_order
            .cmp(&right.stable_order)
            .then_with(|| left.source_path.cmp(&right.source_path))
            .then_with(|| left.location_id.cmp(&right.location_id))
    });
    validate_snapshot_identity(&snapshot)?;

    let selected_sources = snapshot
        .candidates
        .iter()
        .map(|candidate| candidate.source_path.clone())
        .collect::<BTreeSet<_>>();
    let mut targets = BTreeSet::new();
    let mut entries = Vec::with_capacity(snapshot.candidates.len());

    for (index, mut candidate) in snapshot.candidates.into_iter().enumerate() {
        let offset = u64::try_from(index).map_err(|_| PlanError::SequenceOverflow)?;
        let sequence = options
            .sequence_start
            .checked_add(offset)
            .ok_or(PlanError::SequenceOverflow)?;
        candidate.values.sequence = sequence;
        let rendered = render_template(template, &candidate.values, options.missing_value_policy)?;
        let (target_name, target_path) = build_target_keys(&candidate.source_path, &rendered)?;
        if !targets.insert(target_path.clone()) {
            return Err(PlanError::DuplicateTarget);
        }
        if target_path != candidate.source_path
            && snapshot.occupied_paths.contains(&target_path)
            && !selected_sources.contains(&target_path)
        {
            return Err(PlanError::OccupiedTarget);
        }
        let action = if target_path == candidate.source_path {
            PlanAction::Unchanged
        } else {
            PlanAction::Rename
        };
        entries.push(RenamePlanEntry {
            asset_id: candidate.asset_id,
            location_id: candidate.location_id,
            sequence,
            source_path: candidate.source_path,
            target_path,
            target_name,
            fingerprint: candidate.fingerprint,
            action,
        });
    }
    let entries = entries.into_boxed_slice();
    let hash = hash_plan(&entries);
    Ok(RenamePlan { entries, hash })
}

/// Builds the exact inverse plan for a previously completed operation without filesystem I/O.
///
/// Candidates are sorted by their durable journal order, exact source key and location UUID. The
/// result deliberately goes through the ordinary collision preflight and forward executor: Undo
/// is a new no-clobber operation, never a rewind of catalogue state.
///
/// # Errors
///
/// Returns [`PlanError`] when the batch is empty or oversized, identities or exact paths collide,
/// a source fingerprint belongs to another platform, or a former source is not an absolute sibling
/// of the current source.
pub fn plan_undo_rename(
    mut candidates: Vec<UndoRenameCandidate>,
    max_entries: usize,
) -> Result<RenamePlan, PlanError> {
    validate_batch_limits(candidates.len(), max_entries)?;
    candidates.sort_by(|left, right| {
        left.stable_order
            .cmp(&right.stable_order)
            .then_with(|| left.source_path.cmp(&right.source_path))
            .then_with(|| left.location_id.cmp(&right.location_id))
    });

    let mut locations = HashSet::with_capacity(candidates.len());
    let mut sources = BTreeSet::new();
    let mut targets = BTreeSet::new();
    let mut entries = Vec::with_capacity(candidates.len());
    for (index, candidate) in candidates.into_iter().enumerate() {
        if candidate.asset_id.is_nil() || candidate.location_id.is_nil() {
            return Err(PlanError::InvalidPersistentIdentity);
        }
        if !locations.insert(candidate.location_id) {
            return Err(PlanError::DuplicateLocation);
        }
        validate_source_identity(&candidate.source_path, &candidate.fingerprint)?;
        if !sources.insert(candidate.source_path.clone()) {
            return Err(PlanError::DuplicateSource);
        }
        let target_name = inverse_target_name(&candidate.source_path, &candidate.target_path)?;
        if !targets.insert(candidate.target_path.clone()) {
            return Err(PlanError::DuplicateTarget);
        }
        let sequence = u64::try_from(index)
            .ok()
            .and_then(|value| value.checked_add(1))
            .ok_or(PlanError::SequenceOverflow)?;
        entries.push(RenamePlanEntry {
            asset_id: candidate.asset_id,
            location_id: candidate.location_id,
            sequence,
            source_path: candidate.source_path,
            target_path: candidate.target_path,
            target_name,
            fingerprint: candidate.fingerprint,
            action: PlanAction::Rename,
        });
    }
    let entries = entries.into_boxed_slice();
    let hash = hash_plan(&entries);
    Ok(RenamePlan { entries, hash })
}

const fn validate_batch_limits(count: usize, maximum: usize) -> Result<(), PlanError> {
    if count == 0 {
        return Err(PlanError::EmptyBatch);
    }
    if maximum == 0 || maximum > MAX_RENAME_BATCH_ENTRIES {
        return Err(PlanError::InvalidBatchLimit);
    }
    if count > maximum {
        return Err(PlanError::BatchTooLarge);
    }
    Ok(())
}

fn validate_snapshot_identity(snapshot: &RenameSnapshot) -> Result<(), PlanError> {
    let mut locations = HashSet::with_capacity(snapshot.candidates.len());
    let mut sources = BTreeSet::new();
    for candidate in &snapshot.candidates {
        if !locations.insert(candidate.location_id) {
            return Err(PlanError::DuplicateLocation);
        }
        validate_source_identity(&candidate.source_path, &candidate.fingerprint)?;
        if !sources.insert(candidate.source_path.clone()) {
            return Err(PlanError::DuplicateSource);
        }
        if !snapshot.occupied_paths.contains(&candidate.source_path) {
            return Err(PlanError::MissingSource);
        }
    }
    Ok(())
}

fn validate_source_identity(
    source_path: &NativePathKey,
    fingerprint: &RenameFingerprint,
) -> Result<(), PlanError> {
    if source_path.kind() != NativePathKind::Absolute {
        return Err(PlanError::InvalidSourcePath);
    }
    let platform_matches = matches!(
        (source_path.platform(), fingerprint.file_id.platform()),
        (NativePathPlatform::Unix, NativeFileIdPlatform::Unix)
            | (NativePathPlatform::Windows, NativeFileIdPlatform::Windows)
    );
    if !platform_matches {
        return Err(PlanError::InconsistentIdentityPlatform);
    }
    Ok(())
}

fn inverse_target_name(
    source_key: &NativePathKey,
    target_key: &NativePathKey,
) -> Result<NativePathKey, PlanError> {
    if target_key.kind() != NativePathKind::Absolute
        || target_key.platform() != source_key.platform()
        || target_key == source_key
    {
        return Err(PlanError::InvalidUndoTarget);
    }
    let source = source_key
        .to_path_buf()
        .map_err(|_| PlanError::InvalidSourcePath)?;
    let target = target_key
        .to_path_buf()
        .map_err(|_| PlanError::InvalidUndoTarget)?;
    if source.parent().is_none() || source.parent() != target.parent() {
        return Err(PlanError::InvalidUndoTarget);
    }
    let leaf = target.file_name().ok_or(PlanError::InvalidUndoTarget)?;
    NativePathKey::from_relative_path(Path::new(leaf)).map_err(|_| PlanError::InvalidUndoTarget)
}

fn build_target_keys(
    source_key: &NativePathKey,
    target_name: &OsString,
) -> Result<(NativePathKey, NativePathKey), PlanError> {
    let target_name_path = Path::new(target_name);
    let mut components = target_name_path.components();
    if !matches!(components.next(), Some(Component::Normal(_))) || components.next().is_some() {
        return Err(PlanError::InvalidTargetName);
    }
    let target_name_key =
        NativePathKey::from_relative_path(target_name_path).map_err(|_| PlanError::InvalidTargetName)?;
    let source_path = source_key
        .to_path_buf()
        .map_err(|_| PlanError::InvalidSourcePath)?;
    let parent = source_path.parent().ok_or(PlanError::InvalidSourcePath)?;
    let target_path = NativePathKey::from_absolute_path(&parent.join(target_name))
        .map_err(|_| PlanError::InvalidTargetName)?;
    Ok((target_name_key, target_path))
}

fn hash_plan(entries: &[RenamePlanEntry]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(PLAN_HASH_DOMAIN);
    hash_length(&mut hasher, entries.len());
    for entry in entries {
        hasher.update(entry.asset_id.as_bytes());
        hasher.update(entry.location_id.as_bytes());
        hasher.update(&entry.sequence.to_le_bytes());
        hash_bytes(&mut hasher, entry.source_path.as_blob());
        hash_bytes(&mut hasher, entry.target_path.as_blob());
        hash_bytes(&mut hasher, entry.target_name.as_blob());
        hash_bytes(&mut hasher, entry.fingerprint.file_id.as_blob());
        hasher.update(&entry.fingerprint.byte_size.to_le_bytes());
        hasher.update(&entry.fingerprint.modified_at.seconds.to_le_bytes());
        hasher.update(&entry.fingerprint.modified_at.nanoseconds.to_le_bytes());
        hasher.update(&[entry.action as u8]);
    }
    *hasher.finalize().as_bytes()
}

fn hash_bytes(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hash_length(hasher, bytes.len());
    hasher.update(bytes);
}

fn hash_length(hasher: &mut blake3::Hasher, length: usize) {
    hasher.update(&u64::try_from(length).unwrap_or(u64::MAX).to_le_bytes());
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, ffi::OsString, path::PathBuf};

    use atlas_native_file_id::{NativeFileIdKeyError, NativeFileIdParts};

    use super::*;
    use crate::{PixelDimensions, VariableMap, parse_template};

    fn absolute_path(name: &str) -> PathBuf {
        #[cfg(unix)]
        {
            PathBuf::from("/library").join(name)
        }
        #[cfg(windows)]
        {
            PathBuf::from(r"C:\library").join(name)
        }
    }

    fn file_id(value: u64) -> Result<NativeFileIdKey, NativeFileIdKeyError> {
        #[cfg(unix)]
        {
            NativeFileIdKey::from_parts(NativeFileIdParts::Unix {
                device: 7,
                inode: value,
            })
        }
        #[cfg(windows)]
        {
            let mut identity = [0_u8; 16];
            identity[..8].copy_from_slice(&value.to_le_bytes());
            NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
                volume_serial: 7,
                file_id: identity,
            })
        }
    }

    fn values(name: &str) -> RenameValues {
        RenameValues {
            original_stem: OsString::from(name),
            extension: Some(OsString::from("png")),
            folder: Some(OsString::from("library")),
            sequence: 999,
            date: None,
            dimensions: PixelDimensions::new(100, 80),
            exif: VariableMap::new(),
            metadata: VariableMap::new(),
        }
    }

    fn candidate(
        name: &str,
        target_stem: &str,
        order: u64,
        identity: u64,
    ) -> Result<RenameCandidate, Box<dyn std::error::Error>> {
        let source = NativePathKey::from_absolute_path(&absolute_path(name))?;
        Ok(RenameCandidate::new(
            Uuid::from_u128(u128::from(identity) + 100),
            Uuid::from_u128(u128::from(identity) + 200),
            source,
            RenameFingerprint::new(
                file_id(identity)?,
                100,
                NativeTimestamp::new(1_700_000_000, 123).ok_or("invalid fixture timestamp")?,
            ),
            order,
            values(target_stem),
        ))
    }

    fn snapshot(candidates: Vec<RenameCandidate>, extra: &[&str]) -> RenameSnapshot {
        let mut occupied = candidates
            .iter()
            .map(|candidate| candidate.source_path.clone())
            .collect::<BTreeSet<_>>();
        for path in extra {
            if let Ok(key) = NativePathKey::from_absolute_path(&absolute_path(path)) {
                occupied.insert(key);
            }
        }
        RenameSnapshot::new(candidates, occupied)
    }

    #[test]
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "the fixture intentionally exercises rename variable syntax"
    )]
    fn stable_sort_assigns_sequences_and_hashes_same_plan() -> Result<(), Box<dyn std::error::Error>> {
        let template = parse_template("{name}-{seq:000}.{ext}")?;
        let left = candidate("b.png", "bravo", 20, 2)?;
        let right = candidate("a.png", "alpha", 10, 1)?;
        let plan_a = plan_renames(
            &template,
            snapshot(vec![left, right], &[]),
            PlanOptions::default(),
        )?;
        let left = candidate("b.png", "bravo", 20, 2)?;
        let right = candidate("a.png", "alpha", 10, 1)?;
        let plan_b = plan_renames(
            &template,
            snapshot(vec![right, left], &[]),
            PlanOptions::default(),
        )?;
        assert_eq!(plan_a.hash(), plan_b.hash());
        assert_eq!(plan_a.entries()[0].sequence(), 1);
        assert_eq!(plan_a.entries()[1].sequence(), 2);
        assert_eq!(
            plan_a.entries()[0].target_path().to_path_buf()?.file_name(),
            Some(std::ffi::OsStr::new("alpha-001.png"))
        );
        assert!(
            plan_a
                .entries()
                .iter()
                .all(|entry| entry.action() == PlanAction::Rename)
        );
        Ok(())
    }

    #[test]
    fn exact_noop_is_retained_in_the_confirmation_hash() -> Result<(), Box<dyn std::error::Error>> {
        let plan = plan_renames(
            &parse_template("same.png")?,
            snapshot(vec![candidate("same.png", "ignored", 0, 1)?], &[]),
            PlanOptions::default(),
        )?;
        assert_eq!(plan.entries()[0].action(), PlanAction::Unchanged);
        assert_ne!(plan.hash(), [0; 32]);
        Ok(())
    }

    #[test]
    fn blocks_duplicate_and_externally_occupied_targets() -> Result<(), Box<dyn std::error::Error>> {
        let duplicate = plan_renames(
            &parse_template("same.png")?,
            snapshot(
                vec![
                    candidate("a.png", "unused", 1, 1)?,
                    candidate("b.png", "unused", 2, 2)?,
                ],
                &[],
            ),
            PlanOptions::default(),
        );
        assert!(matches!(duplicate, Err(PlanError::DuplicateTarget)));

        let occupied = plan_renames(
            &parse_template("taken.png")?,
            snapshot(vec![candidate("a.png", "unused", 1, 1)?], &["taken.png"]),
            PlanOptions::default(),
        );
        assert!(matches!(occupied, Err(PlanError::OccupiedTarget)));
        Ok(())
    }

    #[test]
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "the fixture intentionally exercises rename variable syntax"
    )]
    fn permits_exact_swap_for_future_staging_analysis() -> Result<(), Box<dyn std::error::Error>> {
        let mut left = candidate("a.png", "b", 1, 1)?;
        left.values.extension = Some(OsString::from("png"));
        let mut right = candidate("b.png", "a", 2, 2)?;
        right.values.extension = Some(OsString::from("png"));
        let plan = plan_renames(
            &parse_template("{name}.{ext}")?,
            snapshot(vec![left, right], &[]),
            PlanOptions::default(),
        )?;
        assert_eq!(plan.entries().len(), 2);
        assert!(
            plan.entries()
                .iter()
                .all(|entry| entry.action() == PlanAction::Rename)
        );
        Ok(())
    }

    #[test]
    fn inverse_plan_is_stable_and_reverses_an_exact_swap() -> Result<(), Box<dyn std::error::Error>> {
        let left_source = NativePathKey::from_absolute_path(&absolute_path("b.png"))?;
        let left_target = NativePathKey::from_absolute_path(&absolute_path("a.png"))?;
        let right_source = NativePathKey::from_absolute_path(&absolute_path("a.png"))?;
        let right_target = NativePathKey::from_absolute_path(&absolute_path("b.png"))?;
        let left = UndoRenameCandidate::new(
            Uuid::from_u128(101),
            Uuid::from_u128(201),
            left_source,
            left_target,
            RenameFingerprint::new(
                file_id(1)?,
                100,
                NativeTimestamp::new(1_700_000_000, 123).ok_or("invalid timestamp")?,
            ),
            0,
        );
        let right = UndoRenameCandidate::new(
            Uuid::from_u128(102),
            Uuid::from_u128(202),
            right_source,
            right_target,
            RenameFingerprint::new(
                file_id(2)?,
                200,
                NativeTimestamp::new(1_700_000_001, 456).ok_or("invalid timestamp")?,
            ),
            1,
        );
        let plan = plan_undo_rename(vec![left, right], MAX_RENAME_BATCH_ENTRIES)?;

        assert_eq!(plan.entries().len(), 2);
        assert_eq!(plan.entries()[0].sequence(), 1);
        assert_eq!(plan.entries()[1].sequence(), 2);
        assert_eq!(
            plan.entries()[0].source_path().to_path_buf()?,
            absolute_path("b.png")
        );
        assert_eq!(
            plan.entries()[0].target_path().to_path_buf()?,
            absolute_path("a.png")
        );
        assert!(
            plan.entries()
                .iter()
                .all(|entry| entry.action() == PlanAction::Rename)
        );
        assert_ne!(plan.hash(), [0; 32]);
        Ok(())
    }

    #[test]
    fn inverse_plan_rejects_non_sibling_and_duplicate_targets() -> Result<(), Box<dyn std::error::Error>> {
        let fingerprint = RenameFingerprint::new(
            file_id(1)?,
            100,
            NativeTimestamp::new(1_700_000_000, 0).ok_or("invalid timestamp")?,
        );
        let nested_target = NativePathKey::from_absolute_path(&absolute_path("nested/a.png"))?;
        let non_sibling = plan_undo_rename(
            vec![UndoRenameCandidate::new(
                Uuid::from_u128(101),
                Uuid::from_u128(201),
                NativePathKey::from_absolute_path(&absolute_path("b.png"))?,
                nested_target,
                fingerprint.clone(),
                0,
            )],
            MAX_RENAME_BATCH_ENTRIES,
        );
        assert!(matches!(non_sibling, Err(PlanError::InvalidUndoTarget)));

        let duplicate_target = NativePathKey::from_absolute_path(&absolute_path("old.png"))?;
        let duplicate = plan_undo_rename(
            vec![
                UndoRenameCandidate::new(
                    Uuid::from_u128(101),
                    Uuid::from_u128(201),
                    NativePathKey::from_absolute_path(&absolute_path("first.png"))?,
                    duplicate_target.clone(),
                    fingerprint,
                    0,
                ),
                UndoRenameCandidate::new(
                    Uuid::from_u128(102),
                    Uuid::from_u128(202),
                    NativePathKey::from_absolute_path(&absolute_path("second.png"))?,
                    duplicate_target,
                    RenameFingerprint::new(
                        file_id(2)?,
                        200,
                        NativeTimestamp::new(1_700_000_001, 0).ok_or("invalid timestamp")?,
                    ),
                    1,
                ),
            ],
            MAX_RENAME_BATCH_ENTRIES,
        );
        assert!(matches!(duplicate, Err(PlanError::DuplicateTarget)));
        Ok(())
    }

    #[test]
    fn enforces_snapshot_and_batch_invariants() -> Result<(), Box<dyn std::error::Error>> {
        let template = parse_template("target.png")?;
        let selected = candidate("a.png", "unused", 1, 1)?;
        let missing = plan_renames(
            &template,
            RenameSnapshot::new(vec![selected], BTreeSet::new()),
            PlanOptions::default(),
        );
        assert!(matches!(missing, Err(PlanError::MissingSource)));

        let too_many = plan_renames(
            &template,
            snapshot(
                vec![
                    candidate("a.png", "unused", 1, 1)?,
                    candidate("b.png", "unused", 2, 2)?,
                ],
                &[],
            ),
            PlanOptions {
                max_entries: 1,
                ..PlanOptions::default()
            },
        );
        assert!(matches!(too_many, Err(PlanError::BatchTooLarge)));
        assert!(matches!(
            plan_renames(
                &template,
                RenameSnapshot::new(Vec::new(), BTreeSet::new()),
                PlanOptions::default()
            ),
            Err(PlanError::EmptyBatch)
        ));
        Ok(())
    }

    #[test]
    fn plan_errors_do_not_echo_paths_or_values() -> Result<(), Box<dyn std::error::Error>> {
        let error = plan_renames(
            &parse_template("private-target.png")?,
            snapshot(
                vec![candidate("private-source.png", "secret", 1, 1)?],
                &["private-target.png"],
            ),
            PlanOptions::default(),
        )
        .err()
        .ok_or("expected occupied target")?;
        let rendered = error.to_string();
        assert!(!rendered.contains("private"));
        assert!(!rendered.contains("secret"));
        Ok(())
    }

    #[test]
    fn hash_covers_fingerprint_and_sequence_overflow_fails() -> Result<(), Box<dyn std::error::Error>> {
        let template = parse_template("target.png")?;
        let plan = plan_renames(
            &template,
            snapshot(vec![candidate("a.png", "unused", 1, 1)?], &[]),
            PlanOptions::default(),
        )?;
        let mut changed = candidate("a.png", "unused", 1, 1)?;
        changed.fingerprint.byte_size += 1;
        let changed_plan = plan_renames(&template, snapshot(vec![changed], &[]), PlanOptions::default())?;
        assert_ne!(plan.hash(), changed_plan.hash());

        let overflow = plan_renames(
            &template,
            snapshot(
                vec![
                    candidate("a.png", "unused", 1, 1)?,
                    candidate("b.png", "unused", 2, 2)?,
                ],
                &[],
            ),
            PlanOptions {
                sequence_start: u64::MAX,
                ..PlanOptions::default()
            },
        );
        assert!(matches!(overflow, Err(PlanError::SequenceOverflow)));
        Ok(())
    }

    #[test]
    fn rejects_directory_targets_and_duplicate_snapshot_identities() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory_target = plan_renames(
            &parse_template("nested/target.png")?,
            snapshot(vec![candidate("a.png", "unused", 1, 1)?], &[]),
            PlanOptions::default(),
        );
        assert!(matches!(directory_target, Err(PlanError::InvalidTargetName)));

        let left = candidate("a.png", "unused", 1, 1)?;
        let mut right = candidate("b.png", "unused", 2, 2)?;
        right.location_id = left.location_id;
        let duplicate_location = plan_renames(
            &parse_template("target.png")?,
            snapshot(vec![left, right], &[]),
            PlanOptions::default(),
        );
        assert!(matches!(duplicate_location, Err(PlanError::DuplicateLocation)));
        Ok(())
    }
}
