//! Native, fail-closed preflight for recoverable batch renames.
//!
//! This crate owns filesystem I/O that must not enter `atlas-rename-core`. It observes exact
//! directory entries, validates regular-file identity through non-following handles, classifies
//! occupied and case-equivalent targets through the filesystem itself, and allocates private
//! sibling staging candidates. It does not mutate a user file; publication belongs to the later
//! native executor.

#![deny(missing_docs)]

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_native_file_id::{NativeFileIdKey, NativeFileIdProbe, NativeFileIdProbeError, probe_file};
use atlas_native_path_key::{NativePathKey, NativePathKeyError};
use atlas_rename_core::{
    CollisionAnalysis, CollisionClass, CollisionError, CollisionObservation, CollisionSnapshot,
    NativeNameError, NativeTimestamp, PlanAction, PreparedRenameEntry, PreparedRenameOperation,
    RenameFingerprint, RenameJournalError, RenamePlan, StagingNonce, TransitionKind, analyze_collisions,
    staging_leaf_name, validate_native_leaf,
};
use thiserror::Error;
use uuid::Uuid;

const COLLISION_CLASS_DOMAIN: &[u8] = b"infinite-viewer/native-rename-class/v1\0";
const MAX_STAGING_ATTEMPTS: usize = 64;

#[cfg(windows)]
const WINDOWS_RENAME_OPEN_FLAGS: u32 = windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT
    | windows_sys::Win32::Storage::FileSystem::FILE_FLAG_WRITE_THROUGH;

/// Maximum number of siblings inspected in one rename source directory.
pub const MAX_PREFLIGHT_DIRECTORY_ENTRIES: usize = 100_000;

/// A complete native preflight bound to one immutable rename plan.
///
/// Exact paths and staging capabilities intentionally remain non-serializable and non-printable.
pub struct NativeRenamePreflight {
    plan_hash: [u8; 32],
    analysis: CollisionAnalysis,
    staging_paths: BTreeMap<Uuid, NativePathKey>,
}

impl NativeRenamePreflight {
    /// Returns the deterministic collision-analysis hash used by confirmation and journaling.
    #[must_use]
    pub const fn analysis_hash(&self) -> [u8; 32] {
        self.analysis.hash()
    }

    /// Returns the confirmed transition analysis without exposing native path capabilities.
    #[must_use]
    pub const fn analysis(&self) -> &CollisionAnalysis {
        &self.analysis
    }

    /// Consumes this preflight and constructs the only journal operation accepted by the native
    /// executor path.
    ///
    /// # Errors
    ///
    /// Returns an error if `plan` differs from the preflighted plan, analysis/staging evidence is
    /// incomplete, or the resulting durable operation violates a journal invariant.
    pub fn prepare_operation(
        self,
        operation_id: Uuid,
        root_id: Uuid,
        created_at_ms: i64,
        plan: &RenamePlan,
    ) -> Result<PreparedRenameOperation, NativeRenamePreflightError> {
        if plan.hash() != self.plan_hash {
            return Err(NativeRenamePreflightError::PlanChanged);
        }
        let mut transition_by_location = self
            .analysis
            .transitions()
            .iter()
            .map(|transition| (transition.location_id(), *transition))
            .collect::<BTreeMap<_, _>>();
        let renamed_locations = plan
            .entries()
            .iter()
            .filter(|entry| entry.action() == PlanAction::Rename)
            .map(atlas_rename_core::RenamePlanEntry::location_id)
            .collect::<BTreeSet<_>>();
        if renamed_locations.is_empty() {
            return Err(NativeRenamePreflightError::NoMutations);
        }

        let mut cycle_ordinals = BTreeMap::new();
        let mut complete_publish_order = Vec::with_capacity(renamed_locations.len());
        for cycle in self.analysis.cycles() {
            for (ordinal, location_id) in cycle.location_ids().iter().copied().enumerate() {
                if renamed_locations.contains(&location_id) {
                    if cycle_ordinals.insert(location_id, ordinal).is_some() {
                        return Err(NativeRenamePreflightError::InconsistentAnalysis);
                    }
                    complete_publish_order.push(location_id);
                }
            }
        }
        complete_publish_order.extend(
            self.analysis
                .publish_order()
                .iter()
                .copied()
                .filter(|location_id| renamed_locations.contains(location_id)),
        );
        let publish_positions = complete_publish_order
            .into_iter()
            .enumerate()
            .map(|(position, location_id)| (location_id, position))
            .collect::<BTreeMap<_, _>>();
        if publish_positions.len() != renamed_locations.len()
            || publish_positions.keys().copied().collect::<BTreeSet<_>>() != renamed_locations
            || self.staging_paths.keys().copied().collect::<BTreeSet<_>>() != renamed_locations
        {
            return Err(NativeRenamePreflightError::InconsistentAnalysis);
        }

        let mut staging_paths = self.staging_paths;
        let mut entries = Vec::with_capacity(renamed_locations.len());
        for plan_entry in plan
            .entries()
            .iter()
            .filter(|entry| entry.action() == PlanAction::Rename)
        {
            let location_id = plan_entry.location_id();
            let transition = transition_by_location
                .remove(&location_id)
                .ok_or(NativeRenamePreflightError::InconsistentAnalysis)?;
            if transition.kind() == TransitionKind::Unchanged {
                return Err(NativeRenamePreflightError::InconsistentAnalysis);
            }
            entries.push(PreparedRenameEntry::new(
                plan_entry.asset_id(),
                location_id,
                plan_entry.source_path().clone(),
                plan_entry.target_path().clone(),
                staging_paths
                    .remove(&location_id)
                    .ok_or(NativeRenamePreflightError::InconsistentAnalysis)?,
                plan_entry.fingerprint().clone(),
                transition.kind(),
                transition.depends_on(),
                cycle_ordinals.get(&location_id).copied(),
                publish_positions
                    .get(&location_id)
                    .copied()
                    .ok_or(NativeRenamePreflightError::InconsistentAnalysis)?,
            ));
        }
        PreparedRenameOperation::new(
            operation_id,
            root_id,
            plan.hash(),
            self.analysis.hash(),
            created_at_ms,
            entries,
        )
        .map_err(NativeRenamePreflightError::Journal)
    }
}

