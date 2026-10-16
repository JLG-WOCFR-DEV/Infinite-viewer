//! Bounded, single-use native capabilities. No filesystem evidence crosses IPC.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use atlas_native_file_id::{NativeFileIdProbe, probe_path};
use atlas_native_path_key::NativePathKey;
use catalog_store::{CatalogStore, ChosenSourceBatch, SourceFolderCandidate, SourceFolderIdentity};
use uuid::Uuid;

const MAX_FOLDER_CAPACITY: usize = 1_024;
const MAX_BATCH_SIZE: usize = 24;
const CAPABILITY_LIFETIME: Duration = Duration::from_mins(10);

#[cfg(test)]
mod bench;
mod preparation;
pub use preparation::FolderPreparation;
use preparation::PreparationRegistry;

#[derive(Debug)]
pub struct GrantedFolder {
    pub path: PathBuf,
    pub source_id: Option<Uuid>,
    pub evidence: SourceFolderIdentity,
}

#[derive(Debug, Clone)]
struct PreparedFolder {
    path: PathBuf,
    candidate: SourceFolderCandidate,
}

#[derive(Debug)]
pub struct PreparedFolderBatch {
    folders: Arc<[PreparedFolder]>,
}

#[derive(Debug, Clone)]
pub struct BatchReservation {
    id: Uuid,
    folders: Arc<[PreparedFolder]>,
    valid: Arc<AtomicBool>,
    issued: Instant,
}

impl BatchReservation {
    pub fn revalidate(&self) -> Result<(), String> {
        if !self.is_valid() {
            return Err("Le choix de dossiers a été annulé ou a expiré.".to_owned());
        }
        let current = prepare_folders(
            &self
                .folders
                .iter()
                .map(|folder| folder.path.clone())
                .collect::<Vec<_>>(),
        )?;
        if current.iter().zip(self.folders.iter()).any(|(now, issued)| {
            now.candidate.path_key != issued.candidate.path_key
                || now.candidate.file_id_key != issued.candidate.file_id_key
        }) {
            return Err(
                "Un dossier a changé depuis la sélection. Sélectionnez les dossiers à nouveau.".to_owned(),
            );
        }
        if !self.is_valid() {
            return Err("Le choix de dossiers a été annulé ou a expiré.".to_owned());
        }
        Ok(())
    }
    fn is_valid(&self) -> bool {
        self.valid.load(Ordering::Acquire) && self.issued.elapsed() < CAPABILITY_LIFETIME
    }
}

#[derive(Debug)]
enum Capability {
    Folder(GrantedFolder),
    Batch {
        folders: Arc<[PreparedFolder]>,
        valid: Arc<AtomicBool>,
        in_flight: bool,
    },
}

impl Capability {
    fn folder_count(&self) -> usize {
        match self {
            Self::Folder(_) => 1,
            Self::Batch { folders, .. } => folders.len(),
        }
    }
}

#[derive(Debug, Default)]
pub struct FolderGrants {
    capabilities: HashMap<Uuid, (Instant, Capability)>,
    blocked_sources: HashMap<Uuid, SourceFolderIdentity>,
    preparations: PreparationRegistry,
}

impl FolderGrants {
    #[cfg(feature = "e2e")]
    pub fn preparation_snapshot(&self) -> Vec<(Uuid, Option<Uuid>, usize)> {
        self.preparations.snapshot()
    }
    pub fn discard_source(&mut self, source_id: Uuid) -> usize {
        self.preparations.cancel_source(source_id);
        let before = self.capabilities.len();
        self.capabilities.retain(|_, (_, capability)| !matches!(capability, Capability::Folder(GrantedFolder { source_id: Some(source), .. }) if *source == source_id));
        before - self.capabilities.len()
    }

    pub fn block_source(&mut self, source_id: Uuid, identity: SourceFolderIdentity) -> Result<usize, String> {
        if self.blocked_sources.contains_key(&source_id) {
            return Err("Le retrait de ce dossier est déjà en cours.".to_owned());
        }
        if self.blocked_sources.len() >= MAX_BATCH_SIZE {
            return Err("Trop de retraits de dossiers sont en cours.".to_owned());
        }
        self.preparations.retire(source_id, identity.clone())?;
        let discarded = self.revoke_source(source_id, &identity);
        self.blocked_sources.insert(source_id, identity);
        Ok(discarded)
    }
    pub fn unblock_source(&mut self, source_id: Uuid) {
        self.blocked_sources.remove(&source_id);
    }

