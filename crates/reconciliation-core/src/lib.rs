//! Pure, deterministic planning for native filesystem snapshot reconciliation.
//!
//! The planner owns no files, database connections, clocks, or UUID generators. Callers provide
//! opaque persistent IDs and native identity keys, then apply the returned plan atomically.

use std::collections::{HashMap, HashSet};
use std::fmt;

/// A persistent asset identifier represented without depending on a UUID library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AssetId([u8; 16]);

impl AssetId {
    /// Wraps the exact 16 bytes stored by the catalogue.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Returns the exact persistent identifier bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// A persistent location identifier represented without depending on a UUID library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocationId([u8; 16]);

impl LocationId {
    /// Wraps the exact 16 bytes stored by the catalogue.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Returns the exact persistent identifier bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// An opaque, non-empty native relative-path key.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PathKey(Box<[u8]>);

impl PathKey {
    /// Creates an opaque key. Encoding validation remains the path-codec crate's responsibility.
    ///
    /// # Errors
    ///
    /// Returns [`ReconciliationInputError::EmptyPathKey`] for an empty key.
    pub fn new(bytes: impl Into<Box<[u8]>>) -> Result<Self, ReconciliationInputError> {
        let bytes = bytes.into();
        if bytes.is_empty() {
            return Err(ReconciliationInputError::EmptyPathKey);
        }
        Ok(Self(bytes))
    }

    /// Returns the opaque key bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for PathKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PathKey")
            .field("byte_len", &self.0.len())
            .finish_non_exhaustive()
    }
}

/// An opaque, non-empty native file-identity key.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileIdKey(Box<[u8]>);

impl FileIdKey {
    /// Creates an opaque key. Encoding validation remains the file-ID crate's responsibility.
    ///
    /// # Errors
    ///
    /// Returns [`ReconciliationInputError::EmptyFileIdKey`] for an empty key.
    pub fn new(bytes: impl Into<Box<[u8]>>) -> Result<Self, ReconciliationInputError> {
        let bytes = bytes.into();
        if bytes.is_empty() {
            return Err(ReconciliationInputError::EmptyFileIdKey);
        }
        Ok(Self(bytes))
    }

    /// Returns the opaque key bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for FileIdKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileIdKey")
            .field("byte_len", &self.0.len())
            .finish_non_exhaustive()
    }
}

/// Construction failure for an opaque planner key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconciliationInputError {
    /// A native path key must not be empty.
    EmptyPathKey,
    /// A native file-ID key must not be empty.
    EmptyFileIdKey,
}

impl fmt::Display for ReconciliationInputError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPathKey => formatter.write_str("native path key is empty"),
            Self::EmptyFileIdKey => formatter.write_str("native file-ID key is empty"),
        }
    }
}

impl std::error::Error for ReconciliationInputError {}

/// One location currently persisted for the root being reconciled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingLocation {
    /// Stable location capability.
    pub location_id: LocationId,
    /// Stable owner of metadata and edits.
    pub asset_id: AssetId,
    /// Exact native path, or `None` for an unresolved legacy row.
    pub path_key: Option<PathKey>,
    /// Non-authoritative filesystem identity hint.
    pub file_id_key: Option<FileIdKey>,
}

/// One non-authoritative member of a complete scanner snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// Exact native path observed by the scanner.
    pub path_key: PathKey,
    /// Optional filesystem identity hint. Absence never permits rename inference.
    pub file_id_key: Option<FileIdKey>,
}

/// Stable identity of a not-yet-created asset, resolved by the integration layer to one UUID.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NewAssetToken {
    /// All new observations with this file ID belong to one new asset.
    FileId(FileIdKey),
    /// Without a file ID, only this exact path can identify the new asset in this snapshot.
    Path(PathKey),
}

/// Existing or not-yet-created asset selected by the plan.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AssetTarget {
    /// Preserve an existing asset and all metadata attached to it.
    Existing(AssetId),
    /// Allocate one UUID for this token and reuse it everywhere the token occurs.
    New(NewAssetToken),
}

/// Whether an exact-path match should retain a previously known file ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileIdDisposition {
    /// Use the observation's file ID, including the explicit legacy `None -> Some` bootstrap.
    UseObservation,
    /// Keep the existing file ID when the current observation could not provide one.
    KeepExisting,
}

/// One atomic catalogue action selected for an observation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconciliationAction {
    /// Exact path preserved the asset and location.
    Unchanged {
        location_id: LocationId,
        asset_id: AssetId,
        file_id: FileIdDisposition,
    },
    /// A unique file-ID match moved an existing location.
    Rename {
        location_id: LocationId,
        asset_id: AssetId,
    },
    /// A unique file-ID match moved onto an exact path occupied by a different file.
    ///
    /// The moved location is preserved. The displaced location is stale only when no other
    /// action reserves it, which also permits deterministic swaps.
    DisplacedRename {
        displaced_location_id: LocationId,
        displaced_asset_id: AssetId,
        location_id: LocationId,
        asset_id: AssetId,
    },
    /// The exact path now contains another file. Its location is always newly allocated.
    Replacement {
        previous_location_id: LocationId,
        previous_asset_id: AssetId,
        asset: AssetTarget,
    },
    /// A new path shares the selected asset but receives a distinct location UUID.
    Hardlink { asset: AssetTarget },
    /// A genuinely new file receives a new location and the asset selected by its opaque token.
    New { asset: NewAssetToken },
}

/// Decision for one observation. The path key is the stable join back to staged payload data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedObservation {
    /// Exact observed native path used to join staged metadata during application.
    pub path_key: PathKey,
    /// Atomic catalogue decision for this observation.
    pub action: ReconciliationAction,
}

/// Auditable linear-work counters. They do not contain timings or platform state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannerStats {
    /// Number of persisted locations inspected.
    pub existing_location_count: usize,
    /// Number of staged observations inspected.
    pub observation_count: usize,
    /// Deterministic upper-bound counter incremented by each linear traversal.
    pub work_units: usize,
}

/// Complete plan to apply in one catalogue transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconciliationPlan {
    /// Exactly one decision per observation, in input order.
    pub observations: Vec<PlannedObservation>,
    /// Existing locations not preserved by an unchanged or rename decision, in input order.
    pub stale_locations: Vec<LocationId>,
    /// Auditable input and work counters.
    pub stats: PlannerStats,
}