/// Fail-closed native preflight failure that never embeds a native path or filename.
#[derive(Debug, Error)]
pub enum NativeRenamePreflightError {
    /// A current-platform native path could not be decoded or constructed.
    #[error("native rename path evidence is invalid")]
    Path(#[source] NativePathKeyError),
    /// A real filesystem operation failed.
    #[error("native rename preflight I/O failed")]
    Io(#[source] io::Error),
    /// A file identity query failed or returned malformed fields.
    #[error("native rename file identity observation failed")]
    FileIdentity(#[source] NativeFileIdProbeError),
    /// The filesystem exposes no stable file identifier required by rename 0.1.
    #[error("native rename requires filesystem file identifiers")]
    FileIdentityUnavailable,
    /// A source or destination is not a regular file leaf under the supported contract.
    #[error("native rename encountered an unsupported filesystem entry")]
    UnsupportedEntryType,
    /// The exact source name disappeared from its enumerated parent.
    #[error("native rename source is missing from its exact directory snapshot")]
    SourceMissing,
    /// Source identity, size, or modification time changed after planning.
    #[error("native rename source changed after planning")]
    SourceChanged,
    /// Source and target are not sibling entries.
    #[error("native rename source and target do not share one parent")]
    DifferentParent,
    /// A directory exceeded the bounded preflight cap.
    #[error("native rename directory exceeds the preflight entry limit")]
    DirectoryTooLarge,
    /// Directory contents changed or could not be correlated during inspection.
    #[error("native rename directory changed during preflight")]
    DirectoryChanged,
    /// Several exact directory entries share the identity resolved by an inexact lookup.
    #[error("native rename target lookup is ambiguous")]
    AmbiguousTargetLookup,
    /// The real filesystem component limit could not be obtained.
    #[error("native rename filesystem component limit is unavailable")]
    ComponentLimitUnavailable,
    /// The active directory's native name-comparison policy could not be obtained or applied.
    #[error("native rename filesystem name semantics are unavailable")]
    NameSemanticsUnavailable,
    /// A rendered or private staging leaf is invalid on this directory.
    #[error("native rename leaf name is invalid")]
    NativeName(#[source] NativeNameError),
    /// Native collision analysis rejected occupancy or dependency evidence.
    #[error("native rename collision analysis failed")]
    Collision(#[source] CollisionError),
    /// No file would change in this plan.
    #[error("native rename plan contains no filesystem mutation")]
    NoMutations,
    /// Private staging names could not be allocated within the bounded retry count.
    #[error("native rename private staging allocation was exhausted")]
    StagingExhausted,
    /// The plan supplied for journal preparation differs from the preflighted plan.
    #[error("native rename confirmed plan changed before journaling")]
    PlanChanged,
    /// Analysis or staging evidence is internally incomplete.
    #[error("native rename analysis evidence is inconsistent")]
    InconsistentAnalysis,
    /// The durable operation violates a journal invariant.
    #[error("native rename journal preparation failed")]
    Journal(#[source] RenameJournalError),
    /// A filesystem timestamp cannot be represented by the journal contract.
    #[error("native rename filesystem timestamp is outside the supported range")]
    TimestampOutOfRange,
}

/// Fail-closed failure from one native, no-replace rename mutation.
///
/// The error deliberately carries no path or filename. A caller may persist a stable failure code,
/// but must keep the native path capabilities inside the Rust recovery boundary.
#[derive(Debug, Error)]
pub enum NativeRenameMutationError {
    /// A current-platform native path could not be decoded.
    #[error("native rename path evidence is invalid")]
    Path(#[source] NativePathKeyError),
    /// A real filesystem operation failed.
    #[error("native rename mutation I/O failed")]
    Io(#[source] io::Error),
    /// A file identity query failed or returned malformed fields.
    #[error("native rename file identity observation failed")]
    FileIdentity(#[source] NativeFileIdProbeError),
    /// The filesystem exposes no stable file identifier required by rename 0.1.
    #[error("native rename requires filesystem file identifiers")]
    FileIdentityUnavailable,
    /// A source or destination is not a supported regular-file leaf.
    #[error("native rename encountered an unsupported filesystem entry")]
    UnsupportedEntryType,
    /// Source and destination are not sibling entries.
    #[error("native rename source and destination do not share one parent")]
    DifferentParent,
    /// Source identity, size, or modification time changed after journaling.
    #[error("native rename source changed after journaling")]
    SourceChanged,
    /// The exclusive native rename found an occupied destination.
    #[error("native rename destination is occupied")]
    DestinationOccupied,
    /// The published destination does not contain the source identity after the syscall.
    #[error("native rename destination changed during publication")]
    DestinationChanged,
    /// The source and destination are not on one filesystem volume.
    #[error("native rename source and destination are on different volumes")]
    DifferentVolume,
    /// The current platform or filesystem cannot provide an exclusive rename primitive.
    #[error("native rename no-replace semantics are unsupported")]
    NoReplaceUnsupported,
    /// A filesystem timestamp cannot be represented by the journal contract.
    #[error("native rename filesystem timestamp is outside the supported range")]
    TimestampOutOfRange,
}

/// Exact recovery observation for one source, staging, or target path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenamePathState {
    /// No directory entry currently exists at the exact native path.
    Missing,
    /// The exact path names a supported regular file with the journaled fingerprint.
    Expected,
    /// The path is occupied by another identity or by an unsupported entry type.
    Conflicting,
}

impl From<NativePathKeyError> for NativeRenamePreflightError {
    fn from(error: NativePathKeyError) -> Self {
        Self::Path(error)
    }
}

impl From<io::Error> for NativeRenamePreflightError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<NativeFileIdProbeError> for NativeRenamePreflightError {
    fn from(error: NativeFileIdProbeError) -> Self {
        Self::FileIdentity(error)
    }
}

impl From<NativeNameError> for NativeRenamePreflightError {
    fn from(error: NativeNameError) -> Self {
        Self::NativeName(error)
    }
}

impl From<CollisionError> for NativeRenamePreflightError {
    fn from(error: CollisionError) -> Self {
        Self::Collision(error)
    }
}

/// Observes one regular file through a final-component non-following handle.
///
/// This helper is intended to construct the immutable [`RenamePlan`] fingerprint later consumed
/// by [`preflight_rename`].
///
/// # Errors
///
/// Returns an error for malformed/current-platform-incompatible paths, symlinks, reparse points,
/// non-regular files, unsupported file IDs, I/O failures, or unrepresentable timestamps.
pub fn fingerprint_regular_file(
    path: &NativePathKey,
) -> Result<RenameFingerprint, NativeRenamePreflightError> {
    let path = path.to_path_buf()?;
    fingerprint_regular_path(&path)
}

/// Inspects one exact native path against a durable rename fingerprint without following a final
/// symlink/reparse component.
///
/// Missing paths and contradictory occupants are returned as data so recovery can reason about all
/// three journal capabilities without parsing OS error text.
///
/// # Errors
///
/// Returns an error when the path key is invalid, access is denied, stable identity is unavailable,
/// or another I/O/timestamp failure prevents a trustworthy observation.
pub fn inspect_rename_path(
    path: &NativePathKey,
    expected: &RenameFingerprint,
) -> Result<RenamePathState, NativeRenameMutationError> {
    let path = path.to_path_buf().map_err(NativeRenameMutationError::Path)?;
    let file = match open_regular_no_follow(&path) {
        Ok(file) => file,
        Err(NativeRenamePreflightError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(RenamePathState::Missing);
        }
        #[cfg(unix)]
        Err(NativeRenamePreflightError::Io(error)) if error.raw_os_error() == Some(libc::ELOOP) => {
            return Ok(RenamePathState::Conflicting);
        }
        Err(NativeRenamePreflightError::UnsupportedEntryType) => {
            return Ok(RenamePathState::Conflicting);
        }
        Err(NativeRenamePreflightError::Io(error)) => {
            return Err(NativeRenameMutationError::Io(error));
        }
        Err(NativeRenamePreflightError::FileIdentity(error)) => {
            return Err(NativeRenameMutationError::FileIdentity(error));
        }
        Err(NativeRenamePreflightError::FileIdentityUnavailable) => {
            return Err(NativeRenameMutationError::FileIdentityUnavailable);
        }
        Err(NativeRenamePreflightError::TimestampOutOfRange) => {
            return Err(NativeRenameMutationError::TimestampOutOfRange);
        }
        Err(_) => return Err(NativeRenameMutationError::UnsupportedEntryType),
    };
    match fingerprint_open_regular_file(&file) {
        Ok(observed) if observed == *expected => Ok(RenamePathState::Expected),
        Ok(_) | Err(NativeRenameMutationError::UnsupportedEntryType) => Ok(RenamePathState::Conflicting),
        Err(error) => Err(error),
    }
}

/// Moves one journaled source to its private sibling staging name without replacing an entry.
///
/// The source is opened without following the final symlink/reparse component, fingerprinted from
/// that handle immediately before the native mutation, and checked again at the staging name after
/// the parent-directory durability fence.
///
/// # Errors
///
/// Returns an error without mutating the destination when the source fingerprint changed, the
/// staging name became occupied, the entries are not siblings/on one volume, or the platform cannot
/// provide the required exclusive primitive. An error after the native syscall is intentionally
/// recoverable from the durable journal and exact fingerprints.
pub fn stage_rename_entry(
    entry: &PreparedRenameEntry,
) -> Result<RenameFingerprint, NativeRenameMutationError> {
    move_regular_file_no_replace(
        entry.source_path(),
        entry.staging_path(),
        entry.source_fingerprint(),
    )
}

/// Publishes one staged journal entry at its final target without replacing an entry.
///
/// Publication uses the same identity and durability fences as [`stage_rename_entry`]. The returned
/// fingerprint is suitable for the atomic `Staged -> Published` journal checkpoint.
///
/// # Errors
///
/// Returns an error when the staged identity changed, the target became occupied, the native
/// no-replace primitive failed, or post-publication evidence is contradictory.
pub fn publish_rename_entry(
    entry: &PreparedRenameEntry,
) -> Result<RenameFingerprint, NativeRenameMutationError> {
    move_regular_file_no_replace(
        entry.staging_path(),
        entry.target_path(),
        entry.source_fingerprint(),
    )
}

/// Moves one already-published entry back to its private staging name without replacing an entry.
///
/// This is the first half of a safe rollback. Every published entry is re-staged before any source
/// name is restored, so chains, swaps and cycles cannot block one another at their original names.
/// The exact source fingerprint is revalidated from the open target handle immediately before the
/// move and again at the staging destination.
///
/// # Errors
///
/// Returns an error when the published target changed, the private staging name is occupied, or the
/// native no-replace/durability primitive fails. The target is never overwritten.
pub fn restage_published_rename_entry(
    entry: &PreparedRenameEntry,
) -> Result<RenameFingerprint, NativeRenameMutationError> {
    move_regular_file_no_replace(
        entry.target_path(),
        entry.staging_path(),
        entry.source_fingerprint(),
    )
}

/// Restores one staged entry to its exact original source name without replacing an entry.
///
/// Callers must first ensure that every mutated entry in the operation is held at its private
/// staging name. The native mutation then revalidates identity from the open staging handle and
/// publishes to the original source with the same exclusive and durability guarantees used by the
/// forward executor.
///
/// # Errors
///
/// Returns an error when staging evidence changed, the original source name is occupied, or the
/// native no-replace/durability primitive fails. The source is never overwritten.
pub fn restore_staged_rename_entry(
    entry: &PreparedRenameEntry,
) -> Result<RenameFingerprint, NativeRenameMutationError> {
    move_regular_file_no_replace(
        entry.staging_path(),
        entry.source_path(),
        entry.source_fingerprint(),
    )
}

/// Performs complete bounded native preflight for one deterministic plan.
///
/// The result owns private staging candidates but does not create, move, replace, or delete a user
/// filesystem entry. The later executor must create every staging destination with a native
/// no-replace primitive and revalidate source identity immediately before the move.
///
/// # Errors
///
/// Returns an error when a source changed, directory enumeration is incomplete, a target is
/// occupied/ambiguous, a native name is invalid, stable file IDs are unavailable, or private
/// staging allocation cannot find an unused sibling.
pub fn preflight_rename(plan: &RenamePlan) -> Result<NativeRenamePreflight, NativeRenamePreflightError> {
    let mut nonce_source = OsNonceSource;
    preflight_rename_with_nonce_source(plan, &mut nonce_source)
}

trait NonceSource {
    fn next_nonce_bytes(&mut self) -> [u8; 16];
}

struct OsNonceSource;

impl NonceSource for OsNonceSource {
    fn next_nonce_bytes(&mut self) -> [u8; 16] {
        *Uuid::new_v4().as_bytes()
    }
}

fn preflight_rename_with_nonce_source(
    plan: &RenamePlan,
    nonce_source: &mut impl NonceSource,
) -> Result<NativeRenamePreflight, NativeRenamePreflightError> {
    if !plan
        .entries()
        .iter()
        .any(|entry| entry.action() == PlanAction::Rename)
    {
        return Err(NativeRenamePreflightError::NoMutations);
    }

    let mut directories = BTreeMap::<NativePathKey, DirectorySnapshot>::new();
    let mut entry_parents = BTreeMap::<Uuid, NativePathKey>::new();
    for entry in plan.entries() {
        let source = entry.source_path().to_path_buf()?;
        let target = entry.target_path().to_path_buf()?;
        let source_parent = source
            .parent()
            .ok_or(NativeRenamePreflightError::DifferentParent)?;
        if target.parent() != Some(source_parent) {
            return Err(NativeRenamePreflightError::DifferentParent);
        }
        let parent_key = NativePathKey::from_absolute_path(source_parent)?;
        if !directories.contains_key(&parent_key) {
            directories.insert(
                parent_key.clone(),
                DirectorySnapshot::load(source_parent.to_path_buf())?,
            );
        }
        entry_parents.insert(entry.location_id(), parent_key);
    }

    let mut observations = BTreeMap::<NativePathKey, (CollisionClass, bool)>::new();
    let collision_classes = classify_planned_paths(plan, &entry_parents, &directories)?;
    for entry in plan.entries() {
        let parent_key = entry_parents
            .get(&entry.location_id())
            .ok_or(NativeRenamePreflightError::DirectoryChanged)?;
        let directory = directories
            .get_mut(parent_key)
            .ok_or(NativeRenamePreflightError::DirectoryChanged)?;
        directory.validate_target_leaf(entry.target_path())?;

        if !directory.entries.contains_key(entry.source_path()) {
            return Err(NativeRenamePreflightError::SourceMissing);
        }
        let source_fingerprint = fingerprint_regular_file(entry.source_path())?;
        if source_fingerprint != *entry.fingerprint() {
            return Err(NativeRenamePreflightError::SourceChanged);
        }
        insert_observation(
            &mut observations,
            entry.source_path().clone(),
            planned_collision_class(&collision_classes, entry.source_path())?,
            true,
        )?;

        if directory.entries.contains_key(entry.target_path()) {
            insert_observation(
                &mut observations,
                entry.target_path().clone(),
                planned_collision_class(&collision_classes, entry.target_path())?,
                true,
            )?;
            continue;
        }
        match directory.lookup_target(entry.target_path())? {
            TargetLookup::Vacant => insert_observation(
                &mut observations,
                entry.target_path().clone(),
                planned_collision_class(&collision_classes, entry.target_path())?,
                false,
            )?,
            TargetLookup::Resolved(owner) => {
                let class = planned_collision_class(&collision_classes, entry.target_path())?;
                insert_observation(&mut observations, owner, class, true)?;
                insert_observation(&mut observations, entry.target_path().clone(), class, false)?;
            }
            TargetLookup::OccupiedUnsupported => insert_observation(
                &mut observations,
                entry.target_path().clone(),
                planned_collision_class(&collision_classes, entry.target_path())?,
                true,
            )?,
        }
    }

    let analysis = analyze_collisions(
        plan,
        CollisionSnapshot::new(
            observations
                .into_iter()
                .map(|(path, (class, occupied))| CollisionObservation::new(path, class, occupied))
                .collect(),
        ),
    )?;
    let reserved_paths = plan
        .entries()
        .iter()
        .flat_map(|entry| [entry.source_path().clone(), entry.target_path().clone()])
        .collect::<HashSet<_>>();
    let mut staging_paths = BTreeMap::new();
    let mut allocated = HashSet::new();
    for entry in plan
        .entries()
        .iter()
        .filter(|entry| entry.action() == PlanAction::Rename)
    {
        let parent_key = entry_parents
            .get(&entry.location_id())
            .ok_or(NativeRenamePreflightError::DirectoryChanged)?;
        let directory = directories
            .get(parent_key)
            .ok_or(NativeRenamePreflightError::DirectoryChanged)?;
        let staging = directory.allocate_staging(nonce_source, &reserved_paths, &allocated)?;
        allocated.insert(staging.clone());
        staging_paths.insert(entry.location_id(), staging);
    }
    Ok(NativeRenamePreflight {
        plan_hash: plan.hash(),
        analysis,
        staging_paths,
    })
}

struct DirectorySnapshot {
    parent_path: PathBuf,
    component_limit: usize,
    name_policy: DirectoryNamePolicy,
    entries: BTreeMap<NativePathKey, PathBuf>,
    identity_owners: Option<HashMap<NativeFileIdKey, Vec<NativePathKey>>>,
}

impl DirectorySnapshot {
    fn load(parent_path: PathBuf) -> Result<Self, NativeRenamePreflightError> {
        let directory = open_directory_no_follow(&parent_path)?;
        let component_limit = query_component_limit(&directory)?;
        if component_limit == 0 {
            return Err(NativeRenamePreflightError::ComponentLimitUnavailable);
        }
        let name_policy = query_directory_name_policy(&directory)?;
        let mut entries = BTreeMap::new();
        for (index, entry) in fs::read_dir(&parent_path)?.enumerate() {
            if index >= MAX_PREFLIGHT_DIRECTORY_ENTRIES {
                return Err(NativeRenamePreflightError::DirectoryTooLarge);
            }
            let path = entry?.path();
            let key = NativePathKey::from_absolute_path(&path)?;
            if entries.insert(key, path).is_some() {
                return Err(NativeRenamePreflightError::DirectoryChanged);
            }
        }
        Ok(Self {
            parent_path,
            component_limit,
            name_policy,
            entries,
            identity_owners: None,
        })
    }

    fn classify_paths(
        &self,
        parent: &NativePathKey,
        paths: &mut Vec<NativePathKey>,
    ) -> Result<BTreeMap<NativePathKey, CollisionClass>, NativeRenamePreflightError> {
        paths.sort();
        paths.dedup();

        let mut comparison_failed = false;
        paths.sort_by(|left, right| match self.name_policy.compare_paths(left, right) {
            Ok(Ordering::Equal) => left.cmp(right),
            Ok(ordering) => ordering,
            Err(()) => {
                comparison_failed = true;
                left.cmp(right)
            }
        });
        if comparison_failed {
            return Err(NativeRenamePreflightError::NameSemanticsUnavailable);
        }

        let mut classes = BTreeMap::new();
        let mut previous = None::<(&NativePathKey, CollisionClass)>;
        for path in paths {
            let class = match previous {
                Some((previous_path, previous_class)) => {
                    match self.name_policy.compare_paths(previous_path, path) {
                        Ok(Ordering::Equal) => previous_class,
                        Ok(Ordering::Less | Ordering::Greater) => collision_class(parent, path),
                        Err(()) => return Err(NativeRenamePreflightError::NameSemanticsUnavailable),
                    }
                }
                _ => collision_class(parent, path),
            };
            classes.insert(path.clone(), class);
            previous = Some((path, class));
        }
        Ok(classes)
    }

    fn validate_target_leaf(&self, target: &NativePathKey) -> Result<(), NativeRenamePreflightError> {
        let target = target.to_path_buf()?;
        let leaf = target
            .file_name()
            .ok_or(NativeRenamePreflightError::DifferentParent)?;
        validate_native_leaf(leaf, self.component_limit)?;
        Ok(())
    }

    fn lookup_target(&mut self, target: &NativePathKey) -> Result<TargetLookup, NativeRenamePreflightError> {
        let target_path = target.to_path_buf()?;
        let metadata = match fs::symlink_metadata(&target_path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(TargetLookup::Vacant),
            Err(error) => return Err(error.into()),
        };
        if !is_supported_regular_metadata(&metadata) {
            return Ok(TargetLookup::OccupiedUnsupported);
        }
        let fingerprint = fingerprint_regular_path(&target_path)?;
        self.ensure_identity_index()?;
        let owners = self
            .identity_owners
            .as_ref()
            .and_then(|owners| owners.get(fingerprint.file_id()))
            .ok_or(NativeRenamePreflightError::DirectoryChanged)?;
        if owners.len() != 1 {
            return Err(NativeRenamePreflightError::AmbiguousTargetLookup);
        }
        Ok(TargetLookup::Resolved(owners[0].clone()))
    }

    fn ensure_identity_index(&mut self) -> Result<(), NativeRenamePreflightError> {
        if self.identity_owners.is_some() {
            return Ok(());
        }
        let mut identity_owners = HashMap::<NativeFileIdKey, Vec<NativePathKey>>::new();
        for (key, path) in &self.entries {
            let metadata = fs::symlink_metadata(path)?;
            if !is_supported_regular_metadata(&metadata) {
                continue;
            }
            let fingerprint = fingerprint_regular_path(path)?;
            identity_owners
                .entry(fingerprint.file_id().clone())
                .or_default()
                .push(key.clone());
        }
        self.identity_owners = Some(identity_owners);
        Ok(())
    }

    fn allocate_staging(
        &self,
        nonce_source: &mut impl NonceSource,
        reserved_paths: &HashSet<NativePathKey>,
        allocated_paths: &HashSet<NativePathKey>,
    ) -> Result<NativePathKey, NativeRenamePreflightError> {
        for _ in 0..MAX_STAGING_ATTEMPTS {
            let Some(nonce) = StagingNonce::new(nonce_source.next_nonce_bytes()) else {
                continue;
            };
            let leaf = staging_leaf_name(nonce);
            validate_native_leaf(&leaf, self.component_limit)?;
            let path = self.parent_path.join(leaf);
            let key = NativePathKey::from_absolute_path(&path)?;
            if reserved_paths.contains(&key)
                || allocated_paths.contains(&key)
                || self.entries.contains_key(&key)
            {
                continue;
            }
            match fs::symlink_metadata(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(key),
                Ok(_) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(NativeRenamePreflightError::StagingExhausted)
    }
}

enum TargetLookup {
    Vacant,
    Resolved(NativePathKey),
    OccupiedUnsupported,
}

#[derive(Clone, Copy)]
struct DirectoryNamePolicy {
    case_sensitive: bool,
}

impl DirectoryNamePolicy {
    fn compare_paths(self, left: &NativePathKey, right: &NativePathKey) -> Result<Ordering, ()> {
        let left = left.to_path_buf().map_err(|_| ())?;
        let right = right.to_path_buf().map_err(|_| ())?;
        let left = left.file_name().ok_or(())?;
        let right = right.file_name().ok_or(())?;
        native_name_compare(left, right, self.case_sensitive)
    }
}

fn classify_planned_paths(
    plan: &RenamePlan,
    entry_parents: &BTreeMap<Uuid, NativePathKey>,
    directories: &BTreeMap<NativePathKey, DirectorySnapshot>,
) -> Result<BTreeMap<NativePathKey, CollisionClass>, NativeRenamePreflightError> {
    let mut paths_by_parent = BTreeMap::<NativePathKey, Vec<NativePathKey>>::new();
    for entry in plan.entries() {
        let parent = entry_parents
            .get(&entry.location_id())
            .ok_or(NativeRenamePreflightError::DirectoryChanged)?;
        let paths = paths_by_parent.entry(parent.clone()).or_default();
        paths.push(entry.source_path().clone());
        paths.push(entry.target_path().clone());
    }

    let mut classes = BTreeMap::new();
    for (parent, mut paths) in paths_by_parent {
        let directory = directories
            .get(&parent)
            .ok_or(NativeRenamePreflightError::DirectoryChanged)?;
        for (path, class) in directory.classify_paths(&parent, &mut paths)? {
            if classes.insert(path, class).is_some() {
                return Err(NativeRenamePreflightError::DirectoryChanged);
            }
        }
    }
    Ok(classes)
}

fn planned_collision_class(
    classes: &BTreeMap<NativePathKey, CollisionClass>,
    path: &NativePathKey,
) -> Result<CollisionClass, NativeRenamePreflightError> {
    classes
        .get(path)
        .copied()
        .ok_or(NativeRenamePreflightError::DirectoryChanged)
}

fn insert_observation(
    observations: &mut BTreeMap<NativePathKey, (CollisionClass, bool)>,
    path: NativePathKey,
    class: CollisionClass,
    occupied: bool,
) -> Result<(), NativeRenamePreflightError> {
    match observations.get(&path) {
        Some(existing) if *existing != (class, occupied) => Err(NativeRenamePreflightError::DirectoryChanged),
        Some(_) => Ok(()),
        None => {
            observations.insert(path, (class, occupied));
            Ok(())
        }
    }
}

fn collision_class(parent: &NativePathKey, exact_path: &NativePathKey) -> CollisionClass {
    let mut hasher = blake3::Hasher::new();
    hasher.update(COLLISION_CLASS_DOMAIN);
    hash_bytes(&mut hasher, parent.as_blob());
    hash_bytes(&mut hasher, exact_path.as_blob());
    CollisionClass::new(*hasher.finalize().as_bytes())
}

fn hash_bytes(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_le_bytes());
    hasher.update(bytes);
}

fn fingerprint_regular_path(path: &Path) -> Result<RenameFingerprint, NativeRenamePreflightError> {
    let file = open_regular_no_follow(path)?;
    fingerprint_open_regular_file(&file).map_err(|error| match error {
        NativeRenameMutationError::Io(error) => NativeRenamePreflightError::Io(error),
        NativeRenameMutationError::FileIdentity(error) => NativeRenamePreflightError::FileIdentity(error),
        NativeRenameMutationError::FileIdentityUnavailable => {
            NativeRenamePreflightError::FileIdentityUnavailable
        }
        NativeRenameMutationError::UnsupportedEntryType => NativeRenamePreflightError::UnsupportedEntryType,
        NativeRenameMutationError::TimestampOutOfRange => NativeRenamePreflightError::TimestampOutOfRange,
        NativeRenameMutationError::Path(_)
        | NativeRenameMutationError::DifferentParent
        | NativeRenameMutationError::SourceChanged
        | NativeRenameMutationError::DestinationOccupied
        | NativeRenameMutationError::DestinationChanged
        | NativeRenameMutationError::DifferentVolume
        | NativeRenameMutationError::NoReplaceUnsupported => NativeRenamePreflightError::DirectoryChanged,
    })
}

fn fingerprint_open_regular_file(file: &File) -> Result<RenameFingerprint, NativeRenameMutationError> {
    let metadata = file.metadata().map_err(NativeRenameMutationError::Io)?;
    if !is_supported_regular_metadata(&metadata) {
        return Err(NativeRenameMutationError::UnsupportedEntryType);
    }
    let file_id = match probe_file(file).map_err(NativeRenameMutationError::FileIdentity)? {
        NativeFileIdProbe::Supported(file_id) => file_id,
        NativeFileIdProbe::Unsupported(_) => {
            return Err(NativeRenameMutationError::FileIdentityUnavailable);
        }
    };
    Ok(RenameFingerprint::new(
        file_id,
        metadata.len(),
        native_timestamp_for_mutation(metadata.modified().map_err(NativeRenameMutationError::Io)?)?,
    ))
}

fn move_regular_file_no_replace(
    source: &NativePathKey,
    destination: &NativePathKey,
    expected: &RenameFingerprint,
) -> Result<RenameFingerprint, NativeRenameMutationError> {
    let source_path = source.to_path_buf().map_err(NativeRenameMutationError::Path)?;
    let destination_path = destination
        .to_path_buf()
        .map_err(NativeRenameMutationError::Path)?;
    let source_parent = source_path
        .parent()
        .ok_or(NativeRenameMutationError::DifferentParent)?;
    if destination_path.parent() != Some(source_parent) {
        return Err(NativeRenameMutationError::DifferentParent);
    }
    let source_leaf = source_path
        .file_name()
        .ok_or(NativeRenameMutationError::DifferentParent)?;
    let destination_leaf = destination_path
        .file_name()
        .ok_or(NativeRenameMutationError::DifferentParent)?;

    let directory = open_directory_for_mutation(source_parent)?;
    let source_file = open_regular_for_rename_at(&directory, source_leaf, &source_path)?;
    let observed = fingerprint_open_regular_file(&source_file)?;
    if observed != *expected {
        return Err(NativeRenameMutationError::SourceChanged);
    }
    native_rename_no_replace(
        &source_file,
        &directory,
        source_leaf,
        destination_leaf,
        &destination_path,
    )?;
    sync_rename_metadata(&directory)?;

    let destination_file = open_regular_for_rename_at(&directory, destination_leaf, &destination_path)?;
    let post = fingerprint_open_regular_file(&destination_file)?;
    if post != *expected {
        return Err(NativeRenameMutationError::DestinationChanged);
    }
    Ok(post)
}

fn native_timestamp_for_mutation(time: SystemTime) -> Result<NativeTimestamp, NativeRenameMutationError> {
    native_timestamp_value(time).ok_or(NativeRenameMutationError::TimestampOutOfRange)
}

fn native_timestamp_value(time: SystemTime) -> Option<NativeTimestamp> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => {
            NativeTimestamp::new(i64::try_from(duration.as_secs()).ok()?, duration.subsec_nanos())
        }
        Err(error) => {
            let duration = error.duration();
            let seconds = i64::try_from(duration.as_secs()).ok()?;
            let nanoseconds = duration.subsec_nanos();
            let (seconds, nanoseconds) = if nanoseconds == 0 {
                (seconds.checked_neg(), 0)
            } else {
                (
                    seconds.checked_neg().and_then(|value| value.checked_sub(1)),
                    1_000_000_000 - nanoseconds,
                )
            };
            NativeTimestamp::new(seconds?, nanoseconds)
        }
    }
}

#[cfg(unix)]
fn open_regular_no_follow(path: &Path) -> Result<File, NativeRenamePreflightError> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW)
        .open(path)
        .map_err(NativeRenamePreflightError::Io)
}

#[cfg(windows)]
fn open_regular_no_follow(path: &Path) -> Result<File, NativeRenamePreflightError> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(NativeRenamePreflightError::Io)
}

#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "openat binds the non-following source leaf to the already-open parent directory; the returned owned descriptor is transferred exactly once into File"
)]
fn open_regular_for_rename_at(
    directory: &File,
    leaf: &OsStr,
    _absolute_path: &Path,
) -> Result<File, NativeRenameMutationError> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;

    let leaf = CString::new(leaf.as_bytes()).map_err(|_| NativeRenameMutationError::UnsupportedEntryType)?;
    let descriptor = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            leaf.as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if descriptor < 0 {
        return Err(NativeRenameMutationError::Io(io::Error::last_os_error()));
    }
    Ok(unsafe { File::from_raw_fd(descriptor) })
}

#[cfg(windows)]
fn open_regular_for_rename_at(
    _directory: &File,
    _leaf: &OsStr,
    absolute_path: &Path,
) -> Result<File, NativeRenameMutationError> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Foundation::GENERIC_READ;
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    OpenOptions::new()
        .access_mode(GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(WINDOWS_RENAME_OPEN_FLAGS)
        .open(absolute_path)
        .map_err(NativeRenameMutationError::Io)
}

#[cfg(unix)]
fn open_directory_no_follow(path: &Path) -> Result<File, NativeRenamePreflightError> {
    use std::os::unix::fs::OpenOptionsExt;

    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(NativeRenamePreflightError::UnsupportedEntryType);
    }
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
        .map_err(NativeRenamePreflightError::Io)
}