    fn revoke_source(&mut self, source_id: Uuid, identity: &SourceFolderIdentity) -> usize {
        let mut count = 0;
        self.capabilities.retain(|_, (_, capability)| match capability {
            Capability::Folder(folder) => {
                let matches = folder
                    .source_id
                    .map_or_else(|| folder.evidence.matches(identity), |bound| bound == source_id);
                count += usize::from(matches);
                !matches
            }
            Capability::Batch {
                folders,
                valid,
                in_flight,
            } => {
                if folders
                    .iter()
                    .any(|folder| folder_identity(folder).matches(identity))
                {
                    count += usize::from(valid.swap(false, Ordering::AcqRel));
                    *in_flight
                } else {
                    true
                }
            }
        });
        count
    }

    fn prune(&mut self, now: Instant) {
        self.capabilities.retain(|_, (issued, capability)| {
            if now.duration_since(*issued) < CAPABILITY_LIFETIME {
                return true;
            }
            if let Capability::Batch {
                valid,
                in_flight: true,
                ..
            } = capability
            {
                valid.store(false, Ordering::Release);
                true // An uninterruptible native probe still owns its bounded reservation.
            } else {
                false
            }
        });
    }

    fn reserve(&mut self, additional: usize) -> Result<(), String> {
        self.prune(Instant::now());
        let used: usize = self
            .capabilities
            .values()
            .map(|(_, grant)| grant.folder_count())
            .sum();
        if used + self.preparations.folder_count() + additional > MAX_FOLDER_CAPACITY {
            return Err(
                "Trop de dossiers sont en attente. Terminez ou annulez les ajouts en cours.".to_owned(),
            );
        }
        Ok(())
    }

    pub fn begin_preparation(
        &mut self,
        folder_count: usize,
        source_id: Option<Uuid>,
    ) -> Result<FolderPreparation, String> {
        if !(1..=MAX_BATCH_SIZE).contains(&folder_count) || source_id.is_some() && folder_count != 1 {
            return Err("Choisissez entre 1 et 24 dossiers.".to_owned());
        }
        if source_id.is_some_and(|source| self.blocked_sources.contains_key(&source)) {
            return Err("Le retrait de ce dossier est en cours.".to_owned());
        }
        self.reserve(folder_count)?;
        self.preparations.begin(
            folder_count,
            source_id,
            self.blocked_sources.values().cloned().collect(),
        )
    }

    pub fn finish_preparation(&mut self, preparation: &FolderPreparation) {
        self.preparations.finish(preparation);
    }

    pub fn issue_prepared_folder(
        &mut self,
        preparation: &FolderPreparation,
        path: PathBuf,
        evidence: SourceFolderIdentity,
    ) -> Result<Uuid, String> {
        self.preparations
            .validate(preparation, std::slice::from_ref(&evidence))?;
        let source_id = preparation.source_id;
        self.finish_preparation(preparation);
        self.grant_folder_with_evidence(path, source_id, evidence)
    }

    fn grant_folder_with_evidence(
        &mut self,
        path: PathBuf,
        source_id: Option<Uuid>,
        evidence: SourceFolderIdentity,
    ) -> Result<Uuid, String> {
        if source_id.is_some_and(|source| self.blocked_sources.contains_key(&source))
            || self
                .blocked_sources
                .values()
                .any(|blocked| blocked.matches(&evidence))
        {
            return Err("Le retrait de ce dossier est en cours.".to_owned());
        }
        self.reserve(1)?;
        let id = Uuid::new_v4();
        self.capabilities.insert(
            id,
            (
                Instant::now(),
                Capability::Folder(GrantedFolder {
                    path,
                    source_id,
                    evidence,
                }),
            ),
        );
        Ok(id)
    }

    #[cfg(test)]
    pub fn grant_folder(&mut self, path: PathBuf, source_id: Option<Uuid>) -> Result<Uuid, String> {
        let preparation = self.begin_preparation(1, source_id)?;
        let evidence = probe_folder_identity(&path);
        let result = self.issue_prepared_folder(&preparation, path, evidence);
        self.finish_preparation(&preparation);
        result
    }

    pub fn prepare_batch(paths: &[PathBuf]) -> Result<PreparedFolderBatch, String> {
        Ok(PreparedFolderBatch {
            folders: prepare_folders(paths)?.into(),
        })
    }

