use std::collections::{BTreeMap, BTreeSet};

use atlas_native_path_key::NativePathKey;
use thiserror::Error;
use uuid::Uuid;

use crate::{PlanAction, RenamePlan};

const COLLISION_HASH_DOMAIN: &[u8] = b"infinite-viewer/rename-collision-analysis/v1\0";

/// Opaque, deterministic equivalence class produced by a native directory classifier.
///
/// The classifier must scope this value to a directory and its active filesystem
/// semantics. It must not be produced by generic Unicode lowercasing.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CollisionClass([u8; 32]);

impl CollisionClass {
    /// Creates an opaque deterministic class token.
    #[must_use]
    pub const fn new(value: [u8; 32]) -> Self {
        Self(value)
    }

    /// Returns the opaque bytes for local hashing and persistence.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Native classification of one exact path at snapshot time.
#[derive(Clone, Eq, PartialEq)]
pub struct CollisionObservation {
    path: NativePathKey,
    class: CollisionClass,
    occupied: bool,
}

impl CollisionObservation {
    /// Creates a classification observation.
    #[must_use]
    pub const fn new(path: NativePathKey, class: CollisionClass, occupied: bool) -> Self {
        Self {
            path,
            class,
            occupied,
        }
    }
}

/// Complete collision and occupancy evidence for every source, target and directory occupant.
pub struct CollisionSnapshot {
    observations: Vec<CollisionObservation>,
}

impl CollisionSnapshot {
    /// Creates a snapshot. Duplicate exact paths are rejected during analysis.
    #[must_use]
    pub const fn new(observations: Vec<CollisionObservation>) -> Self {
        Self { observations }
    }
}

/// Filesystem relationship between one exact source and target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum TransitionKind {
    /// Source and target are the same exact path.
    Unchanged = 0,
    /// Source and target differ but share the same native collision class.
    CaseOnly = 1,
    /// Source and target are different exact native classes.
    Rename = 2,
}

/// Collision dependency for one plan entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CollisionTransition {
    location_id: Uuid,
    kind: TransitionKind,
    depends_on: Option<Uuid>,
}

impl CollisionTransition {
    /// Returns the persistent location identity.
    #[must_use]
    pub const fn location_id(self) -> Uuid {
        self.location_id
    }

    /// Returns the exact/case-only/rename relationship.
    #[must_use]
    pub const fn kind(self) -> TransitionKind {
        self.kind
    }

    /// Returns the selected location currently occupying the target class.
    #[must_use]
    pub const fn depends_on(self) -> Option<Uuid> {
        self.depends_on
    }
}

/// One stable dependency cycle that requires sibling staging.
#[derive(Clone, Eq, PartialEq)]
pub struct CollisionCycle {
    location_ids: Box<[Uuid]>,
}

impl CollisionCycle {
    /// Returns the cycle members in stable plan traversal order.
    #[must_use]
    pub fn location_ids(&self) -> &[Uuid] {
        &self.location_ids
    }
}

/// Deterministic collision analysis derived from a rename plan and native snapshot.
pub struct CollisionAnalysis {
    transitions: Box<[CollisionTransition]>,
    cycles: Box<[CollisionCycle]>,
    publish_order: Box<[Uuid]>,
    hash: [u8; 32],
}

impl CollisionAnalysis {
    /// Returns transitions in rename-plan order.
    #[must_use]
    pub fn transitions(&self) -> &[CollisionTransition] {
        &self.transitions
    }

    /// Returns stable cycles, including one-member case-only cycles.
    #[must_use]
    pub fn cycles(&self) -> &[CollisionCycle] {
        &self.cycles
    }

    /// Returns a dependency-safe order for entries outside cycles.
    ///
    /// Cycle members must be staged before this order is published.
    #[must_use]
    pub fn publish_order(&self) -> &[Uuid] {
        &self.publish_order
    }

    /// Returns a hash covering the plan and all collision observations.
    #[must_use]
    pub const fn hash(&self) -> [u8; 32] {
        self.hash
    }
}