#[cfg(windows)]
fn open_directory_no_follow(path: &Path) -> Result<File, NativeRenamePreflightError> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(NativeRenamePreflightError::UnsupportedEntryType);
    }
    OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(NativeRenamePreflightError::Io)
}

#[cfg(unix)]
fn open_directory_for_mutation(path: &Path) -> Result<File, NativeRenameMutationError> {
    use std::os::unix::fs::OpenOptionsExt;

    let metadata = fs::symlink_metadata(path).map_err(NativeRenameMutationError::Io)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(NativeRenameMutationError::UnsupportedEntryType);
    }
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
        .map_err(NativeRenameMutationError::Io)
}

#[cfg(windows)]
fn open_directory_for_mutation(path: &Path) -> Result<File, NativeRenameMutationError> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE,
    };

    let metadata = fs::symlink_metadata(path).map_err(NativeRenameMutationError::Io)?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(NativeRenameMutationError::UnsupportedEntryType);
    }
    OpenOptions::new()
        .access_mode(FILE_TRAVERSE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(NativeRenameMutationError::Io)
}

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "renameatx_np only reads two NUL-terminated sibling leaf names and two live directory descriptors; RENAME_EXCL supplies the required atomic no-replace contract"
)]
fn native_rename_no_replace(
    _source: &File,
    directory: &File,
    source_leaf: &OsStr,
    destination_leaf: &OsStr,
    _destination_path: &Path,
) -> Result<(), NativeRenameMutationError> {
    use std::ffi::CString;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;

    let source_leaf =
        CString::new(source_leaf.as_bytes()).map_err(|_| NativeRenameMutationError::UnsupportedEntryType)?;
    let destination_leaf = CString::new(destination_leaf.as_bytes())
        .map_err(|_| NativeRenameMutationError::UnsupportedEntryType)?;
    let directory_fd = directory.as_raw_fd();
    let result = unsafe {
        libc::renameatx_np(
            directory_fd,
            source_leaf.as_ptr(),
            directory_fd,
            destination_leaf.as_ptr(),
            libc::RENAME_EXCL,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(code) if code == libc::EEXIST => Err(NativeRenameMutationError::DestinationOccupied),
        Some(code) if code == libc::EXDEV => Err(NativeRenameMutationError::DifferentVolume),
        Some(code) if code == libc::ENOTSUP => Err(NativeRenameMutationError::NoReplaceUnsupported),
        _ => Err(NativeRenameMutationError::Io(error)),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
#[allow(
    unsafe_code,
    reason = "renameat2 only reads two NUL-terminated sibling leaf names and two live directory descriptors; RENAME_NOREPLACE supplies the required atomic no-replace contract"
)]
fn native_rename_no_replace(
    _source: &File,
    directory: &File,
    source_leaf: &OsStr,
    destination_leaf: &OsStr,
    _destination_path: &Path,
) -> Result<(), NativeRenameMutationError> {
    use std::ffi::CString;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;

    let source_leaf =
        CString::new(source_leaf.as_bytes()).map_err(|_| NativeRenameMutationError::UnsupportedEntryType)?;
    let destination_leaf = CString::new(destination_leaf.as_bytes())
        .map_err(|_| NativeRenameMutationError::UnsupportedEntryType)?;
    let directory_fd = directory.as_raw_fd();
    let result = unsafe {
        libc::renameat2(
            directory_fd,
            source_leaf.as_ptr(),
            directory_fd,
            destination_leaf.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(code) if code == libc::EEXIST => Err(NativeRenameMutationError::DestinationOccupied),
        Some(code) if code == libc::EXDEV => Err(NativeRenameMutationError::DifferentVolume),
        Some(code) if code == libc::ENOSYS || code == libc::EINVAL => {
            Err(NativeRenameMutationError::NoReplaceUnsupported)
        }
        _ => Err(NativeRenameMutationError::Io(error)),
    }
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "the FILE_RENAME_INFO buffer is usize-aligned, fully initialized, bounded by the checked UTF-16 extended destination length, and borrows only the validated source handle for SetFileInformationByHandle"
)]
fn native_rename_no_replace(
    source: &File,
    _directory: &File,
    _source_leaf: &OsStr,
    _destination_leaf: &OsStr,
    destination_path: &Path,
) -> Result<(), NativeRenameMutationError> {
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_NOT_SAME_DEVICE};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_RENAME_INFO, FileRenameInfo, SetFileInformationByHandle,
    };

    let destination = windows_extended_path(destination_path)?;
    if destination.is_empty() || destination.contains(&0) {
        return Err(NativeRenameMutationError::UnsupportedEntryType);
    }
    let name_bytes = destination
        .len()
        .checked_mul(size_of::<u16>())
        .ok_or(NativeRenameMutationError::UnsupportedEntryType)?;
    let name_bytes_u32 =
        u32::try_from(name_bytes).map_err(|_| NativeRenameMutationError::UnsupportedEntryType)?;
    // Win32 requires the fixed structure size plus the complete variable filename payload.
    let total_bytes = size_of::<FILE_RENAME_INFO>()
        .checked_add(name_bytes)
        .ok_or(NativeRenameMutationError::UnsupportedEntryType)?;
    let word_count = total_bytes.div_ceil(size_of::<usize>());
    let mut storage = vec![0_usize; word_count];
    let information = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    unsafe {
        (*information).Anonymous.ReplaceIfExists = false;
        (*information).RootDirectory = std::ptr::null_mut();
        (*information).FileNameLength = name_bytes_u32;
        std::ptr::copy_nonoverlapping(
            destination.as_ptr(),
            std::ptr::addr_of_mut!((*information).FileName).cast::<u16>(),
            destination.len(),
        );
    }
    let buffer_size =
        u32::try_from(total_bytes).map_err(|_| NativeRenameMutationError::UnsupportedEntryType)?;
    let succeeded = unsafe {
        SetFileInformationByHandle(
            source.as_raw_handle(),
            FileRenameInfo,
            information.cast(),
            buffer_size,
        )
    };
    if succeeded != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    let raw_code = error.raw_os_error().and_then(|code| u32::try_from(code).ok());
    match raw_code {
        Some(code) if code == ERROR_ALREADY_EXISTS || code == ERROR_FILE_EXISTS => {
            Err(NativeRenameMutationError::DestinationOccupied)
        }
        Some(ERROR_NOT_SAME_DEVICE) => Err(NativeRenameMutationError::DifferentVolume),
        _ => Err(NativeRenameMutationError::Io(error)),
    }
}