/// A malformed or ambiguous snapshot that must not be applied partially.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconciliationError {
    /// Two persisted rows claim one exact path.
    DuplicateExistingPath { first: LocationId, second: LocationId },
    /// One persistent location identifier appears more than once in the input.
    DuplicateLocationId { location_id: LocationId },
    /// Two staged rows claim one exact path.
    DuplicateObservationPath,
    /// A partial snapshot observed a different file at an occupied exact path.
    UnsafeSnapshotReplacement { location_id: LocationId },
    /// The remaining file-ID group cannot be mapped without guessing.
    AmbiguousReconciliation {
        existing_location_count: usize,
        observation_count: usize,
        distinct_asset_count: usize,
    },
}

impl fmt::Display for ReconciliationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateExistingPath { .. } => {
                formatter.write_str("multiple existing locations claim one native path")
            }
            Self::DuplicateLocationId { .. } => {
                formatter.write_str("one location identifier appears multiple times")
            }
            Self::DuplicateObservationPath => {
                formatter.write_str("multiple observations claim one native path")
            }
            Self::UnsafeSnapshotReplacement { .. } => {
                formatter.write_str("an unsafe snapshot cannot reconcile an exact-path replacement")
            }
            Self::AmbiguousReconciliation {
                existing_location_count,
                observation_count,
                distinct_asset_count,
            } => write!(
                formatter,
                "ambiguous native file identity: {existing_location_count} existing locations, {observation_count} observations, {distinct_asset_count} assets"
            ),
        }
    }
}

impl std::error::Error for ReconciliationError {}

#[derive(Debug, Default)]
struct FileGroup {
    existing_indices: Vec<usize>,
    asset_ids: HashSet<AssetId>,
    observation_count: usize,
}

struct PreparedInput {
    existing_by_path: HashMap<PathKey, usize>,
    file_groups: HashMap<FileIdKey, FileGroup>,
    work_units: usize,
}

fn prepare_input(
    existing: &[ExistingLocation],
    observations: &[Observation],
) -> Result<PreparedInput, ReconciliationError> {
    let mut prepared = PreparedInput {
        existing_by_path: HashMap::with_capacity(existing.len()),
        file_groups: HashMap::new(),
        work_units: 0,
    };
    let mut location_ids = HashSet::with_capacity(existing.len());
    for (index, location) in existing.iter().enumerate() {
        prepared.work_units = prepared.work_units.saturating_add(1);
        if !location_ids.insert(location.location_id) {
            return Err(ReconciliationError::DuplicateLocationId {
                location_id: location.location_id,
            });
        }
        if let Some(path_key) = &location.path_key
            && let Some(previous) = prepared.existing_by_path.insert(path_key.clone(), index)
        {
            return Err(ReconciliationError::DuplicateExistingPath {
                first: existing[previous].location_id,
                second: location.location_id,
            });
        }
        if let Some(file_id_key) = &location.file_id_key {
            let group = prepared.file_groups.entry(file_id_key.clone()).or_default();
            group.existing_indices.push(index);
            group.asset_ids.insert(location.asset_id);
        }
    }

    validate_observations(observations, &mut prepared)?;
    Ok(prepared)
}

fn validate_observations(
    observations: &[Observation],
    prepared: &mut PreparedInput,
) -> Result<(), ReconciliationError> {
    let mut observation_paths = HashSet::with_capacity(observations.len());
    let mut observed_file_order = Vec::<FileIdKey>::new();
    let mut observed_file_ids = HashSet::<FileIdKey>::new();
    for observation in observations {
        prepared.work_units = prepared.work_units.saturating_add(1);
        if !observation_paths.insert(observation.path_key.clone()) {
            return Err(ReconciliationError::DuplicateObservationPath);
        }
        if let Some(file_id_key) = &observation.file_id_key {
            if observed_file_ids.insert(file_id_key.clone()) {
                observed_file_order.push(file_id_key.clone());
            }
            prepared
                .file_groups
                .entry(file_id_key.clone())
                .or_default()
                .observation_count += 1;
        }
    }

    for file_id_key in observed_file_order {
        prepared.work_units = prepared.work_units.saturating_add(1);
        let Some(group) = prepared.file_groups.get(&file_id_key) else {
            continue;
        };
        if group.asset_ids.len() > 1 {
            return Err(ReconciliationError::AmbiguousReconciliation {
                existing_location_count: group.existing_indices.len(),
                observation_count: group.observation_count,
                distinct_asset_count: group.asset_ids.len(),
            });
        }
    }
    Ok(())
}

struct Planner<'a> {
    existing: &'a [ExistingLocation],
    observations: &'a [Observation],
    existing_by_path: HashMap<PathKey, usize>,
    file_groups: HashMap<FileIdKey, FileGroup>,
    reserved_existing: Vec<bool>,
    actions: Vec<Option<ReconciliationAction>>,
    target_by_observed_file: HashMap<FileIdKey, AssetTarget>,
    work_units: usize,
}

impl<'a> Planner<'a> {
    fn new(
        existing: &'a [ExistingLocation],
        observations: &'a [Observation],
        prepared: PreparedInput,
    ) -> Self {
        Self {
            existing,
            observations,
            existing_by_path: prepared.existing_by_path,
            file_groups: prepared.file_groups,
            reserved_existing: vec![false; existing.len()],
            actions: vec![None; observations.len()],
            target_by_observed_file: HashMap::new(),
            work_units: prepared.work_units,
        }
    }

    fn reserve_exact_paths(&mut self) {
        for (observation_index, observation) in self.observations.iter().enumerate() {
            self.work_units = self.work_units.saturating_add(1);
            let Some(existing_index) = self.existing_by_path.get(&observation.path_key).copied() else {
                continue;
            };
            let location = &self.existing[existing_index];
            if is_replacement(location, observation) {
                continue;
            }

            self.reserved_existing[existing_index] = true;
            if let Some(file_id_key) = &observation.file_id_key {
                self.target_by_observed_file
                    .entry(file_id_key.clone())
                    .or_insert(AssetTarget::Existing(location.asset_id));
            }
            let file_id = if location.file_id_key.is_some() && observation.file_id_key.is_none() {
                FileIdDisposition::KeepExisting
            } else {
                FileIdDisposition::UseObservation
            };
            self.actions[observation_index] = Some(ReconciliationAction::Unchanged {
                location_id: location.location_id,
                asset_id: location.asset_id,
                file_id,
            });
        }
    }