    pub fn grant_prepared_batch(
        &mut self,
        preparation: &FolderPreparation,
        batch: PreparedFolderBatch,
    ) -> Result<Uuid, String> {
        self.preparations.validate(
            preparation,
            &batch.folders.iter().map(folder_identity).collect::<Vec<_>>(),
        )?;
        if batch.folders.iter().any(|folder| {
            self.blocked_sources
                .values()
                .any(|blocked| blocked.matches(&folder_identity(folder)))
        }) {
            return Err("Le retrait d’un dossier choisi est en cours.".to_owned());
        }
        self.finish_preparation(preparation);
        self.reserve(batch.folders.len())?;
        let id = Uuid::new_v4();
        self.capabilities.insert(
            id,
            (
                Instant::now(),
                Capability::Batch {
                    folders: batch.folders,
                    valid: Arc::new(AtomicBool::new(true)),
                    in_flight: false,
                },
            ),
        );
        Ok(id)
    }

    #[cfg(test)]
    pub fn grant_batch(&mut self, paths: &[PathBuf]) -> Result<Uuid, String> {
        let preparation = self.begin_preparation(paths.len(), None)?;
        let result =
            Self::prepare_batch(paths).and_then(|batch| self.grant_prepared_batch(&preparation, batch));
        self.finish_preparation(&preparation);
        result
    }

    pub fn discard(&mut self, id: Uuid) -> bool {
        if let Some((
            _,
            Capability::Batch {
                valid,
                in_flight: true,
                ..
            },
        )) = self.capabilities.get(&id)
        {
            return valid.swap(false, Ordering::AcqRel);
        }
        self.capabilities.remove(&id).is_some()
    }

    pub fn take_folder(&mut self, id: Uuid) -> Result<GrantedFolder, String> {
        self.prune(Instant::now());
        if !matches!(self.capabilities.get(&id), Some((_, Capability::Folder(_)))) {
            return Err("library folder grant is unavailable or already consumed".to_owned());
        }
        match self.capabilities.remove(&id) {
            Some((_, Capability::Folder(folder))) => Ok(folder),
            _ => Err("library folder grant is unavailable or already consumed".to_owned()),
        }
    }

    pub fn begin_batch(&mut self, id: Uuid) -> Result<BatchReservation, String> {
        self.prune(Instant::now());
        match self.capabilities.get_mut(&id) {
            Some((
                issued,
                Capability::Batch {
                    folders,
                    valid,
                    in_flight: false,
                },
            )) if valid.load(Ordering::Acquire) => {
                let reservation = BatchReservation {
                    id,
                    folders: Arc::clone(folders),
                    valid: Arc::clone(valid),
                    issued: *issued,
                };
                if let Some((_, Capability::Batch { in_flight, .. })) = self.capabilities.get_mut(&id) {
                    *in_flight = true;
                }
                Ok(reservation)
            }
            _ => Err("Le choix de dossiers a expiré, a été annulé ou a déjà été utilisé.".to_owned()),
        }
    }

    pub fn finish_batch(&mut self, reservation: &BatchReservation) {
        if self.capabilities.get(&reservation.id).is_some_and(|(_, capability)| matches!(capability, Capability::Batch { valid, .. } if Arc::ptr_eq(valid, &reservation.valid))) {
            self.capabilities.remove(&reservation.id);
        }
    }

    pub fn admit_validated_batch(
        &mut self,
        store: &mut CatalogStore,
        reservation: &BatchReservation,
        chosen_at_ms: i64,
    ) -> Result<(ChosenSourceBatch, Vec<Uuid>), String> {
        if !reservation.is_valid() || !self.capabilities.get(&reservation.id).is_some_and(|(_, capability)| matches!(capability, Capability::Batch { valid, in_flight: true, .. } if Arc::ptr_eq(valid, &reservation.valid))) {
            return Err("Le choix de dossiers a été annulé ou a expiré.".to_owned());
        }
        let batch = store
            .choose_source_folders(
                &reservation
                    .folders
                    .iter()
                    .map(|folder| folder.candidate.clone())
                    .collect::<Vec<_>>(),
                chosen_at_ms,
            )
            .map_err(|error| error.to_string())?;
        self.finish_batch(reservation);
        let grants = reservation
            .folders
            .iter()
            .zip(&batch.source_ids)
            .map(|(folder, source)| {
                let grant = Uuid::new_v4();
                self.capabilities.insert(
                    grant,
                    (
                        Instant::now(),
                        Capability::Folder(GrantedFolder {
                            path: folder.path.clone(),
                            source_id: Some(*source),
                            evidence: folder_identity(folder),
                        }),
                    ),
                );
                grant
            })
            .collect();
        Ok((batch, grants))
    }