#[cfg(windows)]
fn windows_extended_path(path: &Path) -> Result<Vec<u16>, NativeRenameMutationError> {
    use std::os::windows::ffi::OsStrExt;

    const SEPARATOR: u16 = b'\\' as u16;
    const SLASH: u16 = b'/' as u16;
    const VERBATIM_PREFIX: [u16; 4] = [SEPARATOR, SEPARATOR, b'?' as u16, SEPARATOR];
    const VERBATIM_UNC_PREFIX: [u16; 8] = [
        SEPARATOR,
        SEPARATOR,
        b'?' as u16,
        SEPARATOR,
        b'U' as u16,
        b'N' as u16,
        b'C' as u16,
        SEPARATOR,
    ];

    let mut units = path.as_os_str().encode_wide().collect::<Vec<_>>();
    if units.is_empty() || units.contains(&0) {
        return Err(NativeRenameMutationError::UnsupportedEntryType);
    }
    for unit in &mut units {
        if *unit == SLASH {
            *unit = SEPARATOR;
        }
    }
    if units.starts_with(&VERBATIM_PREFIX) {
        return Ok(units);
    }
    if units.starts_with(&[SEPARATOR, SEPARATOR]) {
        let mut extended = Vec::with_capacity(VERBATIM_UNC_PREFIX.len().saturating_add(units.len() - 2));
        extended.extend(VERBATIM_UNC_PREFIX);
        extended.extend_from_slice(&units[2..]);
        return Ok(extended);
    }
    let is_drive_absolute = units.len() >= 3
        && matches!(units[0], 65..=90 | 97..=122)
        && units[1] == u16::from(b':')
        && units[2] == SEPARATOR;
    if !is_drive_absolute {
        return Err(NativeRenameMutationError::UnsupportedEntryType);
    }
    let mut extended = Vec::with_capacity(VERBATIM_PREFIX.len().saturating_add(units.len()));
    extended.extend(VERBATIM_PREFIX);
    extended.extend(units);
    Ok(extended)
}