/// Fail-closed collision-analysis error without native path contents.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum CollisionError {
    /// The snapshot classifies one exact path more than once.
    #[error("collision snapshot contains a duplicate path")]
    DuplicatePathObservation,
    /// A planned source has no classification evidence.
    #[error("collision snapshot is missing a source")]
    MissingSourceObservation,
    /// A planned source is not occupied in the collision snapshot.
    #[error("collision snapshot no longer contains a source")]
    SourceNotOccupied,
    /// A planned target has no classification evidence.
    #[error("collision snapshot is missing a target")]
    MissingTargetObservation,
    /// Two occupied exact paths share one supposedly unique name class.
    #[error("collision snapshot contains an ambiguous occupied class")]
    AmbiguousOccupiedClass,
    /// Multiple selected sources share one native name class.
    #[error("collision snapshot contains an ambiguous selected source class")]
    AmbiguousSourceClass,
    /// Multiple planned targets share one native name class.
    #[error("rename targets collide under native filesystem semantics")]
    EquivalentTargets,
    /// A target class is occupied by an entry outside the selected rename set.
    #[error("rename target collides with an external directory entry")]
    ExternalCollision,
    /// An unchanged exact path was assigned inconsistent source and target classes.
    #[error("collision snapshot classifies one exact path inconsistently")]
    InconsistentExactClass,
    /// An internal dependency graph invariant was violated.
    #[error("rename collision dependency graph is inconsistent")]
    InconsistentDependencyGraph,
}

/// Analyzes native collision classes and computes cycles and publish order.
///
/// The caller must classify every plan source and target plus every occupied
/// sibling using a deterministic backend tied to the actual directory. The
/// analysis never derives case or Unicode equivalence itself.
///
/// # Errors
///
/// Returns [`CollisionError`] for missing, duplicate or contradictory evidence,
/// equivalent targets, external occupancy or an inconsistent dependency graph.
pub fn analyze_collisions(
    plan: &RenamePlan,
    snapshot: CollisionSnapshot,
) -> Result<CollisionAnalysis, CollisionError> {
    let observations = index_observations(snapshot.observations)?;
    let occupied_by_class = index_occupied_classes(&observations)?;
    let selected_sources = plan
        .entries()
        .iter()
        .map(|entry| entry.source_path().clone())
        .collect::<BTreeSet<_>>();

    let mut source_owner = BTreeMap::new();
    for (index, entry) in plan.entries().iter().enumerate() {
        let source = observations
            .get(entry.source_path())
            .ok_or(CollisionError::MissingSourceObservation)?;
        if !source.occupied {
            return Err(CollisionError::SourceNotOccupied);
        }
        if source_owner.insert(source.class, index).is_some() {
            return Err(CollisionError::AmbiguousSourceClass);
        }
    }

    let mut target_owner = BTreeMap::new();
    let mut dependencies = vec![None; plan.entries().len()];
    let mut transitions = Vec::with_capacity(plan.entries().len());
    for (index, entry) in plan.entries().iter().enumerate() {
        let source = observations
            .get(entry.source_path())
            .ok_or(CollisionError::MissingSourceObservation)?;
        let target = observations
            .get(entry.target_path())
            .ok_or(CollisionError::MissingTargetObservation)?;
        if target_owner.insert(target.class, index).is_some() {
            return Err(CollisionError::EquivalentTargets);
        }
        if let Some(occupant) = occupied_by_class.get(&target.class)
            && !selected_sources.contains(*occupant)
        {
            return Err(CollisionError::ExternalCollision);
        }

        let kind = if entry.action() == PlanAction::Unchanged {
            if source.class != target.class {
                return Err(CollisionError::InconsistentExactClass);
            }
            TransitionKind::Unchanged
        } else if source.class == target.class {
            TransitionKind::CaseOnly
        } else {
            TransitionKind::Rename
        };
        let owner = source_owner.get(&target.class).copied();
        dependencies[index] = match kind {
            TransitionKind::Unchanged => None,
            TransitionKind::CaseOnly => Some(index),
            TransitionKind::Rename => owner,
        };
        transitions.push(CollisionTransition {
            location_id: entry.location_id(),
            kind,
            depends_on: dependencies[index].map(|owner| plan.entries()[owner].location_id()),
        });
    }

    let cycle_indices = find_cycles(&dependencies);
    let cycle_nodes = cycle_indices.iter().flatten().copied().collect::<BTreeSet<_>>();
    let cycles = cycle_indices
        .into_iter()
        .map(|cycle| CollisionCycle {
            location_ids: cycle
                .into_iter()
                .map(|index| plan.entries()[index].location_id())
                .collect(),
        })
        .collect::<Vec<_>>()
        .into_boxed_slice();
    let publish_order = topological_publish_order(plan, &dependencies, &cycle_nodes)?;
    let transitions = transitions.into_boxed_slice();
    let hash = hash_analysis(plan, &observations, &transitions, &cycles, &publish_order);
    Ok(CollisionAnalysis {
        transitions,
        cycles,
        publish_order,
        hash,
    })
}