    fn collect_unmatched_groups(&mut self) -> Vec<(FileIdKey, Vec<usize>)> {
        let mut groups = Vec::<(FileIdKey, Vec<usize>)>::new();
        let mut group_by_file = HashMap::<FileIdKey, usize>::new();
        for (index, observation) in self.observations.iter().enumerate() {
            self.work_units = self.work_units.saturating_add(1);
            if self.actions[index].is_none()
                && let Some(file_id_key) = &observation.file_id_key
            {
                let group_index = *group_by_file.entry(file_id_key.clone()).or_insert_with(|| {
                    groups.push((file_id_key.clone(), Vec::new()));
                    groups.len().saturating_sub(1)
                });
                groups[group_index].1.push(index);
            }
        }
        groups
    }

    fn reconcile_file_groups(
        &mut self,
        groups: Vec<(FileIdKey, Vec<usize>)>,
    ) -> Result<(), ReconciliationError> {
        for (file_id_key, observation_indices) in groups {
            self.reconcile_file_group(file_id_key, observation_indices)?;
        }
        Ok(())
    }

    fn reconcile_file_group(
        &mut self,
        file_id_key: FileIdKey,
        observation_indices: Vec<usize>,
    ) -> Result<(), ReconciliationError> {
        self.work_units = self.work_units.saturating_add(observation_indices.len());
        let group = self.file_groups.get(&file_id_key);
        let unmatched_existing = group.map_or_else(Vec::new, |group| {
            group
                .existing_indices
                .iter()
                .copied()
                .filter(|index| !self.reserved_existing[*index])
                .collect::<Vec<_>>()
        });
        self.work_units = self
            .work_units
            .saturating_add(group.map_or(0, |group| group.existing_indices.len()));

        if unmatched_existing.len() > 1 {
            return Err(ReconciliationError::AmbiguousReconciliation {
                existing_location_count: unmatched_existing.len(),
                observation_count: observation_indices.len(),
                distinct_asset_count: group.map_or(0, |group| group.asset_ids.len()),
            });
        }
        if unmatched_existing.len() == 1 && observation_indices.len() == 1 {
            let existing_index = unmatched_existing[0];
            let location = &self.existing[existing_index];
            self.reserved_existing[existing_index] = true;
            self.target_by_observed_file
                .insert(file_id_key, AssetTarget::Existing(location.asset_id));
            let observation_index = observation_indices[0];
            self.actions[observation_index] = if let Some((displaced_location_id, displaced_asset_id)) =
                self.replacement_at(observation_index)
            {
                Some(ReconciliationAction::DisplacedRename {
                    displaced_location_id,
                    displaced_asset_id,
                    location_id: location.location_id,
                    asset_id: location.asset_id,
                })
            } else {
                Some(ReconciliationAction::Rename {
                    location_id: location.location_id,
                    asset_id: location.asset_id,
                })
            };
            return Ok(());
        }
        if let Some(target) = self.target_by_observed_file.get(&file_id_key).cloned() {
            self.assign_new_locations_to_existing_asset(&observation_indices, &target);
            return Ok(());
        }
        if !unmatched_existing.is_empty() {
            return Err(ReconciliationError::AmbiguousReconciliation {
                existing_location_count: unmatched_existing.len(),
                observation_count: observation_indices.len(),
                distinct_asset_count: group.map_or(0, |group| group.asset_ids.len()),
            });
        }

        let token = NewAssetToken::FileId(file_id_key);
        for observation_index in observation_indices {
            self.actions[observation_index] = if let Some((previous_location_id, previous_asset_id)) =
                self.replacement_at(observation_index)
            {
                Some(ReconciliationAction::Replacement {
                    previous_location_id,
                    previous_asset_id,
                    asset: AssetTarget::New(token.clone()),
                })
            } else {
                Some(ReconciliationAction::New { asset: token.clone() })
            };
        }
        Ok(())
    }

    fn assign_new_locations_to_existing_asset(
        &mut self,
        observation_indices: &[usize],
        target: &AssetTarget,
    ) {
        for &observation_index in observation_indices {
            self.actions[observation_index] = if let Some((previous_location_id, previous_asset_id)) =
                self.replacement_at(observation_index)
            {
                Some(ReconciliationAction::Replacement {
                    previous_location_id,
                    previous_asset_id,
                    asset: target.clone(),
                })
            } else {
                Some(ReconciliationAction::Hardlink {
                    asset: target.clone(),
                })
            };
        }
    }

    fn replacement_at(&self, observation_index: usize) -> Option<(LocationId, AssetId)> {
        let observation = &self.observations[observation_index];
        let existing_index = self.existing_by_path.get(&observation.path_key).copied()?;
        let location = &self.existing[existing_index];
        is_replacement(location, observation).then_some((location.location_id, location.asset_id))
    }

    fn assign_path_only_observations(&mut self) {
        for (index, observation) in self.observations.iter().enumerate() {
            self.work_units = self.work_units.saturating_add(1);
            if self.actions[index].is_none() {
                self.actions[index] = Some(ReconciliationAction::New {
                    asset: NewAssetToken::Path(observation.path_key.clone()),
                });
            }
        }
    }

    fn finish(mut self) -> Result<ReconciliationPlan, ReconciliationError> {
        let mut planned_observations = Vec::with_capacity(self.observations.len());
        for (observation, action) in self.observations.iter().zip(self.actions) {
            self.work_units = self.work_units.saturating_add(1);
            let Some(action) = action else {
                return Err(ReconciliationError::AmbiguousReconciliation {
                    existing_location_count: 0,
                    observation_count: 1,
                    distinct_asset_count: 0,
                });
            };
            planned_observations.push(PlannedObservation {
                path_key: observation.path_key.clone(),
                action,
            });
        }
        let stale_locations = self
            .existing
            .iter()
            .zip(&self.reserved_existing)
            .filter_map(|(location, reserved)| (!reserved).then_some(location.location_id))
            .collect();
        self.work_units = self.work_units.saturating_add(self.existing.len());

        Ok(ReconciliationPlan {
            observations: planned_observations,
            stale_locations,
            stats: PlannerStats {
                existing_location_count: self.existing.len(),
                observation_count: self.observations.len(),
                work_units: self.work_units,
            },
        })
    }
}

fn is_replacement(location: &ExistingLocation, observation: &Observation) -> bool {
    matches!(
        (&location.file_id_key, &observation.file_id_key),
        (Some(previous), Some(current)) if previous != current
    )
}