    #[cfg(test)]
    pub fn admit_batch(
        &mut self,
        store: &mut CatalogStore,
        id: Uuid,
        chosen_at_ms: i64,
    ) -> Result<(ChosenSourceBatch, Vec<Uuid>), String> {
        let reservation = self.begin_batch(id)?;
        let outcome = reservation
            .revalidate()
            .and_then(|()| self.admit_validated_batch(store, &reservation, chosen_at_ms));
        self.finish_batch(&reservation);
        outcome
    }
}

fn folder_identity(folder: &PreparedFolder) -> SourceFolderIdentity {
    SourceFolderIdentity {
        path_key: Some(folder.candidate.path_key.clone()),
        file_id_key: folder.candidate.file_id_key.clone(),
    }
}

pub fn probe_folder_identity(path: &Path) -> SourceFolderIdentity {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let file_id_key = match probe_path(&canonical) {
        Ok(NativeFileIdProbe::Supported(key)) => Some(key),
        _ => None,
    };
    SourceFolderIdentity {
        path_key: NativePathKey::from_absolute_path(&canonical).ok(),
        file_id_key,
    }
}

fn prepare_folders(paths: &[PathBuf]) -> Result<Vec<PreparedFolder>, String> {
    if paths.is_empty() || paths.len() > MAX_BATCH_SIZE {
        return Err("Choisissez entre 1 et 24 dossiers.".to_owned());
    }
    let mut seen = HashSet::with_capacity(paths.len());
    paths
        .iter()
        .map(|path| {
            let path = path
                .canonicalize()
                .map_err(|_| "Un dossier choisi n’est plus accessible.".to_owned())?;
            if !path.is_dir() || std::fs::read_dir(&path).is_err() {
                return Err("Tous les éléments choisis doivent être des dossiers accessibles.".to_owned());
            }
            let path_key = NativePathKey::from_absolute_path(&path)
                .map_err(|_| "Ce dossier ne peut pas être ajouté.".to_owned())?;
            if !seen.insert(path_key.clone()) {
                return Err("Le même dossier a été choisi plusieurs fois.".to_owned());
            }
            let file_id_key = match probe_path(&path)
                .map_err(|_| "L’identité d’un dossier ne peut pas être vérifiée.".to_owned())?
            {
                NativeFileIdProbe::Supported(key) => Some(key),
                NativeFileIdProbe::Unsupported(_) => None,
            };
            Ok(PreparedFolder {
                candidate: SourceFolderCandidate {
                    provisional_root_id: Uuid::new_v4(),
                    path_key,
                    file_id_key,
                    name: crate::source_query_commands::display_name(&path),
                },
                path,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retirement_fences_capability_issuance_after_directory_preparation_without_cancelling_other_sources()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        std::fs::create_dir(&first)?;
        std::fs::create_dir(&second)?;
        let first_root = Uuid::new_v4();
        let second_root = Uuid::new_v4();
        let mut grants = FolderGrants::default();
        let unresolved = grants.begin_preparation(2, None)?;
        let known = grants.begin_preparation(1, Some(first_root))?;
        let other = grants.begin_preparation(1, Some(second_root))?;
        let other_unresolved = grants.begin_preparation(1, None)?;
        grants.block_source(first_root, probe_folder_identity(&first))?;
        let during_retirement = grants.begin_preparation(1, None)?;
        grants.unblock_source(first_root);
        assert!(
            grants
                .issue_prepared_folder(&known, first.clone(), probe_folder_identity(&first))
                .is_err()
        );
        assert!(
            grants
                .grant_prepared_batch(
                    &unresolved,
                    FolderGrants::prepare_batch(&[first.clone(), second.clone()])?
                )
                .is_err()
        );
        assert!(
            grants
                .grant_prepared_batch(
                    &during_retirement,
                    FolderGrants::prepare_batch(std::slice::from_ref(&first))?
                )
                .is_err()
        );
        assert!(
            grants
                .issue_prepared_folder(&other, second.clone(), probe_folder_identity(&second))
                .is_ok()
        );
        assert!(
            grants
                .grant_prepared_batch(&other_unresolved, FolderGrants::prepare_batch(&[second])?)
                .is_ok()
        );
        for preparation in [&unresolved, &known, &during_retirement] {
            grants.finish_preparation(preparation);
        }
        assert!(grants.grant_batch(&[first]).is_ok());
        Ok(())
    }

    #[test]
    fn preparations_reserve_folder_capacity_and_queue_slots_until_the_owner_finishes() -> Result<(), String> {
        let mut grants = FolderGrants::default();
        let preparations = (0..42)
            .map(|_| grants.begin_preparation(24, None))
            .collect::<Result<Vec<_>, _>>()?;
        for _ in 0..16 {
            grants.grant_folder(PathBuf::from("/unavailable-test-folder"), None)?;
        }
        assert!(grants.begin_preparation(1, None).is_err());
        grants.finish_preparation(&preparations[0]);
        assert!(grants.begin_preparation(24, None).is_ok());
        let mut queue = FolderGrants::default();
        let root = Uuid::new_v4();
        let known = queue.begin_preparation(1, Some(root))?;
        let second = queue.begin_preparation(1, Some(root))?;
        assert!(queue.begin_preparation(1, Some(root)).is_err());
        queue.discard_source(root);
        assert!(queue.begin_preparation(1, Some(root)).is_err());
        queue.finish_preparation(&known);
        queue.finish_preparation(&second);
        for _ in 0..48 {
            queue.begin_preparation(1, None)?;
        }
        assert!(queue.begin_preparation(1, None).is_err());
        Ok(())
    }

    #[test]
    fn source_revocation_invalidates_pending_and_inflight_batches_without_touching_other_folders()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first");
        let other = directory.path().join("other");
        std::fs::create_dir(&first)?;
        std::fs::create_dir(&other)?;
        let mut grants = FolderGrants::default();
        let in_flight = grants.grant_batch(&[first.clone(), other.clone()])?;
        let pending = grants.grant_batch(std::slice::from_ref(&first))?;
        let independent = grants.grant_batch(std::slice::from_ref(&other))?;
        let reservation = grants.begin_batch(in_flight)?;
        assert!(grants.begin_batch(in_flight).is_err());
        let root = Uuid::new_v4();
        assert_eq!(grants.block_source(root, probe_folder_identity(&first))?, 2);
        assert!(grants.begin_batch(pending).is_err());
        assert!(reservation.revalidate().is_err());
        let mut store = CatalogStore::open_in_memory(false)?;
        assert!(grants.admit_validated_batch(&mut store, &reservation, 1).is_err());
        assert!(store.chosen_sources()?.is_empty());
        assert!(grants.grant_batch(std::slice::from_ref(&first)).is_err());
        let other_reservation = grants.begin_batch(independent)?;
        other_reservation.revalidate()?;
        let (batch, _) = grants.admit_validated_batch(&mut store, &other_reservation, 2)?;
        assert_eq!(batch.chosen_sources[0].name, "other");
        grants.finish_batch(&reservation);
        grants.unblock_source(root);
        assert!(grants.grant_batch(&[first]).is_ok());
        Ok(())
    }

    #[test]
    fn cancelled_inflight_probes_keep_their_capacity_until_the_registration_releases_it()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let mut grants = FolderGrants::default();
        let batch = grants.grant_batch(&[directory.path().to_path_buf()])?;
        let reservation = grants.begin_batch(batch)?;
        for _ in 1..MAX_FOLDER_CAPACITY {
            grants.grant_folder(directory.path().to_path_buf(), None)?;
        }
        assert!(grants.discard(batch));
        assert!(!grants.discard(batch));
        assert!(grants.grant_folder(directory.path().to_path_buf(), None).is_err());
        grants.finish_batch(&reservation);
        assert!(grants.grant_folder(directory.path().to_path_buf(), None).is_ok());
        Ok(())
    }

    #[test]
    fn stored_directory_identity_revokes_unbound_grants_even_after_the_path_is_unverified()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first");
        let other = directory.path().join("other");
        std::fs::create_dir(&first)?;
        std::fs::create_dir(&other)?;
        let mut grants = FolderGrants::default();
        let unbound = grants.grant_folder(first.clone(), None)?;
        let retained = grants.grant_folder(other, None)?;
        let evidence = probe_folder_identity(&first);
        let unavailable = SourceFolderIdentity {
            path_key: None,
            file_id_key: evidence.file_id_key,
        };
        if unavailable.file_id_key.is_some() {
            assert_eq!(grants.block_source(Uuid::new_v4(), unavailable)?, 1);
            assert!(grants.take_folder(unbound).is_err());
            assert!(grants.take_folder(retained).is_ok());
        }
        Ok(())
    }

    #[test]
    fn batches_are_atomic_ordered_single_use_and_bound_to_sources() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        std::fs::create_dir(&first)?;
        std::fs::create_dir(&second)?;
        let mut grants = FolderGrants::default();
        let mut store = CatalogStore::open_in_memory(false)?;
        let id = grants.grant_batch(&[second.clone(), first.clone()])?;
        assert!(grants.take_folder(id).is_err()); // Wrong capability kind must not consume it.
        let (batch, scan_grants) = grants.admit_batch(&mut store, id, 1)?;
        assert_eq!(
            batch
                .chosen_sources
                .iter()
                .map(|source| source.name.as_str())
                .collect::<Vec<_>>(),
            ["second", "first"]
        );
        assert!(grants.admit_batch(&mut store, id, 2).is_err());
        let second_grant = grants.take_folder(scan_grants[0])?;
        assert_eq!(second_grant.path, second.canonicalize()?);
        assert_eq!(second_grant.source_id, Some(batch.source_ids[0]));
        assert!(grants.take_folder(scan_grants[0]).is_err());
        assert_eq!(grants.take_folder(scan_grants[1])?.path, first.canonicalize()?);
        assert!(store.recent_library_roots(24)?.is_empty());
        Ok(())
    }

    #[test]
    fn invalid_or_disconnected_batch_does_not_choose_any_source() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let folder = directory.path().join("folder");
        let other = directory.path().join("other");
        std::fs::create_dir(&folder)?;
        std::fs::create_dir(&other)?;
        let file = directory.path().join("image.png");
        std::fs::write(&file, [])?;
        let mut grants = FolderGrants::default();
        assert!(grants.grant_batch(&[]).is_err());
        assert!(grants.grant_batch(&vec![folder.clone(); 25]).is_err());
        assert!(grants.grant_batch(&[folder.clone(), folder.join(".")]).is_err());
        assert!(grants.grant_batch(&[folder.clone(), file]).is_err());
        assert!(grants.capabilities.is_empty());
        let id = grants.grant_batch(&[folder, other.clone()])?;
        std::fs::remove_dir(other)?;
        let mut store = CatalogStore::open_in_memory(false)?;
        assert!(grants.admit_batch(&mut store, id, 1).is_err());
        assert!(store.chosen_sources()?.is_empty());
        assert!(grants.capabilities.is_empty());
        Ok(())
    }

    #[test]
    fn saturation_never_evicts_live_grants_and_expiry_and_discard_release_capacity() -> Result<(), String> {
        let mut grants = FolderGrants::default();
        let path = std::env::temp_dir();
        let first = grants.grant_folder(path.clone(), None)?;
        for _ in 1..MAX_FOLDER_CAPACITY {
            grants.grant_folder(path.clone(), None)?;
        }
        assert!(grants.grant_folder(path.clone(), None).is_err());
        assert_eq!(grants.take_folder(first)?.path, path);
        let last = grants.grant_folder(path.clone(), None)?;
        assert!(grants.discard(last));
        assert!(!grants.discard(last));
        let expired = grants.grant_folder(path.clone(), None)?;
        grants
            .capabilities
            .get_mut(&expired)
            .ok_or("missing expiry fixture")?
            .0 = Instant::now()
            .checked_sub(CAPABILITY_LIFETIME)
            .ok_or("expiry fixture clock is unavailable")?;
        assert!(grants.take_folder(expired).is_err());
        grants.grant_folder(path, None)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlink_aliases_are_duplicates_and_replaced_directory_is_rejected()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let folder = directory.path().join("folder");
        let alias = directory.path().join("alias");
        std::fs::create_dir(&folder)?;
        std::os::unix::fs::symlink(&folder, &alias)?;
        let mut grants = FolderGrants::default();
        assert!(grants.grant_batch(&[folder.clone(), alias]).is_err());
        let id = grants.grant_batch(std::slice::from_ref(&folder))?;
        std::fs::rename(&folder, directory.path().join("old"))?;
        std::fs::create_dir(folder)?;
        let mut store = CatalogStore::open_in_memory(false)?;
        assert!(grants.admit_batch(&mut store, id, 1).is_err());
        assert!(store.chosen_sources()?.is_empty());
        Ok(())
    }
}
