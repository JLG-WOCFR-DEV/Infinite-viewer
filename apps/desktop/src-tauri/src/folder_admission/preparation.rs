//! Bounded reservations before native directory I/O or capability issuance.
use std::collections::{HashMap, VecDeque};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

use catalog_store::SourceFolderIdentity;
use uuid::Uuid;

use super::{CAPABILITY_LIFETIME, MAX_BATCH_SIZE};

const MAX_PREPARATIONS: usize = 48;
const MAX_PER_SOURCE: usize = 2;
const MAX_RETIREMENT_RECEIPTS: usize = MAX_BATCH_SIZE;

#[derive(Debug, Clone)]
pub struct FolderPreparation {
    id: Uuid,
    pub(super) source_id: Option<Uuid>,
    pub(super) folder_count: usize,
    issued: Instant,
    epoch: u64,
    initially_blocked: Vec<SourceFolderIdentity>,
    valid: Arc<AtomicBool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_identity() -> SourceFolderIdentity {
        SourceFolderIdentity {
            path_key: None,
            file_id_key: None,
        }
    }

    #[test]
    fn bounded_retirement_history_rejects_only_unresolved_preparations_that_lost_their_evidence()
    -> Result<(), String> {
        let mut registry = PreparationRegistry::default();
        let unresolved = registry.begin(1, None, Vec::new())?;
        let known = registry.begin(1, Some(Uuid::new_v4()), Vec::new())?;
        for _ in 0..=MAX_RETIREMENT_RECEIPTS {
            registry.retire(Uuid::new_v4(), empty_identity())?;
        }
        assert_eq!(registry.retirements.len(), MAX_RETIREMENT_RECEIPTS);
        assert!(registry.validate(&unresolved, &[empty_identity()]).is_err());
        assert!(registry.validate(&known, &[empty_identity()]).is_ok());
        let recent = registry.begin(1, None, Vec::new())?;
        assert!(registry.validate(&recent, &[empty_identity()]).is_ok());
        registry.finish(&unresolved);
        registry.finish(&recent);
        assert!(registry.retirements.is_empty());
        Ok(())
    }

    #[test]
    fn expiry_and_stale_release_cannot_hide_a_live_reservation() -> Result<(), String> {
        let mut registry = PreparationRegistry::default();
        let mut expired = registry.begin(1, None, Vec::new())?;
        expired.issued = Instant::now()
            .checked_sub(CAPABILITY_LIFETIME)
            .ok_or_else(|| "fixture clock cannot represent expiry".to_owned())?;
        assert!(registry.validate(&expired, &[empty_identity()]).is_err());
        assert_eq!(registry.folder_count(), 1);
        let mut stale = expired.clone();
        stale.valid = Arc::new(AtomicBool::new(true));
        registry.finish(&stale);
        assert_eq!(registry.folder_count(), 1);
        registry.finish(&expired);
        assert_eq!(registry.folder_count(), 0);
        Ok(())
    }
}

#[derive(Debug, Default)]
pub(super) struct PreparationRegistry {
    active: HashMap<Uuid, FolderPreparation>,
    epoch: u64,
    discarded_through: u64,
    retirements: VecDeque<(u64, SourceFolderIdentity)>,
}

impl PreparationRegistry {
    #[cfg(feature = "e2e")]
    pub(super) fn snapshot(&self) -> Vec<(Uuid, Option<Uuid>, usize)> {
        let mut entries = self
            .active
            .values()
            .map(|entry| (entry.id, entry.source_id, entry.folder_count))
            .collect::<Vec<_>>();
        entries.sort_unstable();
        entries
    }
    pub(super) fn folder_count(&self) -> usize {
        self.active.values().map(|entry| entry.folder_count).sum()
    }

    pub(super) fn begin(
        &mut self,
        folder_count: usize,
        source_id: Option<Uuid>,
        initially_blocked: Vec<SourceFolderIdentity>,
    ) -> Result<FolderPreparation, String> {
        if self.active.len() >= MAX_PREPARATIONS
            || source_id.is_some_and(|source| {
                self.active
                    .values()
                    .filter(|entry| entry.source_id == Some(source))
                    .count()
                    >= MAX_PER_SOURCE
            })
        {
            return Err("Trop de validations de dossiers sont en attente.".to_owned());
        }
        let reservation = FolderPreparation {
            id: Uuid::new_v4(),
            source_id,
            folder_count,
            issued: Instant::now(),
            epoch: self.epoch,
            initially_blocked,
            valid: Arc::new(AtomicBool::new(true)),
        };
        self.active.insert(reservation.id, reservation.clone());
        Ok(reservation)
    }

    pub(super) fn cancel_source(&self, source: Uuid) {
        for entry in self
            .active
            .values()
            .filter(|entry| entry.source_id == Some(source))
        {
            entry.valid.store(false, Ordering::Release);
        }
    }

    pub(super) fn retire(&mut self, source: Uuid, identity: SourceFolderIdentity) -> Result<(), String> {
        self.epoch = self
            .epoch
            .checked_add(1)
            .ok_or_else(|| "La génération des dossiers est épuisée.".to_owned())?;
        self.cancel_source(source);
        // Only unresolved preparations need historical identity evidence. Known
        // sources have already been invalidated directly by their opaque UUID.
        if self.active.values().any(|entry| entry.source_id.is_none()) {
            self.retirements.push_back((self.epoch, identity));
            if self.retirements.len() > MAX_RETIREMENT_RECEIPTS
                && let Some((epoch, _)) = self.retirements.pop_front()
            {
                self.discarded_through = epoch;
            }
        }
        Ok(())
    }

    pub(super) fn validate(
        &self,
        reservation: &FolderPreparation,
        identities: &[SourceFolderIdentity],
    ) -> Result<(), String> {
        if !reservation.valid.load(Ordering::Acquire)
            || reservation.issued.elapsed() >= CAPABILITY_LIFETIME
            || !self
                .active
                .get(&reservation.id)
                .is_some_and(|entry| Arc::ptr_eq(&entry.valid, &reservation.valid))
            || identities.len() != reservation.folder_count
        {
            return Err("La validation de ce dossier a été annulée ou a expiré.".to_owned());
        }
        if reservation.source_id.is_none() {
            if reservation.epoch < self.discarded_through {
                return Err("Les choix ont trop changé pendant cette validation. Sélectionnez les dossiers à nouveau.".to_owned());
            }
            let retired = reservation.initially_blocked.iter().chain(
                self.retirements
                    .iter()
                    .filter(|(epoch, _)| *epoch > reservation.epoch)
                    .map(|(_, identity)| identity),
            );
            if retired
                .into_iter()
                .any(|removed| identities.iter().any(|identity| identity.matches(removed)))
            {
                return Err("Un dossier choisi a été retiré pendant sa validation.".to_owned());
            }
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, reservation: &FolderPreparation) {
        if self
            .active
            .get(&reservation.id)
            .is_some_and(|entry| Arc::ptr_eq(&entry.valid, &reservation.valid))
        {
            self.active.remove(&reservation.id);
            reservation.valid.store(false, Ordering::Release);
        }
        if !self.active.values().any(|entry| entry.source_id.is_none()) {
            self.retirements.clear();
            self.discarded_through = self.epoch;
        }
    }
}