/// Builds a complete reconciliation plan with expected O(n) time and O(n) auxiliary memory.
///
/// Exact paths are reserved before file IDs. The function never performs I/O, generates IDs,
/// mutates its inputs, or returns a partial plan on ambiguity.
///
/// # Errors
///
/// Returns [`ReconciliationError`] for duplicate exact paths or locations, file IDs already
/// attached to several assets, and remaining file-ID groups that require an arbitrary pairing.
pub fn plan_reconciliation(
    existing: &[ExistingLocation],
    observations: &[Observation],
) -> Result<ReconciliationPlan, ReconciliationError> {
    let prepared = prepare_input(existing, observations)?;
    let mut planner = Planner::new(existing, observations, prepared);
    planner.reserve_exact_paths();
    let groups = planner.collect_unmatched_groups();
    planner.reconcile_file_groups(groups)?;
    planner.assign_path_only_observations();
    planner.finish()
}

struct ConservativePlanner<'a> {
    existing: &'a [ExistingLocation],
    observations: &'a [Observation],
    existing_by_path: HashMap<PathKey, usize>,
    file_groups: HashMap<FileIdKey, FileGroup>,
    actions: Vec<Option<ReconciliationAction>>,
    work_units: usize,
}

impl<'a> ConservativePlanner<'a> {
    fn new(
        existing: &'a [ExistingLocation],
        observations: &'a [Observation],
        prepared: PreparedInput,
    ) -> Self {
        Self {
            existing,
            observations,
            existing_by_path: prepared.existing_by_path,
            file_groups: prepared.file_groups,
            actions: vec![None; observations.len()],
            work_units: prepared.work_units,
        }
    }

    fn preserve_exact_paths(&mut self) -> Result<(), ReconciliationError> {
        for (index, observation) in self.observations.iter().enumerate() {
            self.work_units = self.work_units.saturating_add(1);
            let Some(existing_index) = self.existing_by_path.get(&observation.path_key).copied() else {
                continue;
            };
            let location = &self.existing[existing_index];
            if is_replacement(location, observation) {
                return Err(ReconciliationError::UnsafeSnapshotReplacement {
                    location_id: location.location_id,
                });
            }
            if let Some(file_id_key) = &observation.file_id_key {
                let group = self.file_groups.entry(file_id_key.clone()).or_default();
                group.asset_ids.insert(location.asset_id);
                if group.asset_ids.len() > 1 {
                    return Err(ReconciliationError::AmbiguousReconciliation {
                        existing_location_count: group.existing_indices.len().saturating_add(1),
                        observation_count: group.observation_count,
                        distinct_asset_count: group.asset_ids.len(),
                    });
                }
            }
            let file_id = if location.file_id_key.is_some() && observation.file_id_key.is_none() {
                FileIdDisposition::KeepExisting
            } else {
                FileIdDisposition::UseObservation
            };
            self.actions[index] = Some(ReconciliationAction::Unchanged {
                location_id: location.location_id,
                asset_id: location.asset_id,
                file_id,
            });
        }
        Ok(())
    }

    fn add_new_paths(&mut self) -> Result<(), ReconciliationError> {
        for (index, observation) in self.observations.iter().enumerate() {
            self.work_units = self.work_units.saturating_add(1);
            if self.actions[index].is_some() {
                continue;
            }
            self.actions[index] = Some(match &observation.file_id_key {
                Some(file_id_key) => self.action_for_file_id(file_id_key)?,
                None => ReconciliationAction::New {
                    asset: NewAssetToken::Path(observation.path_key.clone()),
                },
            });
        }
        Ok(())
    }

    fn action_for_file_id(
        &self,
        file_id_key: &FileIdKey,
    ) -> Result<ReconciliationAction, ReconciliationError> {
        let group = self.file_groups.get(file_id_key);
        let distinct_asset_count = group.map_or(0, |group| group.asset_ids.len());
        if distinct_asset_count > 1 {
            return Err(ReconciliationError::AmbiguousReconciliation {
                existing_location_count: group.map_or(0, |group| group.existing_indices.len()),
                observation_count: group.map_or(0, |group| group.observation_count),
                distinct_asset_count,
            });
        }
        Ok(group
            .and_then(|group| group.asset_ids.iter().next().copied())
            .map_or_else(
                || ReconciliationAction::New {
                    asset: NewAssetToken::FileId(file_id_key.clone()),
                },
                |asset_id| ReconciliationAction::Hardlink {
                    asset: AssetTarget::Existing(asset_id),
                },
            ))
    }

    fn finish(mut self) -> Result<ReconciliationPlan, ReconciliationError> {
        let mut planned = Vec::with_capacity(self.observations.len());
        for (observation, action) in self.observations.iter().zip(self.actions) {
            self.work_units = self.work_units.saturating_add(1);
            let Some(action) = action else {
                return Err(ReconciliationError::AmbiguousReconciliation {
                    existing_location_count: 0,
                    observation_count: 1,
                    distinct_asset_count: 0,
                });
            };
            planned.push(PlannedObservation {
                path_key: observation.path_key.clone(),
                action,
            });
        }
        Ok(ReconciliationPlan {
            observations: planned,
            stale_locations: Vec::new(),
            stats: PlannerStats {
                existing_location_count: self.existing.len(),
                observation_count: self.observations.len(),
                work_units: self.work_units,
            },
        })
    }
}