#[cfg(unix)]
fn sync_rename_metadata(directory: &File) -> Result<(), NativeRenameMutationError> {
    directory.sync_all().map_err(NativeRenameMutationError::Io)
}

#[cfg(windows)]
#[allow(
    clippy::missing_const_for_fn,
    clippy::unnecessary_wraps,
    reason = "Windows has no directory-fsync API; durability is supplied by FILE_FLAG_WRITE_THROUGH on the renamed source handle while this cfg-compatible hook remains infallible"
)]
fn sync_rename_metadata(_directory: &File) -> Result<(), NativeRenameMutationError> {
    // Windows has no supported directory-fsync equivalent. The source handle is opened with
    // FILE_FLAG_WRITE_THROUGH, which makes the handle-based NTFS/ReFS rename metadata durable
    // before SetFileInformationByHandle reports success.
    Ok(())
}

#[cfg(unix)]
fn is_supported_regular_metadata(metadata: &fs::Metadata) -> bool {
    metadata.is_file() && !metadata.file_type().is_symlink()
}

#[cfg(windows)]
fn is_supported_regular_metadata(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "fpathconf only borrows the live directory descriptor and writes no memory; the return is validated before conversion"
)]
fn query_component_limit(directory: &File) -> Result<usize, NativeRenamePreflightError> {
    use std::os::fd::AsRawFd;

    let limit = unsafe { libc::fpathconf(directory.as_raw_fd(), libc::_PC_NAME_MAX) };
    if limit <= 0 {
        return Err(NativeRenamePreflightError::ComponentLimitUnavailable);
    }
    usize::try_from(limit).map_err(|_| NativeRenamePreflightError::ComponentLimitUnavailable)
}

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "fpathconf only inspects the live directory descriptor; the documented _PC_CASE_SENSITIVE result is validated as exactly zero or one"
)]
fn query_directory_name_policy(directory: &File) -> Result<DirectoryNamePolicy, NativeRenamePreflightError> {
    use std::os::fd::AsRawFd;

    let case_sensitive = unsafe { libc::fpathconf(directory.as_raw_fd(), libc::_PC_CASE_SENSITIVE) };
    match case_sensitive {
        0 => Ok(DirectoryNamePolicy {
            case_sensitive: false,
        }),
        1 => Ok(DirectoryNamePolicy { case_sensitive: true }),
        _ => Err(NativeRenamePreflightError::NameSemanticsUnavailable),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
#[allow(
    clippy::missing_const_for_fn,
    clippy::unnecessary_wraps,
    reason = "Linux keeps the same Result signature as the macOS and Windows policy probes"
)]
fn query_directory_name_policy(_directory: &File) -> Result<DirectoryNamePolicy, NativeRenamePreflightError> {
    Ok(DirectoryNamePolicy { case_sensitive: true })
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "GetVolumeInformationByHandleW borrows one live directory HANDLE; optional output buffers are null and the scalar output pointers remain valid for the call"
)]
fn query_component_limit(directory: &File) -> Result<usize, NativeRenamePreflightError> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationByHandleW;

    let mut maximum_component_length = 0_u32;
    let succeeded = unsafe {
        GetVolumeInformationByHandleW(
            directory.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &raw mut maximum_component_length,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if succeeded == 0 || maximum_component_length == 0 {
        return Err(NativeRenamePreflightError::ComponentLimitUnavailable);
    }
    usize::try_from(maximum_component_length)
        .map_err(|_| NativeRenamePreflightError::ComponentLimitUnavailable)
}

#[cfg(windows)]
fn query_directory_name_policy(directory: &File) -> Result<DirectoryNamePolicy, NativeRenamePreflightError> {
    match query_file_case_sensitive_info(directory) {
        Ok(policy) => Ok(policy),
        Err(error) if windows_info_class_unsupported(&error) => query_volume_case_policy(directory),
        Err(_) => Err(NativeRenamePreflightError::NameSemanticsUnavailable),
    }
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "GetFileInformationByHandleEx writes one fixed-size FILE_CASE_SENSITIVE_INFO value through a valid live directory HANDLE"
)]
fn query_file_case_sensitive_info(directory: &File) -> Result<DirectoryNamePolicy, io::Error> {
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_CASE_SENSITIVE_INFO, FileCaseSensitiveInfo, GetFileInformationByHandleEx,
    };

    const FILE_CS_FLAG_CASE_SENSITIVE_DIR: u32 = 1;
    let mut information = FILE_CASE_SENSITIVE_INFO::default();
    let buffer_size = u32::try_from(size_of::<FILE_CASE_SENSITIVE_INFO>())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let succeeded = unsafe {
        GetFileInformationByHandleEx(
            directory.as_raw_handle(),
            FileCaseSensitiveInfo,
            (&raw mut information).cast(),
            buffer_size,
        )
    };
    if succeeded == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(DirectoryNamePolicy {
        case_sensitive: information.Flags & FILE_CS_FLAG_CASE_SENSITIVE_DIR != 0,
    })
}

#[cfg(windows)]
fn windows_info_class_unsupported(error: &io::Error) -> bool {
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
    };

    matches!(
        error.raw_os_error().and_then(|code| u32::try_from(code).ok()),
        Some(ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED)
    )
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "GetVolumeInformationByHandleW borrows one live directory HANDLE; optional output buffers are null and the flags pointer remains valid for the call"
)]
fn query_volume_case_policy(directory: &File) -> Result<DirectoryNamePolicy, NativeRenamePreflightError> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationByHandleW;

    const FILE_CASE_SENSITIVE_SEARCH: u32 = 0x0000_0001;

    // SMB and other redirectors reject FileCaseSensitiveInfo. The volume flag is then the only
    // OS-reported policy; a case-sensitive NTFS subdirectory seen over UNC stays fail-closed.
    let mut file_system_flags = 0_u32;
    let succeeded = unsafe {
        GetVolumeInformationByHandleW(
            directory.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut file_system_flags,
            std::ptr::null_mut(),
            0,
        )
    };
    if succeeded == 0 {
        return Err(NativeRenamePreflightError::NameSemanticsUnavailable);
    }
    Ok(DirectoryNamePolicy {
        case_sensitive: file_system_flags & FILE_CASE_SENSITIVE_SEARCH != 0,
    })
}

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "CoreFoundation owns both temporary immutable strings; pointers and byte lengths are valid for each call and both create-rule references are released before return"
)]
fn native_name_compare(left: &OsStr, right: &OsStr, case_sensitive: bool) -> Result<Ordering, ()> {
    use std::os::unix::ffi::OsStrExt;

    use core_foundation_sys::base::{CFRelease, kCFAllocatorDefault};
    use core_foundation_sys::string::{
        CFStringCompare, CFStringCreateWithBytes, kCFCompareCaseInsensitive, kCFCompareNonliteral,
        kCFStringEncodingUTF8,
    };

    let left = std::str::from_utf8(left.as_bytes()).map_err(|_| ())?;
    let right = std::str::from_utf8(right.as_bytes()).map_err(|_| ())?;
    let left_length = isize::try_from(left.len()).map_err(|_| ())?;
    let right_length = isize::try_from(right.len()).map_err(|_| ())?;
    let left_string = unsafe {
        CFStringCreateWithBytes(
            kCFAllocatorDefault,
            left.as_ptr(),
            left_length,
            kCFStringEncodingUTF8,
            0,
        )
    };
    if left_string.is_null() {
        return Err(());
    }
    let right_string = unsafe {
        CFStringCreateWithBytes(
            kCFAllocatorDefault,
            right.as_ptr(),
            right_length,
            kCFStringEncodingUTF8,
            0,
        )
    };
    if right_string.is_null() {
        unsafe { CFRelease(left_string.cast()) };
        return Err(());
    }

    let mut flags = kCFCompareNonliteral;
    if !case_sensitive {
        flags |= kCFCompareCaseInsensitive;
    }
    let comparison = unsafe { CFStringCompare(left_string, right_string, flags) };
    unsafe {
        CFRelease(right_string.cast());
        CFRelease(left_string.cast());
    }
    Ok(comparison.into())
}