fn index_observations(
    observations: Vec<CollisionObservation>,
) -> Result<BTreeMap<NativePathKey, CollisionObservation>, CollisionError> {
    let mut indexed = BTreeMap::new();
    for observation in observations {
        if indexed.insert(observation.path.clone(), observation).is_some() {
            return Err(CollisionError::DuplicatePathObservation);
        }
    }
    Ok(indexed)
}

fn index_occupied_classes(
    observations: &BTreeMap<NativePathKey, CollisionObservation>,
) -> Result<BTreeMap<CollisionClass, &NativePathKey>, CollisionError> {
    let mut occupied = BTreeMap::new();
    for (path, observation) in observations {
        if observation.occupied && occupied.insert(observation.class, path).is_some() {
            return Err(CollisionError::AmbiguousOccupiedClass);
        }
    }
    Ok(occupied)
}

fn find_cycles(dependencies: &[Option<usize>]) -> Vec<Vec<usize>> {
    let mut completed = vec![false; dependencies.len()];
    let mut cycles = Vec::new();
    for start in 0..dependencies.len() {
        if completed[start] {
            continue;
        }
        let mut trail = Vec::new();
        let mut positions = BTreeMap::new();
        let mut current = Some(start);
        while let Some(index) = current {
            if completed[index] {
                break;
            }
            if let Some(position) = positions.get(&index).copied() {
                cycles.push(trail[position..].to_vec());
                break;
            }
            positions.insert(index, trail.len());
            trail.push(index);
            current = dependencies[index];
        }
        for index in trail {
            completed[index] = true;
        }
    }
    cycles
}

fn topological_publish_order(
    plan: &RenamePlan,
    dependencies: &[Option<usize>],
    cycle_nodes: &BTreeSet<usize>,
) -> Result<Box<[Uuid]>, CollisionError> {
    let mut indegree = vec![0_usize; dependencies.len()];
    let mut dependents = vec![Vec::new(); dependencies.len()];
    for (entry, dependency) in dependencies.iter().copied().enumerate() {
        if cycle_nodes.contains(&entry) {
            continue;
        }
        if let Some(dependency) = dependency
            && !cycle_nodes.contains(&dependency)
        {
            indegree[entry] += 1;
            dependents[dependency].push(entry);
        }
    }
    let mut ready = indegree
        .iter()
        .enumerate()
        .filter_map(|(index, degree)| (!cycle_nodes.contains(&index) && *degree == 0).then_some(index))
        .collect::<BTreeSet<_>>();
    let expected = dependencies.len().saturating_sub(cycle_nodes.len());
    let mut order = Vec::with_capacity(expected);
    while let Some(index) = ready.pop_first() {
        order.push(plan.entries()[index].location_id());
        for dependent in &dependents[index] {
            indegree[*dependent] = indegree[*dependent].saturating_sub(1);
            if indegree[*dependent] == 0 {
                ready.insert(*dependent);
            }
        }
    }
    if order.len() != expected {
        return Err(CollisionError::InconsistentDependencyGraph);
    }
    Ok(order.into_boxed_slice())
}