/// Builds a conservative merge plan for an incomplete or otherwise unsafe snapshot.
///
/// Existing locations are never consumed or marked stale. Exact non-replacements are preserved,
/// new paths may join one unambiguous existing asset as hardlinks, and unknown identities create
/// new assets. Exact-path replacements fail closed because absence outside the partial snapshot
/// cannot prove a rename or removal.
///
/// # Errors
///
/// Returns [`ReconciliationError`] for malformed input, ambiguous file identities, or an exact
/// path whose two present file IDs differ.
pub fn plan_conservative_merge(
    existing: &[ExistingLocation],
    observations: &[Observation],
) -> Result<ReconciliationPlan, ReconciliationError> {
    let prepared = prepare_input(existing, observations)?;
    let mut planner = ConservativePlanner::new(existing, observations, prepared);
    planner.preserve_exact_paths()?;
    planner.add_new_paths()?;
    planner.finish()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{
        AssetId, AssetTarget, ExistingLocation, FileIdDisposition, FileIdKey, LocationId, NewAssetToken,
        Observation, PathKey, ReconciliationAction, ReconciliationError, plan_conservative_merge,
        plan_reconciliation,
    };

    fn asset(value: u128) -> AssetId {
        AssetId::from_bytes(value.to_be_bytes())
    }

    fn location(value: u128) -> LocationId {
        LocationId::from_bytes(value.to_be_bytes())
    }

    fn path(value: &str) -> Result<PathKey, Box<dyn std::error::Error>> {
        Ok(PathKey::new(value.as_bytes().to_vec())?)
    }

    fn file(value: &str) -> Result<FileIdKey, Box<dyn std::error::Error>> {
        Ok(FileIdKey::new(value.as_bytes().to_vec())?)
    }

    fn existing(
        location_id: u128,
        asset_id: u128,
        path_key: Option<PathKey>,
        file_id_key: Option<FileIdKey>,
    ) -> ExistingLocation {
        ExistingLocation {
            location_id: location(location_id),
            asset_id: asset(asset_id),
            path_key,
            file_id_key,
        }
    }

    fn observation(path_key: PathKey, file_id_key: Option<FileIdKey>) -> Observation {
        Observation {
            path_key,
            file_id_key,
        }
    }

    fn actions_by_path(plan: &super::ReconciliationPlan) -> BTreeMap<Vec<u8>, ReconciliationAction> {
        plan.observations
            .iter()
            .map(|decision| (decision.path_key.as_bytes().to_vec(), decision.action.clone()))
            .collect()
    }

    #[test]
    fn unchanged_equal_identity_preserves_both_ids() -> Result<(), Box<dyn std::error::Error>> {
        let path_key = path("same")?;
        let file_id = file("file-a")?;
        let plan = plan_reconciliation(
            &[existing(1, 10, Some(path_key.clone()), Some(file_id.clone()))],
            &[observation(path_key, Some(file_id))],
        )?;
        assert_eq!(
            plan.observations[0].action,
            ReconciliationAction::Unchanged {
                location_id: location(1),
                asset_id: asset(10),
                file_id: FileIdDisposition::UseObservation,
            }
        );
        assert_eq!(plan.stale_locations, [] as [LocationId; 0]);
        Ok(())
    }

    #[test]
    fn exact_path_bootstraps_legacy_file_id_but_does_not_erase_one() -> Result<(), Box<dyn std::error::Error>>
    {
        let bootstrapped_path = path("bootstrap")?;
        let retained_path = path("retain")?;
        let observed_file = file("observed")?;
        let retained_file = file("retained")?;
        let plan = plan_reconciliation(
            &[
                existing(1, 10, Some(bootstrapped_path.clone()), None),
                existing(2, 20, Some(retained_path.clone()), Some(retained_file)),
            ],
            &[
                observation(bootstrapped_path, Some(observed_file)),
                observation(retained_path, None),
            ],
        )?;
        assert!(matches!(
            plan.observations[0].action,
            ReconciliationAction::Unchanged {
                file_id: FileIdDisposition::UseObservation,
                ..
            }
        ));
        assert!(matches!(
            plan.observations[1].action,
            ReconciliationAction::Unchanged {
                file_id: FileIdDisposition::KeepExisting,
                ..
            }
        ));
        Ok(())
    }

    #[test]
    fn rename_and_case_only_rename_preserve_ids() -> Result<(), Box<dyn std::error::Error>> {
        let file_a = file("file-a")?;
        let file_b = file("file-b")?;
        let plan = plan_reconciliation(
            &[
                existing(1, 10, Some(path("old")?), Some(file_a.clone())),
                existing(2, 20, Some(path("Photo.JPG")?), Some(file_b.clone())),
            ],
            &[
                observation(path("new")?, Some(file_a)),
                observation(path("photo.jpg")?, Some(file_b)),
            ],
        )?;
        assert_eq!(
            plan.observations[0].action,
            ReconciliationAction::Rename {
                location_id: location(1),
                asset_id: asset(10),
            }
        );
        assert_eq!(
            plan.observations[1].action,
            ReconciliationAction::Rename {
                location_id: location(2),
                asset_id: asset(20),
            }
        );
        assert_eq!(plan.stale_locations, [] as [LocationId; 0]);
        Ok(())
    }

    #[test]
    fn replacement_separates_ids_even_when_other_metadata_could_match()
    -> Result<(), Box<dyn std::error::Error>> {
        let path_key = path("same-path")?;
        let new_file = file("new-file")?;
        let plan = plan_reconciliation(
            &[existing(1, 10, Some(path_key.clone()), Some(file("old-file")?))],
            &[observation(path_key, Some(new_file.clone()))],
        )?;
        assert_eq!(
            plan.observations[0].action,
            ReconciliationAction::Replacement {
                previous_location_id: location(1),
                previous_asset_id: asset(10),
                asset: AssetTarget::New(NewAssetToken::FileId(new_file)),
            }
        );
        assert_eq!(plan.stale_locations, [location(1)]);
        Ok(())
    }

    #[test]
    fn replacement_path_preserves_unique_incoming_location_as_displaced_rename()
    -> Result<(), Box<dyn std::error::Error>> {
        let file_a = file("file-a")?;
        let file_b = file("file-b")?;
        let existing_a = existing(1, 10, Some(path("x")?), Some(file_a));
        let existing_b = existing(2, 20, Some(path("y")?), Some(file_b.clone()));
        let observed = observation(path("x")?, Some(file_b));

        let plan = plan_reconciliation(
            &[existing_a.clone(), existing_b.clone()],
            std::slice::from_ref(&observed),
        )?;
        let reordered = plan_reconciliation(&[existing_b, existing_a], &[observed])?;
        let expected = ReconciliationAction::DisplacedRename {
            displaced_location_id: location(1),
            displaced_asset_id: asset(10),
            location_id: location(2),
            asset_id: asset(20),
        };

        assert_eq!(plan.observations[0].action, expected);
        assert_eq!(actions_by_path(&plan), actions_by_path(&reordered));
        assert_eq!(plan.stale_locations, [location(1)]);
        assert_eq!(reordered.stale_locations, [location(1)]);
        Ok(())
    }

    #[test]
    fn two_file_swap_preserves_both_locations_independent_of_observation_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let file_a = file("file-a")?;
        let file_b = file("file-b")?;
        let existing_locations = [
            existing(1, 10, Some(path("x")?), Some(file_a.clone())),
            existing(2, 20, Some(path("y")?), Some(file_b.clone())),
        ];
        let at_x = observation(path("x")?, Some(file_b));
        let at_y = observation(path("y")?, Some(file_a));

        let first = plan_reconciliation(&existing_locations, &[at_x.clone(), at_y.clone()])?;
        let second = plan_reconciliation(&existing_locations, &[at_y, at_x])?;

        assert_eq!(actions_by_path(&first), actions_by_path(&second));
        assert_eq!(first.stale_locations, [] as [LocationId; 0]);
        assert_eq!(second.stale_locations, [] as [LocationId; 0]);
        assert!(
            first
                .observations
                .iter()
                .all(|decision| matches!(decision.action, ReconciliationAction::DisplacedRename { .. }))
        );
        Ok(())
    }

    #[test]
    fn replacement_file_with_reserved_exact_match_adds_hardlink_location()
    -> Result<(), Box<dyn std::error::Error>> {
        let file_a = file("file-a")?;
        let file_b = file("file-b")?;
        let path_y = path("y")?;
        let plan = plan_reconciliation(
            &[
                existing(1, 10, Some(path("x")?), Some(file_a)),
                existing(2, 20, Some(path_y.clone()), Some(file_b.clone())),
            ],
            &[
                observation(path("x")?, Some(file_b.clone())),
                observation(path_y, Some(file_b)),
            ],
        )?;

        assert_eq!(
            plan.observations[0].action,
            ReconciliationAction::Replacement {
                previous_location_id: location(1),
                previous_asset_id: asset(10),
                asset: AssetTarget::Existing(asset(20)),
            }
        );
        assert!(matches!(
            plan.observations[1].action,
            ReconciliationAction::Unchanged {
                location_id,
                asset_id,
                ..
            } if location_id == location(2) && asset_id == asset(20)
        ));
        assert_eq!(plan.stale_locations, [location(1)]);
        Ok(())
    }

    #[test]
    fn replacement_file_with_multiple_unreserved_locations_fails_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        let file_b = file("file-b")?;
        let error = plan_reconciliation(
            &[
                existing(1, 10, Some(path("x")?), Some(file("file-a")?)),
                existing(2, 20, Some(path("old-b-1")?), Some(file_b.clone())),
                existing(3, 20, Some(path("old-b-2")?), Some(file_b.clone())),
            ],
            &[observation(path("x")?, Some(file_b))],
        )
        .err()
        .ok_or("ambiguous replacement unexpectedly succeeded")?;
        assert_eq!(
            error,
            ReconciliationError::AmbiguousReconciliation {
                existing_location_count: 2,
                observation_count: 1,
                distinct_asset_count: 1,
            }
        );
        Ok(())
    }

    #[test]
    fn reserved_exact_match_does_not_hide_multiple_unreserved_locations()
    -> Result<(), Box<dyn std::error::Error>> {
        let file_b = file("file-b")?;
        let exact_path = path("exact-b")?;
        let error = plan_reconciliation(
            &[
                existing(1, 10, Some(path("x")?), Some(file("file-a")?)),
                existing(2, 20, Some(exact_path.clone()), Some(file_b.clone())),
                existing(3, 20, Some(path("old-b-1")?), Some(file_b.clone())),
                existing(4, 20, Some(path("old-b-2")?), Some(file_b.clone())),
            ],
            &[
                observation(path("x")?, Some(file_b.clone())),
                observation(exact_path, Some(file_b)),
            ],
        )
        .err()
        .ok_or("reserved exact match hid ambiguous old locations")?;
        assert_eq!(
            error,
            ReconciliationError::AmbiguousReconciliation {
                existing_location_count: 2,
                observation_count: 1,
                distinct_asset_count: 1,
            }
        );
        Ok(())
    }

    #[test]
    fn replacement_and_new_path_for_one_unreserved_location_fail_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        let file_b = file("file-b")?;
        let error = plan_reconciliation(
            &[
                existing(1, 10, Some(path("x")?), Some(file("file-a")?)),
                existing(2, 20, Some(path("old-b")?), Some(file_b.clone())),
            ],
            &[
                observation(path("x")?, Some(file_b.clone())),
                observation(path("new-b-hardlink")?, Some(file_b)),
            ],
        )
        .err()
        .ok_or("one-to-many replacement unexpectedly succeeded")?;
        assert_eq!(
            error,
            ReconciliationError::AmbiguousReconciliation {
                existing_location_count: 1,
                observation_count: 2,
                distinct_asset_count: 1,
            }
        );
        Ok(())
    }

    #[test]
    fn displaced_file_can_rename_while_replacement_occupies_its_old_path()
    -> Result<(), Box<dyn std::error::Error>> {
        let file_a = file("file-a")?;
        let file_b = file("file-b")?;
        let old_path = path("old")?;
        let plan = plan_reconciliation(
            &[existing(1, 10, Some(old_path.clone()), Some(file_a.clone()))],
            &[
                observation(old_path, Some(file_b.clone())),
                observation(path("moved")?, Some(file_a)),
            ],
        )?;
        assert!(matches!(
            plan.observations[0].action,
            ReconciliationAction::Replacement {
                asset: AssetTarget::New(NewAssetToken::FileId(ref value)),
                ..
            } if value == &file_b
        ));
        assert_eq!(
            plan.observations[1].action,
            ReconciliationAction::Rename {
                location_id: location(1),
                asset_id: asset(10),
            }
        );
        assert_eq!(plan.stale_locations, [] as [LocationId; 0]);
        Ok(())
    }

    #[test]
    fn hardlink_add_remove_and_single_rename_keep_locations_distinct()
    -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared")?;
        let first_path = path("first")?;
        let second_path = path("second")?;
        let added_path = path("added")?;
        let add_plan = plan_reconciliation(
            &[existing(1, 10, Some(first_path.clone()), Some(shared.clone()))],
            &[
                observation(first_path.clone(), Some(shared.clone())),
                observation(added_path, Some(shared.clone())),
            ],
        )?;
        assert!(matches!(
            add_plan.observations[1].action,
            ReconciliationAction::Hardlink {
                asset: AssetTarget::Existing(id)
            } if id == asset(10)
        ));

        let remove_plan = plan_reconciliation(
            &[
                existing(1, 10, Some(first_path.clone()), Some(shared.clone())),
                existing(2, 10, Some(second_path.clone()), Some(shared.clone())),
            ],
            &[observation(first_path.clone(), Some(shared.clone()))],
        )?;
        assert_eq!(remove_plan.stale_locations, [location(2)]);

        let rename_plan = plan_reconciliation(
            &[
                existing(1, 10, Some(first_path.clone()), Some(shared.clone())),
                existing(2, 10, Some(second_path), Some(shared.clone())),
            ],
            &[
                observation(first_path, Some(shared.clone())),
                observation(path("renamed-second")?, Some(shared)),
            ],
        )?;
        assert_eq!(
            rename_plan.observations[1].action,
            ReconciliationAction::Rename {
                location_id: location(2),
                asset_id: asset(10),
            }
        );
        assert_eq!(rename_plan.stale_locations, [] as [LocationId; 0]);
        Ok(())
    }

    #[test]
    fn unseen_hardlinks_share_one_new_asset_token() -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared-new")?;
        let plan = plan_reconciliation(
            &[],
            &[
                observation(path("first")?, Some(shared.clone())),
                observation(path("second")?, Some(shared.clone())),
            ],
        )?;
        let expected = NewAssetToken::FileId(shared);
        assert!(plan.observations.iter().all(|decision| {
            decision.action
                == ReconciliationAction::New {
                    asset: expected.clone(),
                }
        }));
        Ok(())
    }

    #[test]
    fn changed_path_without_file_id_is_new_and_old_is_stale() -> Result<(), Box<dyn std::error::Error>> {
        let new_path = path("new")?;
        let plan = plan_reconciliation(
            &[existing(1, 10, Some(path("old")?), None)],
            &[observation(new_path.clone(), None)],
        )?;
        assert_eq!(
            plan.observations[0].action,
            ReconciliationAction::New {
                asset: NewAssetToken::Path(new_path),
            }
        );
        assert_eq!(plan.stale_locations, [location(1)]);
        Ok(())
    }

    #[test]
    fn many_to_many_file_identity_fails_closed() -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared")?;
        let error = plan_reconciliation(
            &[
                existing(1, 10, Some(path("old-a")?), Some(shared.clone())),
                existing(2, 10, Some(path("old-b")?), Some(shared.clone())),
            ],
            &[
                observation(path("new-a")?, Some(shared.clone())),
                observation(path("new-b")?, Some(shared)),
            ],
        )
        .err()
        .ok_or("many-to-many reconciliation unexpectedly succeeded")?;
        assert_eq!(
            error,
            ReconciliationError::AmbiguousReconciliation {
                existing_location_count: 2,
                observation_count: 2,
                distinct_asset_count: 1,
            }
        );
        Ok(())
    }

    #[test]
    fn one_file_id_attached_to_several_assets_fails_closed() -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared")?;
        let error = plan_reconciliation(
            &[
                existing(1, 10, Some(path("first")?), Some(shared.clone())),
                existing(2, 20, Some(path("second")?), Some(shared.clone())),
            ],
            &[observation(path("first")?, Some(shared))],
        )
        .err()
        .ok_or("multi-asset file identity unexpectedly succeeded")?;
        assert!(matches!(
            error,
            ReconciliationError::AmbiguousReconciliation {
                distinct_asset_count: 2,
                ..
            }
        ));
        Ok(())
    }

    #[test]
    fn one_to_many_unmatched_identity_fails_closed() -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared")?;
        let error = plan_reconciliation(
            &[existing(1, 10, Some(path("old")?), Some(shared.clone()))],
            &[
                observation(path("new-a")?, Some(shared.clone())),
                observation(path("new-b")?, Some(shared)),
            ],
        )
        .err()
        .ok_or("one-to-many reconciliation unexpectedly succeeded")?;
        assert_eq!(
            error,
            ReconciliationError::AmbiguousReconciliation {
                existing_location_count: 1,
                observation_count: 2,
                distinct_asset_count: 1,
            }
        );
        Ok(())
    }

    #[test]
    fn unresolved_legacy_path_can_rename_by_unique_file_id() -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared")?;
        let plan = plan_reconciliation(
            &[existing(1, 10, None, Some(shared.clone()))],
            &[observation(path("resolved")?, Some(shared))],
        )?;
        assert_eq!(
            plan.observations[0].action,
            ReconciliationAction::Rename {
                location_id: location(1),
                asset_id: asset(10),
            }
        );
        assert_eq!(plan.stale_locations, [] as [LocationId; 0]);
        Ok(())
    }

    #[test]
    fn successful_decisions_do_not_depend_on_input_order() -> Result<(), Box<dyn std::error::Error>> {
        let file_a = file("file-a")?;
        let file_b = file("file-b")?;
        let old_a = existing(1, 10, Some(path("old-a")?), Some(file_a.clone()));
        let fixed_b = existing(2, 20, Some(path("fixed-b")?), Some(file_b.clone()));
        let renamed_a = observation(path("renamed-a")?, Some(file_a));
        let unchanged_b = observation(path("fixed-b")?, Some(file_b.clone()));
        let hardlink_b = observation(path("hardlink-b")?, Some(file_b));

        let first = plan_reconciliation(
            &[old_a.clone(), fixed_b.clone()],
            &[renamed_a.clone(), unchanged_b.clone(), hardlink_b.clone()],
        )?;
        let second = plan_reconciliation(&[fixed_b, old_a], &[hardlink_b, unchanged_b, renamed_a])?;

        assert_eq!(actions_by_path(&first), actions_by_path(&second));
        assert_eq!(first.stale_locations, second.stale_locations);
        Ok(())
    }

    #[test]
    fn opaque_keys_reject_empty_values_and_redact_bytes() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            PathKey::new(Vec::<u8>::new()),
            Err(super::ReconciliationInputError::EmptyPathKey)
        );
        assert_eq!(
            FileIdKey::new(Vec::<u8>::new()),
            Err(super::ReconciliationInputError::EmptyFileIdKey)
        );
        let secret_path = path("private/name.jpg")?;
        let rendered = format!("{secret_path:?}");
        assert!(rendered.contains("byte_len"));
        assert!(!rendered.contains("private"));
        Ok(())
    }

    #[test]
    fn conservative_merge_preserves_exact_match_without_marking_unseen_stale()
    -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared")?;
        let exact_path = path("exact")?;
        let plan = plan_conservative_merge(
            &[
                existing(1, 10, Some(exact_path.clone()), Some(shared.clone())),
                existing(2, 20, Some(path("unseen")?), Some(file("unseen-file")?)),
            ],
            &[observation(exact_path, Some(shared))],
        )?;

        assert_eq!(
            plan.observations[0].action,
            ReconciliationAction::Unchanged {
                location_id: location(1),
                asset_id: asset(10),
                file_id: FileIdDisposition::UseObservation,
            }
        );
        assert_eq!(plan.stale_locations, [] as [LocationId; 0]);
        Ok(())
    }

    #[test]
    fn conservative_merge_adds_known_identity_as_hardlink_without_consuming_location()
    -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared")?;
        let plan = plan_conservative_merge(
            &[existing(1, 10, Some(path("old")?), Some(shared.clone()))],
            &[observation(path("new")?, Some(shared))],
        )?;

        assert_eq!(
            plan.observations[0].action,
            ReconciliationAction::Hardlink {
                asset: AssetTarget::Existing(asset(10)),
            }
        );
        assert_eq!(plan.stale_locations, [] as [LocationId; 0]);
        Ok(())
    }

    #[test]
    fn conservative_merge_rejects_exact_replacement_instead_of_inferring_displacement()
    -> Result<(), Box<dyn std::error::Error>> {
        let error = plan_conservative_merge(
            &[
                existing(1, 10, Some(path("x")?), Some(file("file-a")?)),
                existing(2, 20, Some(path("y")?), Some(file("file-b")?)),
            ],
            &[observation(path("x")?, Some(file("file-b")?))],
        )
        .err()
        .ok_or("unsafe exact replacement unexpectedly succeeded")?;

        assert_eq!(
            error,
            ReconciliationError::UnsafeSnapshotReplacement {
                location_id: location(1),
            }
        );
        Ok(())
    }

    #[test]
    fn conservative_merge_rejects_file_identity_attached_to_multiple_assets()
    -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared")?;
        let error = plan_conservative_merge(
            &[
                existing(1, 10, Some(path("old-a")?), Some(shared.clone())),
                existing(2, 20, Some(path("old-b")?), Some(shared.clone())),
            ],
            &[observation(path("new")?, Some(shared))],
        )
        .err()
        .ok_or("ambiguous unsafe hardlink unexpectedly succeeded")?;

        assert!(matches!(
            error,
            ReconciliationError::AmbiguousReconciliation {
                distinct_asset_count: 2,
                ..
            }
        ));
        Ok(())
    }

    #[test]
    fn conservative_legacy_bootstrap_establishes_asset_for_new_hardlink()
    -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("shared")?;
        let legacy_path = path("legacy")?;
        let plan = plan_conservative_merge(
            &[existing(1, 10, Some(legacy_path.clone()), None)],
            &[
                observation(legacy_path, Some(shared.clone())),
                observation(path("new-link")?, Some(shared)),
            ],
        )?;

        assert!(matches!(
            plan.observations[0].action,
            ReconciliationAction::Unchanged {
                file_id: FileIdDisposition::UseObservation,
                ..
            }
        ));
        assert_eq!(
            plan.observations[1].action,
            ReconciliationAction::Hardlink {
                asset: AssetTarget::Existing(asset(10)),
            }
        );
        assert_eq!(plan.stale_locations, [] as [LocationId; 0]);
        Ok(())
    }

    #[test]
    fn conservative_unknown_hardlinks_share_token_and_are_order_independent()
    -> Result<(), Box<dyn std::error::Error>> {
        let shared = file("new-shared")?;
        let first = observation(path("first")?, Some(shared.clone()));
        let second = observation(path("second")?, Some(shared.clone()));
        let forward = plan_conservative_merge(&[], &[first.clone(), second.clone()])?;
        let reverse = plan_conservative_merge(&[], &[second, first])?;

        assert_eq!(actions_by_path(&forward), actions_by_path(&reverse));
        assert!(forward.observations.iter().all(|decision| {
            decision.action
                == ReconciliationAction::New {
                    asset: NewAssetToken::FileId(shared.clone()),
                }
        }));
        assert_eq!(forward.stale_locations, [] as [LocationId; 0]);
        assert_eq!(reverse.stale_locations, [] as [LocationId; 0]);
        Ok(())
    }

    #[test]
    fn conservative_planner_reports_linear_work_for_ten_thousand_new_paths()
    -> Result<(), Box<dyn std::error::Error>> {
        const COUNT: usize = 10_000;
        let mut observations = Vec::with_capacity(COUNT);
        for index in 0..COUNT {
            let value = u128::try_from(index)?.saturating_add(1);
            observations.push(observation(
                PathKey::new(value.to_be_bytes().to_vec())?,
                Some(FileIdKey::new(value.to_le_bytes().to_vec())?),
            ));
        }

        let plan = plan_conservative_merge(&[], &observations)?;
        assert_eq!(plan.observations.len(), COUNT);
        assert_eq!(plan.stale_locations, [] as [LocationId; 0]);
        assert!(plan.stats.work_units <= COUNT.saturating_mul(6));
        Ok(())
    }

    #[test]
    fn malformed_duplicate_inputs_are_rejected() -> Result<(), Box<dyn std::error::Error>> {
        let duplicate_path = path("duplicate")?;
        assert!(matches!(
            plan_reconciliation(
                &[
                    existing(1, 10, Some(duplicate_path.clone()), None),
                    existing(2, 20, Some(duplicate_path.clone()), None),
                ],
                &[],
            ),
            Err(ReconciliationError::DuplicateExistingPath { .. })
        ));
        assert_eq!(
            plan_reconciliation(
                &[
                    existing(1, 10, Some(path("a")?), None),
                    existing(1, 20, Some(path("b")?), None)
                ],
                &[],
            ),
            Err(ReconciliationError::DuplicateLocationId {
                location_id: location(1),
            })
        );
        assert_eq!(
            plan_reconciliation(
                &[],
                &[
                    observation(duplicate_path.clone(), None),
                    observation(duplicate_path, None),
                ],
            ),
            Err(ReconciliationError::DuplicateObservationPath)
        );
        Ok(())
    }

    #[test]
    fn planner_reports_linear_work_for_ten_thousand_unchanged_locations()
    -> Result<(), Box<dyn std::error::Error>> {
        const COUNT: usize = 10_000;
        let mut existing_locations = Vec::with_capacity(COUNT);
        let mut observations = Vec::with_capacity(COUNT);
        for index in 0..COUNT {
            let value = u128::try_from(index)?.saturating_add(1);
            let path_key = PathKey::new(value.to_be_bytes().to_vec())?;
            let file_id_key = FileIdKey::new(value.to_le_bytes().to_vec())?;
            existing_locations.push(existing(
                value,
                value.saturating_add(100_000),
                Some(path_key.clone()),
                Some(file_id_key.clone()),
            ));
            observations.push(observation(path_key, Some(file_id_key)));
        }
        let plan = plan_reconciliation(&existing_locations, &observations)?;
        let input_count = COUNT.saturating_mul(2);
        assert_eq!(plan.observations.len(), COUNT);
        assert_eq!(plan.stale_locations, [] as [LocationId; 0]);
        assert!(
            plan.stats.work_units <= input_count.saturating_mul(8),
            "planner exceeded its linear-work envelope: {} units for {input_count} inputs",
            plan.stats.work_units
        );
        Ok(())
    }
}