#[cfg(all(unix, not(target_os = "macos")))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "Linux keeps the same Result signature as the macOS and Windows name comparators"
)]
fn native_name_compare(left: &OsStr, right: &OsStr, _case_sensitive: bool) -> Result<Ordering, ()> {
    use std::os::unix::ffi::OsStrExt;

    Ok(left.as_bytes().cmp(right.as_bytes()))
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "CompareStringOrdinal only reads the two bounded UTF-16 buffers for the supplied lengths and returns an ordinal result"
)]
fn native_name_compare(left: &OsStr, right: &OsStr, case_sensitive: bool) -> Result<Ordering, ()> {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Globalization::{
        CSTR_EQUAL, CSTR_GREATER_THAN, CSTR_LESS_THAN, CompareStringOrdinal,
    };

    let left = left.encode_wide().collect::<Vec<_>>();
    let right = right.encode_wide().collect::<Vec<_>>();
    let left_length = i32::try_from(left.len()).map_err(|_| ())?;
    let right_length = i32::try_from(right.len()).map_err(|_| ())?;
    let result = unsafe {
        CompareStringOrdinal(
            left.as_ptr(),
            left_length,
            right.as_ptr(),
            right_length,
            i32::from(!case_sensitive),
        )
    };
    match result {
        CSTR_LESS_THAN => Ok(Ordering::Less),
        CSTR_EQUAL => Ok(Ordering::Equal),
        CSTR_GREATER_THAN => Ok(Ordering::Greater),
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::fs;
    use std::path::{Path, PathBuf};

    use atlas_native_path_key::NativePathKey;
    #[cfg(windows)]
    use atlas_rename_core::NativeNameError;
    use atlas_rename_core::{
        MissingValuePolicy, PixelDimensions, PlanOptions, RenameCandidate, RenameSnapshot, RenameValues,
        VariableMap, parse_template, plan_renames,
    };

    use super::*;

    struct SequenceNonceSource {
        values: std::vec::IntoIter<[u8; 16]>,
    }

    impl NonceSource for SequenceNonceSource {
        fn next_nonce_bytes(&mut self) -> [u8; 16] {
            self.values.next().unwrap_or([0; 16])
        }
    }

    fn values(name: &str) -> RenameValues {
        RenameValues {
            original_stem: OsString::from(name),
            extension: Some(OsString::from("png")),
            folder: None,
            sequence: 0,
            date: None,
            dimensions: PixelDimensions::new(4, 3),
            exif: VariableMap::new(),
            metadata: VariableMap::new(),
        }
    }

    fn candidate(
        path: &Path,
        target_stem: &str,
        order: u64,
    ) -> Result<RenameCandidate, Box<dyn std::error::Error>> {
        let path_key = NativePathKey::from_absolute_path(path)?;
        Ok(RenameCandidate::new(
            Uuid::new_v4(),
            Uuid::new_v4(),
            path_key.clone(),
            fingerprint_regular_file(&path_key)?,
            order,
            values(target_stem),
        ))
    }

    fn plan(
        directory: &Path,
        candidates: Vec<RenameCandidate>,
    ) -> Result<RenamePlan, Box<dyn std::error::Error>> {
        let occupied = fs::read_dir(directory)?
            .map(|entry| Ok(NativePathKey::from_absolute_path(&entry?.path())?))
            .collect::<Result<BTreeSet<_>, Box<dyn std::error::Error>>>()?;
        Ok(plan_renames(
            &parse_template("{name}.{ext}")?,
            RenameSnapshot::new(candidates, occupied),
            PlanOptions {
                missing_value_policy: MissingValuePolicy::Error,
                ..PlanOptions::default()
            },
        )?)
    }

    #[cfg(windows)]
    fn plan_literal(
        directory: &Path,
        source: &Path,
        target_leaf: &str,
    ) -> Result<RenamePlan, Box<dyn std::error::Error>> {
        let occupied = fs::read_dir(directory)?
            .map(|entry| Ok(NativePathKey::from_absolute_path(&entry?.path())?))
            .collect::<Result<BTreeSet<_>, Box<dyn std::error::Error>>>()?;
        Ok(plan_renames(
            &parse_template(target_leaf)?,
            RenameSnapshot::new(vec![candidate(source, "ignored", 0)?], occupied),
            PlanOptions {
                missing_value_policy: MissingValuePolicy::Error,
                ..PlanOptions::default()
            },
        )?)
    }

    #[cfg(windows)]
    #[test]
    fn windows_mutation_handle_keeps_no_follow_and_write_through_flags() {
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_WRITE_THROUGH,
        };

        assert_eq!(
            WINDOWS_RENAME_OPEN_FLAGS & FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_FLAG_OPEN_REPARSE_POINT
        );
        assert_eq!(
            WINDOWS_RENAME_OPEN_FLAGS & FILE_FLAG_WRITE_THROUGH,
            FILE_FLAG_WRITE_THROUGH
        );
    }

    #[cfg(windows)]
    fn enable_ntfs_case_sensitive_directory(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let output = std::process::Command::new("fsutil.exe")
            .args(["file", "setCaseSensitiveInfo"])
            .arg(path)
            .arg("enable")
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "NTFS case-sensitive directory is required for V21K: {}",
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        Ok(())
    }

    #[cfg(windows)]
    fn localhost_admin_unc(path: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};

        let units = path.as_os_str().encode_wide().collect::<Vec<_>>();
        let (drive, rest) = if units.len() >= 3
            && matches!(units[0], 65..=90 | 97..=122)
            && units[1] == u16::from(b':')
            && units[2] == u16::from(b'\\')
        {
            (units[0], &units[3..])
        } else if units.len() >= 7
            && units[0] == u16::from(b'\\')
            && units[1] == u16::from(b'\\')
            && units[2] == u16::from(b'?')
            && units[3] == u16::from(b'\\')
            && matches!(units[4], 65..=90 | 97..=122)
            && units[5] == u16::from(b':')
            && units[6] == u16::from(b'\\')
        {
            (units[4], &units[7..])
        } else {
            return Err("V21K UNC proof requires a local drive path".into());
        };

        let mut unc = vec![
            u16::from(b'\\'),
            u16::from(b'\\'),
            u16::from(b'l'),
            u16::from(b'o'),
            u16::from(b'c'),
            u16::from(b'a'),
            u16::from(b'l'),
            u16::from(b'h'),
            u16::from(b'o'),
            u16::from(b's'),
            u16::from(b't'),
            u16::from(b'\\'),
            drive,
            u16::from(b'$'),
            u16::from(b'\\'),
        ];
        unc.extend_from_slice(rest);
        Ok(PathBuf::from(OsString::from_wide(&unc)))
    }

    #[test]
    fn preflight_builds_a_bound_journal_operation_without_mutating_files()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("before.png");
        fs::write(&source, b"source")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "after", 0)?])?;
        let mut nonce_source = SequenceNonceSource {
            values: vec![[0xa5; 16]].into_iter(),
        };
        let preflight = preflight_rename_with_nonce_source(&rename_plan, &mut nonce_source)?;
        assert_eq!(
            preflight.analysis().transitions()[0].kind(),
            TransitionKind::Rename
        );
        let operation = preflight.prepare_operation(Uuid::new_v4(), Uuid::new_v4(), 10, &rename_plan)?;
        assert_eq!(operation.entries().len(), 1);
        assert_eq!(
            operation.entries()[0].staging_path().to_path_buf()?,
            directory
                .path()
                .join(".iv-stage-a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5")
        );
        assert!(source.exists());
        assert!(!directory.path().join("after.png").exists());
        assert!(!operation.entries()[0].staging_path().to_path_buf()?.exists());
        Ok(())
    }

    #[test]
    fn preflight_rejects_a_third_party_target_created_after_planning()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.png");
        fs::write(&source, b"source")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "target", 0)?])?;
        fs::write(directory.path().join("target.png"), b"third-party")?;
        assert!(matches!(
            preflight_rename(&rename_plan),
            Err(NativeRenamePreflightError::Collision(
                CollisionError::ExternalCollision
            ))
        ));
        Ok(())
    }

    #[test]
    fn preflight_rejects_source_replacement_after_planning() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.png");
        fs::write(&source, b"first")?;
        let original_modified = fs::metadata(&source)?.modified()?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "target", 0)?])?;
        fs::remove_file(&source)?;
        fs::write(&source, b"other")?;
        fs::File::options()
            .write(true)
            .open(&source)?
            .set_times(fs::FileTimes::new().set_modified(original_modified))?;
        assert!(matches!(
            preflight_rename(&rename_plan),
            Err(NativeRenamePreflightError::SourceChanged)
        ));
        Ok(())
    }

    #[test]
    fn native_lookup_classifies_case_only_from_the_real_directory() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("Photo.png");
        let target = directory.path().join("photo.png");
        fs::write(&source, b"source")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "photo", 0)?])?;
        let target_resolves_source = fs::symlink_metadata(&target).is_ok();
        let preflight = preflight_rename(&rename_plan)?;
        let expected = if target_resolves_source {
            TransitionKind::CaseOnly
        } else {
            TransitionKind::Rename
        };
        assert_eq!(preflight.analysis().transitions()[0].kind(), expected);
        assert_eq!(
            preflight.analysis().cycles().len(),
            usize::from(target_resolves_source)
        );
        Ok(())
    }

    #[test]
    fn two_absent_targets_follow_the_live_directory_case_policy() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("source-one.png");
        let second = directory.path().join("source-two.png");
        fs::write(&first, b"first")?;
        fs::write(&second, b"second")?;
        let rename_plan = plan(
            directory.path(),
            vec![candidate(&first, "Target", 0)?, candidate(&second, "target", 1)?],
        )?;

        let snapshot = DirectorySnapshot::load(directory.path().to_path_buf())?;
        let upper = NativePathKey::from_absolute_path(&directory.path().join("Target.png"))?;
        let lower = NativePathKey::from_absolute_path(&directory.path().join("target.png"))?;
        let equivalent = snapshot
            .name_policy
            .compare_paths(&upper, &lower)
            .map_err(|()| "native comparison failed")?
            == Ordering::Equal;
        let result = preflight_rename(&rename_plan);
        if equivalent {
            assert!(matches!(
                result,
                Err(NativeRenamePreflightError::Collision(
                    CollisionError::EquivalentTargets
                ))
            ));
        } else {
            assert!(result.is_ok());
        }
        assert!(!directory.path().join("Target.png").exists());
        assert!(!directory.path().join("target.png").exists());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn two_absent_canonical_unicode_variants_are_rejected_on_macos() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("source-one.png");
        let second = directory.path().join("source-two.png");
        fs::write(&first, b"first")?;
        fs::write(&second, b"second")?;
        let rename_plan = plan(
            directory.path(),
            vec![
                candidate(&first, "caf\u{e9}", 0)?,
                candidate(&second, "cafe\u{301}", 1)?,
            ],
        )?;

        assert!(matches!(
            preflight_rename(&rename_plan),
            Err(NativeRenamePreflightError::Collision(
                CollisionError::EquivalentTargets
            ))
        ));
        assert!(!directory.path().join("caf\u{e9}.png").exists());
        assert!(!directory.path().join("cafe\u{301}.png").exists());
        Ok(())
    }

    #[test]
    fn exact_swap_receives_distinct_staging_paths_and_a_complete_publish_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("a.png");
        let second = directory.path().join("b.png");
        fs::write(&first, b"first")?;
        fs::write(&second, b"second")?;
        let rename_plan = plan(
            directory.path(),
            vec![candidate(&first, "b", 0)?, candidate(&second, "a", 1)?],
        )?;
        let preflight = preflight_rename(&rename_plan)?;
        assert_eq!(preflight.analysis().cycles().len(), 1);
        assert_eq!(preflight.analysis().cycles()[0].location_ids().len(), 2);
        let operation = preflight.prepare_operation(Uuid::new_v4(), Uuid::new_v4(), 10, &rename_plan)?;
        assert_eq!(operation.entries().len(), 2);
        assert_ne!(
            operation.entries()[0].staging_path(),
            operation.entries()[1].staging_path()
        );
        assert_eq!(
            operation
                .entries()
                .iter()
                .map(PreparedRenameEntry::publish_order)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([0, 1])
        );
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_stage_and_publish_preserve_the_exact_fingerprint() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("before.png");
        let target = directory.path().join("after.png");
        fs::write(&source, b"source")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "after", 0)?])?;
        let operation = preflight_rename(&rename_plan)?.prepare_operation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            10,
            &rename_plan,
        )?;
        let entry = &operation.entries()[0];

        assert_eq!(stage_rename_entry(entry)?, *entry.source_fingerprint());
        assert!(!source.exists());
        assert!(entry.staging_path().to_path_buf()?.exists());
        assert_eq!(publish_rename_entry(entry)?, *entry.source_fingerprint());
        assert!(!entry.staging_path().to_path_buf()?.exists());
        assert_eq!(fs::read(target)?, b"source");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn native_windows_unicode_rename_preserves_name_bytes_and_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("café-原本.png");
        let target = directory.path().join("été-東京.png");
        fs::write(&source, b"unicode-source")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "été-東京", 0)?])?;
        let operation = preflight_rename(&rename_plan)?.prepare_operation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            10,
            &rename_plan,
        )?;
        let entry = &operation.entries()[0];

        assert_eq!(stage_rename_entry(entry)?, *entry.source_fingerprint());
        assert_eq!(publish_rename_entry(entry)?, *entry.source_fingerprint());
        assert!(!source.exists());
        assert_eq!(fs::read(&target)?, b"unicode-source");
        assert_eq!(
            fingerprint_regular_file(&NativePathKey::from_absolute_path(&target)?)?,
            *entry.source_fingerprint()
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn native_windows_long_path_is_staged_and_published_beyond_max_path()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::os::windows::ffi::OsStrExt;

        let directory = tempfile::tempdir()?;
        let nested = directory
            .path()
            .join("a".repeat(80))
            .join("b".repeat(80))
            .join("c".repeat(80));
        fs::create_dir_all(&nested)?;
        let source = nested.join("before.png");
        let target = nested.join("after.png");
        assert!(source.as_os_str().encode_wide().count() > 260);
        fs::write(&source, b"long-path-source")?;
        let rename_plan = plan(&nested, vec![candidate(&source, "after", 0)?])?;
        let preflight = preflight_rename(&rename_plan)
            .map_err(|error| format!("long-path preflight failed: {error:?}"))?;
        let operation = preflight.prepare_operation(Uuid::new_v4(), Uuid::new_v4(), 10, &rename_plan)?;
        let entry = &operation.entries()[0];

        assert_eq!(
            stage_rename_entry(entry).map_err(|error| format!("long-path staging failed: {error:?}"))?,
            *entry.source_fingerprint()
        );
        assert_eq!(
            publish_rename_entry(entry)
                .map_err(|error| format!("long-path publication failed: {error:?}"))?,
            *entry.source_fingerprint()
        );
        assert!(!source.exists());
        assert_eq!(fs::read(&target)?, b"long-path-source");
        assert_eq!(
            fingerprint_regular_file(&NativePathKey::from_absolute_path(&target)?)?,
            *entry.source_fingerprint()
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_rename_destination_uses_extended_drive_and_unc_forms() -> Result<(), Box<dyn std::error::Error>>
    {
        let drive = windows_extended_path(Path::new(r"C:\photos\café.png"))?;
        assert_eq!(String::from_utf16(&drive)?, r"\\?\C:\photos\café.png");

        let unc = windows_extended_path(Path::new(r"\\server\share\東京.png"))?;
        assert_eq!(String::from_utf16(&unc)?, r"\\?\UNC\server\share\東京.png");

        let verbatim = windows_extended_path(Path::new(r"\\?\C:\photos\exact.png"))?;
        assert_eq!(String::from_utf16(&verbatim)?, r"\\?\C:\photos\exact.png");

        let verbatim_unc = windows_extended_path(Path::new(r"\\?\UNC\server\share\file.png"))?;
        assert_eq!(
            String::from_utf16(&verbatim_unc)?,
            r"\\?\UNC\server\share\file.png"
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn preflight_rejects_windows_reserved_ads_and_trailing_target_leaves()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.png");
        fs::write(&source, b"source")?;
        for target_leaf in [
            "CON.png",
            "aux",
            "COM1.jpg",
            "lpt9.txt",
            "file:stream.png",
            "trailing.png.",
            "trailing.png ",
        ] {
            let rename_plan = plan_literal(directory.path(), &source, target_leaf)?;
            assert!(
                matches!(
                    preflight_rename(&rename_plan),
                    Err(NativeRenamePreflightError::NativeName(
                        NativeNameError::ReservedWindowsName
                            | NativeNameError::ForbiddenComponent
                            | NativeNameError::WindowsTrailingDotOrSpace
                    ))
                ),
                "preflight must reject {target_leaf:?}"
            );
        }
        assert!(source.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn native_windows_case_sensitive_directory_renames_photo_to_photo_distinctly()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        enable_ntfs_case_sensitive_directory(directory.path())?;
        let snapshot = DirectorySnapshot::load(directory.path().to_path_buf())?;
        assert!(
            snapshot.name_policy.case_sensitive,
            "V21K requires a live NTFS case-sensitive directory"
        );

        let source = directory.path().join("Photo.png");
        let target = directory.path().join("photo.png");
        fs::write(&source, b"case-sensitive-source")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "photo", 0)?])?;
        let preflight = preflight_rename(&rename_plan)?;
        assert_eq!(
            preflight.analysis().transitions()[0].kind(),
            TransitionKind::Rename
        );
        assert!(preflight.analysis().cycles().is_empty());
        let operation = preflight.prepare_operation(Uuid::new_v4(), Uuid::new_v4(), 10, &rename_plan)?;
        let entry = &operation.entries()[0];

        assert_eq!(stage_rename_entry(entry)?, *entry.source_fingerprint());
        assert_eq!(publish_rename_entry(entry)?, *entry.source_fingerprint());
        assert!(!source.exists());
        assert_eq!(fs::read(&target)?, b"case-sensitive-source");

        fs::write(&source, b"second-photo")?;
        assert_eq!(fs::read(&source)?, b"second-photo");
        assert_eq!(fs::read(&target)?, b"case-sensitive-source");
        assert_ne!(
            fingerprint_regular_file(&NativePathKey::from_absolute_path(&source)?)?,
            fingerprint_regular_file(&NativePathKey::from_absolute_path(&target)?)?
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn native_windows_case_sensitive_directory_publishes_two_absent_case_variants()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        enable_ntfs_case_sensitive_directory(directory.path())?;
        let first = directory.path().join("source-one.png");
        let second = directory.path().join("source-two.png");
        fs::write(&first, b"first")?;
        fs::write(&second, b"second")?;
        let rename_plan = plan(
            directory.path(),
            vec![candidate(&first, "Target", 0)?, candidate(&second, "target", 1)?],
        )?;
        let operation = preflight_rename(&rename_plan)?.prepare_operation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            10,
            &rename_plan,
        )?;

        for entry in operation.entries() {
            stage_rename_entry(entry)?;
        }
        let mut entries = operation.entries().iter().collect::<Vec<_>>();
        entries.sort_by_key(|entry| entry.publish_order());
        for entry in entries {
            publish_rename_entry(entry)?;
        }

        assert_eq!(fs::read(directory.path().join("Target.png"))?, b"first");
        assert_eq!(fs::read(directory.path().join("target.png"))?, b"second");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn native_windows_unc_localhost_share_is_staged_and_published() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let unc_dir = localhost_admin_unc(directory.path())?;
        if !unc_dir.exists() {
            return Err(format!(
                "V21K requires a reachable localhost administrative UNC share, missing {unc_dir:?}"
            )
            .into());
        }
        let snapshot = DirectorySnapshot::load(unc_dir.clone())?;
        assert!(
            !snapshot.name_policy.case_sensitive,
            "localhost C$ must report the SMB volume case policy"
        );

        let source = unc_dir.join("before.png");
        let target = unc_dir.join("after.png");
        fs::write(&source, b"unc-source")?;
        assert!(
            source.as_os_str().to_string_lossy().starts_with(r"\\localhost\"),
            "rename source must stay on the UNC form, got {source:?}"
        );
        let rename_plan = plan(&unc_dir, vec![candidate(&source, "after", 0)?])?;
        let operation = preflight_rename(&rename_plan)
            .map_err(|error| format!("UNC preflight failed: {error:?}"))?
            .prepare_operation(Uuid::new_v4(), Uuid::new_v4(), 10, &rename_plan)?;
        let entry = &operation.entries()[0];

        assert_eq!(
            windows_extended_path(&target)?,
            windows_extended_path(&localhost_admin_unc(&directory.path().join("after.png"))?)?
        );
        assert_eq!(
            stage_rename_entry(entry).map_err(|error| format!("UNC staging failed: {error:?}"))?,
            *entry.source_fingerprint()
        );
        assert_eq!(
            publish_rename_entry(entry).map_err(|error| format!("UNC publication failed: {error:?}"))?,
            *entry.source_fingerprint()
        );
        assert!(!source.exists());
        assert_eq!(fs::read(&target)?, b"unc-source");
        assert_eq!(
            fingerprint_regular_file(&NativePathKey::from_absolute_path(&target)?)?,
            *entry.source_fingerprint()
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires writable INFINITE_VIEWER_SMB_TEST_ROOT on a non-administrative UNC share"]
    fn native_windows_named_smb_share_is_staged_and_published() -> Result<(), Box<dyn std::error::Error>> {
        use std::path::{Component, Prefix};

        let configured = std::env::var_os("INFINITE_VIEWER_SMB_TEST_ROOT")
            .ok_or("INFINITE_VIEWER_SMB_TEST_ROOT is required for the named SMB proof")?;
        let root = PathBuf::from(configured);
        let share = match root.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::UNC(_, share) | Prefix::VerbatimUNC(_, share) => share,
                _ => return Err("INFINITE_VIEWER_SMB_TEST_ROOT must use a UNC path".into()),
            },
            _ => return Err("INFINITE_VIEWER_SMB_TEST_ROOT must use a UNC path".into()),
        };
        if share.to_string_lossy().ends_with('$') {
            return Err("INFINITE_VIEWER_SMB_TEST_ROOT must not use an administrative share".into());
        }
        if !root.is_dir() {
            return Err("INFINITE_VIEWER_SMB_TEST_ROOT must be a reachable directory".into());
        }

        let directory = tempfile::Builder::new()
            .prefix("infinite-viewer-named-smb-")
            .tempdir_in(&root)?;
        let unc_dir = directory.path();
        let source = unc_dir.join("before.png");
        let target = unc_dir.join("after.png");
        fs::write(&source, b"named-smb-source")?;
        assert!(
            source.as_os_str().to_string_lossy().starts_with(r"\\"),
            "rename source must stay on the named UNC share, got {source:?}"
        );

        let rename_plan = plan(unc_dir, vec![candidate(&source, "after", 0)?])?;
        let operation = preflight_rename(&rename_plan)
            .map_err(|error| format!("named SMB preflight failed: {error:?}"))?
            .prepare_operation(Uuid::new_v4(), Uuid::new_v4(), 10, &rename_plan)?;
        let entry = &operation.entries()[0];

        assert_eq!(
            stage_rename_entry(entry).map_err(|error| format!("named SMB staging failed: {error:?}"))?,
            *entry.source_fingerprint()
        );
        fs::write(&target, b"third-party")?;
        assert!(matches!(
            publish_rename_entry(entry),
            Err(NativeRenameMutationError::DestinationOccupied)
        ));
        assert_eq!(fs::read(&target)?, b"third-party");
        fs::remove_file(&target)?;
        assert_eq!(
            publish_rename_entry(entry)
                .map_err(|error| format!("named SMB publication failed: {error:?}"))?,
            *entry.source_fingerprint()
        );
        assert!(!source.exists());
        assert_eq!(fs::read(&target)?, b"named-smb-source");
        assert_eq!(
            fingerprint_regular_file(&NativePathKey::from_absolute_path(&target)?)?,
            *entry.source_fingerprint()
        );
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_publish_never_replaces_a_target_created_after_preflight()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.png");
        let target = directory.path().join("target.png");
        fs::write(&source, b"source")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "target", 0)?])?;
        let operation = preflight_rename(&rename_plan)?.prepare_operation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            10,
            &rename_plan,
        )?;
        let entry = &operation.entries()[0];
        stage_rename_entry(entry)?;
        fs::write(&target, b"third-party")?;

        assert!(matches!(
            publish_rename_entry(entry),
            Err(NativeRenameMutationError::DestinationOccupied)
        ));
        assert_eq!(fs::read(target)?, b"third-party");
        assert_eq!(fs::read(entry.staging_path().to_path_buf()?)?, b"source");
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_stage_rejects_replacement_with_the_same_size_and_timestamp()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.png");
        fs::write(&source, b"first")?;
        let original_modified = fs::metadata(&source)?.modified()?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "target", 0)?])?;
        let operation = preflight_rename(&rename_plan)?.prepare_operation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            10,
            &rename_plan,
        )?;
        fs::remove_file(&source)?;
        fs::write(&source, b"other")?;
        fs::File::options()
            .write(true)
            .open(&source)?
            .set_times(fs::FileTimes::new().set_modified(original_modified))?;

        assert!(matches!(
            stage_rename_entry(&operation.entries()[0]),
            Err(NativeRenameMutationError::SourceChanged)
        ));
        assert_eq!(fs::read(source)?, b"other");
        assert!(!operation.entries()[0].staging_path().to_path_buf()?.exists());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_staging_resolves_an_exact_swap_without_overwrite() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("a.png");
        let second = directory.path().join("b.png");
        fs::write(&first, b"first")?;
        fs::write(&second, b"second")?;
        let rename_plan = plan(
            directory.path(),
            vec![candidate(&first, "b", 0)?, candidate(&second, "a", 1)?],
        )?;
        let operation = preflight_rename(&rename_plan)?.prepare_operation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            10,
            &rename_plan,
        )?;

        for entry in operation.entries() {
            stage_rename_entry(entry)?;
        }
        let mut entries = operation.entries().iter().collect::<Vec<_>>();
        entries.sort_by_key(|entry| entry.publish_order());
        for entry in entries {
            publish_rename_entry(entry)?;
        }

        assert_eq!(fs::read(first)?, b"second");
        assert_eq!(fs::read(second)?, b"first");
        assert!(
            operation
                .entries()
                .iter()
                .all(|entry| !entry.staging_path().to_path_buf().is_ok_and(|path| path.exists()))
        );
        Ok(())
    }

    #[test]
    fn case_equivalent_third_party_target_is_rejected_when_the_filesystem_resolves_it()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.png");
        let occupied = directory.path().join("Taken.png");
        let requested = directory.path().join("taken.png");
        fs::write(&source, b"source")?;
        fs::write(&occupied, b"third-party")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "taken", 0)?])?;
        let result = preflight_rename(&rename_plan);
        if fs::symlink_metadata(requested).is_ok() {
            assert!(matches!(
                result,
                Err(NativeRenamePreflightError::Collision(
                    CollisionError::ExternalCollision
                ))
            ));
        } else {
            assert!(result.is_ok());
        }
        Ok(())
    }

    #[test]
    fn staging_allocation_skips_an_existing_private_name() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.png");
        fs::write(&source, b"source")?;
        fs::write(
            directory
                .path()
                .join(".iv-stage-11111111111111111111111111111111"),
            b"occupied",
        )?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "target", 0)?])?;
        let mut nonce_source = SequenceNonceSource {
            values: vec![[0x11; 16], [0x22; 16]].into_iter(),
        };
        let preflight = preflight_rename_with_nonce_source(&rename_plan, &mut nonce_source)?;
        let operation = preflight.prepare_operation(Uuid::new_v4(), Uuid::new_v4(), 10, &rename_plan)?;
        assert_eq!(
            operation.entries()[0].staging_path().to_path_buf()?,
            directory
                .path()
                .join(".iv-stage-22222222222222222222222222222222")
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn preflight_rejects_a_symlink_source_and_preserves_it() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir()?;
        let real = directory.path().join("real.png");
        let link = directory.path().join("link.png");
        fs::write(&real, b"source")?;
        symlink(&real, &link)?;
        let link_key = NativePathKey::from_absolute_path(&link)?;
        assert!(matches!(
            fingerprint_regular_file(&link_key),
            Err(NativeRenamePreflightError::Io(_) | NativeRenamePreflightError::UnsupportedEntryType)
        ));
        assert!(link.symlink_metadata()?.file_type().is_symlink());
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn exact_non_utf8_source_survives_preflight_without_loss() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::ffi::OsStringExt;

        let directory = tempfile::tempdir()?;
        let source = directory
            .path()
            .join(OsString::from_vec(b"raw-\x80.png".to_vec()));
        fs::write(&source, b"source")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "after", 0)?])?;
        let operation = preflight_rename(&rename_plan)?.prepare_operation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            10,
            &rename_plan,
        )?;
        assert_eq!(operation.entries()[0].source_path().to_path_buf()?, source);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn enumerated_unicode_source_survives_macos_preflight_without_reencoding()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        fs::write(directory.path().join("café.png"), b"source")?;
        let source = fs::read_dir(directory.path())?
            .next()
            .ok_or("missing enumerated source")??
            .path();
        let rename_plan = plan(directory.path(), vec![candidate(&source, "after", 0)?])?;
        let operation = preflight_rename(&rename_plan)?.prepare_operation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            10,
            &rename_plan,
        )?;
        assert_eq!(operation.entries()[0].source_path().to_path_buf()?, source);
        Ok(())
    }

    #[test]
    fn no_op_plan_never_allocates_a_journal_operation() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("same.png");
        fs::write(&source, b"source")?;
        let rename_plan = plan(directory.path(), vec![candidate(&source, "same", 0)?])?;
        assert!(matches!(
            preflight_rename(&rename_plan),
            Err(NativeRenamePreflightError::NoMutations)
        ));
        Ok(())
    }

    #[test]
    fn plan_binding_rejects_a_different_confirmed_plan() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first.png");
        let second = directory.path().join("second.png");
        fs::write(&first, b"first")?;
        fs::write(&second, b"second")?;
        let first_plan = plan(directory.path(), vec![candidate(&first, "one", 0)?])?;
        let second_plan = plan(directory.path(), vec![candidate(&second, "two", 0)?])?;
        let preflight = preflight_rename(&first_plan)?;
        assert!(matches!(
            preflight.prepare_operation(Uuid::new_v4(), Uuid::new_v4(), 10, &second_plan),
            Err(NativeRenamePreflightError::PlanChanged)
        ));
        Ok(())
    }

    #[allow(
        dead_code,
        reason = "keeps the Windows path construction type checked in native builds"
    )]
    fn absolute(directory: &Path, name: &str) -> PathBuf {
        directory.join(name)
    }
}