fn hash_analysis(
    plan: &RenamePlan,
    observations: &BTreeMap<NativePathKey, CollisionObservation>,
    transitions: &[CollisionTransition],
    cycles: &[CollisionCycle],
    publish_order: &[Uuid],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(COLLISION_HASH_DOMAIN);
    hasher.update(&plan.hash());
    hash_length(&mut hasher, observations.len());
    for (path, observation) in observations {
        hash_bytes(&mut hasher, path.as_blob());
        hasher.update(observation.class.as_bytes());
        hasher.update(&[u8::from(observation.occupied)]);
    }
    hash_length(&mut hasher, transitions.len());
    for transition in transitions {
        hasher.update(transition.location_id.as_bytes());
        hasher.update(&[transition.kind as u8]);
        match transition.depends_on {
            Some(dependency) => {
                hasher.update(&[1]);
                hasher.update(dependency.as_bytes());
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    hash_length(&mut hasher, cycles.len());
    for cycle in cycles {
        hash_length(&mut hasher, cycle.location_ids.len());
        for location_id in &cycle.location_ids {
            hasher.update(location_id.as_bytes());
        }
    }
    hash_length(&mut hasher, publish_order.len());
    for location_id in publish_order {
        hasher.update(location_id.as_bytes());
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

    use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};

    use super::*;
    use crate::{
        MissingValuePolicy, NativeTimestamp, PixelDimensions, PlanOptions, RenameCandidate,
        RenameFingerprint, RenameSnapshot, RenameValues, VariableMap, parse_template, plan_renames,
    };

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

    fn native_file_id(value: u64) -> Result<NativeFileIdKey, Box<dyn std::error::Error>> {
        #[cfg(unix)]
        {
            Ok(NativeFileIdKey::from_parts(NativeFileIdParts::Unix {
                device: 9,
                inode: value,
            })?)
        }
        #[cfg(windows)]
        {
            let mut identity = [0_u8; 16];
            identity[..8].copy_from_slice(&value.to_le_bytes());
            Ok(NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
                volume_serial: 9,
                file_id: identity,
            })?)
        }
    }

    fn candidate(
        source: &str,
        target_stem: &str,
        order: u64,
    ) -> Result<RenameCandidate, Box<dyn std::error::Error>> {
        let source_path = NativePathKey::from_absolute_path(&absolute_path(source))?;
        let identity = order + 1;
        Ok(RenameCandidate::new(
            Uuid::from_u128(u128::from(identity) + 10),
            Uuid::from_u128(u128::from(identity) + 20),
            source_path,
            RenameFingerprint::new(
                native_file_id(identity)?,
                100,
                NativeTimestamp::new(1_700_000_000, 1).ok_or("invalid timestamp")?,
            ),
            order,
            RenameValues {
                original_stem: OsString::from(target_stem),
                extension: Some(OsString::from("png")),
                folder: None,
                sequence: 0,
                date: None,
                dimensions: PixelDimensions::new(10, 10),
                exif: VariableMap::new(),
                metadata: VariableMap::new(),
            },
        ))
    }

    fn plan(candidates: Vec<RenameCandidate>) -> Result<RenamePlan, Box<dyn std::error::Error>> {
        let occupied = candidates
            .iter()
            .map(|candidate| candidate.source_path().clone())
            .collect::<BTreeSet<_>>();
        Ok(plan_renames(
            &parse_template("{name}.{ext}")?,
            RenameSnapshot::new(candidates, occupied),
            PlanOptions {
                missing_value_policy: MissingValuePolicy::Error,
                ..PlanOptions::default()
            },
        )?)
    }

    fn class(label: &str) -> CollisionClass {
        CollisionClass::new(*blake3::hash(label.as_bytes()).as_bytes())
    }

    fn observation(
        path: &str,
        label: &str,
        occupied: bool,
    ) -> Result<CollisionObservation, Box<dyn std::error::Error>> {
        Ok(CollisionObservation::new(
            NativePathKey::from_absolute_path(&absolute_path(path))?,
            class(label),
            occupied,
        ))
    }

    #[test]
    fn case_only_rename_is_a_single_member_cycle() -> Result<(), Box<dyn std::error::Error>> {
        let plan = plan(vec![candidate("Photo.png", "photo", 1)?])?;
        let analysis = analyze_collisions(
            &plan,
            CollisionSnapshot::new(vec![
                observation("Photo.png", "photo-class", true)?,
                observation("photo.png", "photo-class", false)?,
            ]),
        )?;
        assert_eq!(analysis.transitions()[0].kind(), TransitionKind::CaseOnly);
        assert_eq!(analysis.cycles().len(), 1);
        assert_eq!(analysis.cycles()[0].location_ids().len(), 1);
        assert!(analysis.publish_order().is_empty());
        Ok(())
    }

    #[test]
    fn exact_swap_is_one_stable_two_member_cycle() -> Result<(), Box<dyn std::error::Error>> {
        let plan = plan(vec![candidate("a.png", "b", 1)?, candidate("b.png", "a", 2)?])?;
        let analysis = analyze_collisions(
            &plan,
            CollisionSnapshot::new(vec![
                observation("a.png", "a", true)?,
                observation("b.png", "b", true)?,
            ]),
        )?;
        assert_eq!(analysis.cycles().len(), 1);
        assert_eq!(analysis.cycles()[0].location_ids().len(), 2);
        assert!(analysis.publish_order().is_empty());
        assert_ne!(analysis.hash(), [0; 32]);
        Ok(())
    }

    #[test]
    fn acyclic_chain_publishes_target_owner_first() -> Result<(), Box<dyn std::error::Error>> {
        let plan = plan(vec![candidate("a.png", "b", 1)?, candidate("b.png", "c", 2)?])?;
        let analysis = analyze_collisions(
            &plan,
            CollisionSnapshot::new(vec![
                observation("a.png", "a", true)?,
                observation("b.png", "b", true)?,
                observation("c.png", "c", false)?,
            ]),
        )?;
        assert!(analysis.cycles().is_empty());
        assert_eq!(analysis.publish_order().len(), 2);
        assert_eq!(analysis.publish_order()[0], plan.entries()[1].location_id());
        assert_eq!(analysis.publish_order()[1], plan.entries()[0].location_id());
        Ok(())
    }

    #[test]
    fn blocks_case_equivalent_targets_and_external_occupants() -> Result<(), Box<dyn std::error::Error>> {
        let duplicate_plan = plan(vec![candidate("x.png", "A", 1)?, candidate("y.png", "a", 2)?])?;
        let duplicate = analyze_collisions(
            &duplicate_plan,
            CollisionSnapshot::new(vec![
                observation("x.png", "x", true)?,
                observation("y.png", "y", true)?,
                observation("A.png", "target-a", false)?,
                observation("a.png", "target-a", false)?,
            ]),
        );
        assert_eq!(duplicate.err(), Some(CollisionError::EquivalentTargets));

        let external_plan = plan(vec![candidate("source.png", "TAKEN", 1)?])?;
        let external = analyze_collisions(
            &external_plan,
            CollisionSnapshot::new(vec![
                observation("source.png", "source", true)?,
                observation("TAKEN.png", "taken", false)?,
                observation("taken.png", "taken", true)?,
            ]),
        );
        assert_eq!(external.err(), Some(CollisionError::ExternalCollision));
        Ok(())
    }

    #[test]
    fn third_party_target_created_after_planning_is_blocked() -> Result<(), Box<dyn std::error::Error>> {
        let plan = plan(vec![candidate("source.png", "target", 1)?])?;
        let analysis = analyze_collisions(
            &plan,
            CollisionSnapshot::new(vec![
                observation("source.png", "source", true)?,
                observation("target.png", "target", true)?,
            ]),
        );
        assert_eq!(analysis.err(), Some(CollisionError::ExternalCollision));
        Ok(())
    }

    #[test]
    fn evidence_order_does_not_change_analysis_hash() -> Result<(), Box<dyn std::error::Error>> {
        let plan = plan(vec![candidate("a.png", "b", 1)?])?;
        let first = observation("a.png", "a", true)?;
        let second = observation("b.png", "b", false)?;
        let left = analyze_collisions(&plan, CollisionSnapshot::new(vec![first.clone(), second.clone()]))?;
        let right = analyze_collisions(&plan, CollisionSnapshot::new(vec![second, first]))?;
        assert_eq!(left.hash(), right.hash());
        Ok(())
    }

    #[test]
    fn rejects_duplicate_or_missing_evidence() -> Result<(), Box<dyn std::error::Error>> {
        let plan = plan(vec![candidate("a.png", "b", 1)?])?;
        let source = observation("a.png", "a", true)?;
        let duplicate = analyze_collisions(&plan, CollisionSnapshot::new(vec![source.clone(), source]));
        assert_eq!(duplicate.err(), Some(CollisionError::DuplicatePathObservation));
        let missing = analyze_collisions(&plan, CollisionSnapshot::new(Vec::new()));
        assert_eq!(missing.err(), Some(CollisionError::MissingSourceObservation));
        Ok(())
    }
}
