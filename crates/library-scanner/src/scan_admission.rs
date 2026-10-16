//! Bounded scan lifecycle state, independent of an executor, UI or Tauri.

use std::collections::{HashMap, VecDeque};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use thiserror::Error;
use uuid::Uuid;

use crate::ScanCancellationToken;

pub const MAX_SCAN_REQUESTS: usize = 48;
pub const MAX_SOURCE_SCAN_REQUESTS: usize = 2;
const MAX_PRE_CANCELLED_SCANS: usize = 1_024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanAdmissionStage {
    Queued,
    Running,
    Cancelling,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanAdmissionSnapshot {
    pub scan_id: Uuid,
    pub generation_id: Uuid,
    pub source_id: Option<Uuid>,
    pub stage: ScanAdmissionStage,
}

#[derive(Debug, Clone)]
pub struct ScanAdmissionToken {
    pub scan_id: Uuid,
    pub generation_id: Uuid,
    pub cancellation: ScanCancellationToken,
    valid: Arc<AtomicBool>,
}

impl ScanAdmissionToken {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.valid.load(Ordering::Acquire) && !self.cancellation.is_cancelled()
    }

    /// Invalidates publication even if the scanner already won its completion CAS.
    /// Returns whether enumeration cancellation was newly requested.
    #[must_use]
    pub fn invalidate(&self) -> bool {
        self.valid.store(false, Ordering::Release);
        self.cancellation.cancel()
    }
}

#[derive(Debug)]
struct Entry {
    token: ScanAdmissionToken,
    source_id: Option<Uuid>,
    stage: ScanAdmissionStage,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ScanAdmissionError {
    #[error("scan {0} was cancelled before registration")]
    PreCancelled(Uuid),
    #[error("scan identifier is already active: {0}")]
    Duplicate(Uuid),
    #[error("at most 48 scans may be running or queued")]
    Capacity,
    #[error("at most two scans may be running or queued for source {0}")]
    SourceCapacity(Uuid),
    #[error("scan generation is no longer current")]
    Stale,
    #[error("scan source identity changed")]
    SourceIdentity,
}

#[derive(Debug, Default)]
pub struct ScanAdmissionRegistry {
    active: HashMap<Uuid, Entry>,
    pre_cancelled: VecDeque<Uuid>,
}

impl ScanAdmissionRegistry {
    /// Reserves a lifecycle slot before waiting for catalogue access.
    ///
    /// # Errors
    /// Rejects duplicates, prior cancellation and global/per-source resource bounds.
    pub fn register(
        &mut self,
        scan_id: Uuid,
        source_id: Option<Uuid>,
    ) -> Result<ScanAdmissionToken, ScanAdmissionError> {
        if let Some(index) = self.pre_cancelled.iter().position(|id| *id == scan_id) {
            self.pre_cancelled.remove(index);
            return Err(ScanAdmissionError::PreCancelled(scan_id));
        }
        if self.active.contains_key(&scan_id) {
            return Err(ScanAdmissionError::Duplicate(scan_id));
        }
        if self.active.len() >= MAX_SCAN_REQUESTS {
            return Err(ScanAdmissionError::Capacity);
        }
        if let Some(source) = source_id {
            self.check_source_capacity(source, None)?;
        }
        let token = ScanAdmissionToken {
            scan_id,
            generation_id: Uuid::new_v4(),
            cancellation: ScanCancellationToken::default(),
            valid: Arc::new(AtomicBool::new(true)),
        };
        self.active.insert(
            scan_id,
            Entry {
                token: token.clone(),
                source_id,
                stage: ScanAdmissionStage::Queued,
            },
        );
        Ok(token)
    }

    fn check_source_capacity(&self, source_id: Uuid, except: Option<Uuid>) -> Result<(), ScanAdmissionError> {
        if self
            .active
            .iter()
            .filter(|(id, entry)| Some(**id) != except && entry.source_id == Some(source_id))
            .count()
            >= MAX_SOURCE_SCAN_REQUESTS
        {
            return Err(ScanAdmissionError::SourceCapacity(source_id));
        }
        Ok(())
    }

    #[must_use]
    pub fn is_current(&self, token: &ScanAdmissionToken) -> bool {
        token.is_valid()
            && self
                .active
                .get(&token.scan_id)
                .is_some_and(|entry| entry.token.generation_id == token.generation_id)
    }

    /// Binds legacy unbound folder grants to the resolved durable catalogue root.
    ///
    /// # Errors
    /// Rejects stale generations, a different admitted source and per-source saturation.
    pub fn bind_source(
        &mut self,
        token: &ScanAdmissionToken,
        source_id: Uuid,
    ) -> Result<(), ScanAdmissionError> {
        if !self.is_current(token) {
            return Err(ScanAdmissionError::Stale);
        }
        self.check_source_capacity(source_id, Some(token.scan_id))?;
        let entry = self
            .active
            .get_mut(&token.scan_id)
            .ok_or(ScanAdmissionError::Stale)?;
        if entry.source_id.is_some_and(|source| source != source_id) {
            return Err(ScanAdmissionError::SourceIdentity);
        }
        entry.source_id = Some(source_id);
        Ok(())
    }

    /// Marks the request as executing after the external serialization permit is acquired.
    ///
    /// # Errors
    /// Rejects an invalidated or released generation.
    pub fn start(&mut self, token: &ScanAdmissionToken) -> Result<(), ScanAdmissionError> {
        if !self.is_current(token) {
            return Err(ScanAdmissionError::Stale);
        }
        self.active
            .get_mut(&token.scan_id)
            .ok_or(ScanAdmissionError::Stale)?
            .stage = ScanAdmissionStage::Running;
        Ok(())
    }

    pub fn cancel_scan(&mut self, scan_id: Uuid) -> bool {
        if let Some(entry) = self.active.get(&scan_id) {
            return entry.token.invalidate();
        }
        if !self.pre_cancelled.contains(&scan_id) {
            if self.pre_cancelled.len() >= MAX_PRE_CANCELLED_SCANS {
                self.pre_cancelled.pop_front();
            }
            self.pre_cancelled.push_back(scan_id);
        }
        true
    }

    /// Invalidates running and queued generations for this source only. A completed
    /// scanner's late publication is invalidated even if its completion CAS already won.
    #[must_use]
    pub fn cancel_source(&self, source_id: Uuid) -> Vec<ScanAdmissionSnapshot> {
        for entry in self.active.values() {
            if entry.source_id == Some(source_id) {
                let _ = entry.token.invalidate();
            }
        }
        self.snapshots()
            .into_iter()
            .filter(|entry| entry.source_id == Some(source_id))
            .collect()
    }

    pub fn release(&mut self, token: &ScanAdmissionToken) -> bool {
        if self
            .active
            .get(&token.scan_id)
            .is_none_or(|entry| entry.token.generation_id != token.generation_id)
        {
            return false;
        }
        if let Some(entry) = self.active.remove(&token.scan_id) {
            entry.token.valid.store(false, Ordering::Release);
        }
        true
    }

    #[must_use]
    pub fn snapshots(&self) -> Vec<ScanAdmissionSnapshot> {
        let mut snapshots = self
            .active
            .values()
            .map(|entry| ScanAdmissionSnapshot {
                scan_id: entry.token.scan_id,
                generation_id: entry.token.generation_id,
                source_id: entry.source_id,
                stage: if entry.token.is_valid() {
                    entry.stage
                } else {
                    ScanAdmissionStage::Cancelling
                },
            })
            .collect::<Vec<_>>();
        snapshots.sort_by_key(|entry| entry.scan_id);
        snapshots
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_one_source_invalidates_running_and_queued_work_only() -> Result<(), ScanAdmissionError> {
        let mut registry = ScanAdmissionRegistry::default();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let running = registry.register(Uuid::new_v4(), Some(first))?;
        let queued = registry.register(Uuid::new_v4(), Some(first))?;
        let other = registry.register(Uuid::new_v4(), Some(second))?;
        registry.start(&running)?;
        assert_eq!(registry.cancel_source(first).len(), 2);
        assert!(!registry.is_current(&running));
        assert!(!registry.is_current(&queued));
        assert!(registry.is_current(&other));
        assert!(registry.start(&queued).is_err());
        assert_eq!(
            registry
                .snapshots()
                .iter()
                .filter(|entry| entry.stage == ScanAdmissionStage::Cancelling)
                .count(),
            2
        );
        assert!(registry.release(&running));
        assert!(registry.release(&queued));
        registry.start(&other)?;
        Ok(())
    }

    #[test]
    fn bounds_include_cancelled_requests_until_the_owner_releases_them() -> Result<(), ScanAdmissionError> {
        let mut registry = ScanAdmissionRegistry::default();
        let root = Uuid::new_v4();
        let first = registry.register(Uuid::new_v4(), Some(root))?;
        let second = registry.register(Uuid::new_v4(), Some(root))?;
        assert!(
            matches!(registry.register(Uuid::new_v4(), Some(root)), Err(ScanAdmissionError::SourceCapacity(id)) if id == root)
        );
        let _ = registry.cancel_source(root);
        assert!(registry.register(Uuid::new_v4(), Some(root)).is_err());
        registry.release(&first);
        registry.release(&second);
        let requests = (0..MAX_SCAN_REQUESTS)
            .map(|_| registry.register(Uuid::new_v4(), None))
            .collect::<Result<Vec<_>, _>>()?;
        assert!(matches!(
            registry.register(Uuid::new_v4(), None),
            Err(ScanAdmissionError::Capacity)
        ));
        registry.release(&requests[0]);
        registry.register(Uuid::new_v4(), None)?;
        Ok(())
    }

    #[test]
    fn reused_scan_id_has_a_new_generation_and_old_release_cannot_remove_it() -> Result<(), ScanAdmissionError>
    {
        let mut registry = ScanAdmissionRegistry::default();
        let id = Uuid::new_v4();
        let first = registry.register(id, None)?;
        assert!(matches!(
            registry.register(id, None),
            Err(ScanAdmissionError::Duplicate(_))
        ));
        assert!(registry.release(&first));
        let second = registry.register(id, None)?;
        assert_ne!(first.generation_id, second.generation_id);
        assert!(!registry.release(&first));
        assert!(registry.is_current(&second));
        assert!(registry.start(&first).is_err());
        Ok(())
    }

    #[test]
    fn cancellation_before_registration_and_completion_before_cancel_both_invalidate_publication()
    -> Result<(), ScanAdmissionError> {
        let mut registry = ScanAdmissionRegistry::default();
        let id = Uuid::new_v4();
        assert!(registry.cancel_scan(id));
        assert!(matches!(
            registry.register(id, None),
            Err(ScanAdmissionError::PreCancelled(_))
        ));
        let token = registry.register(id, Some(Uuid::new_v4()))?;
        assert!(token.cancellation.try_begin_completion());
        assert!(!registry.cancel_scan(id));
        assert!(!token.cancellation.is_cancelled());
        assert!(!registry.is_current(&token));
        Ok(())
    }

    #[test]
    fn binding_a_legacy_scan_preserves_generation_and_enforces_identity_and_source_bound()
    -> Result<(), ScanAdmissionError> {
        let mut registry = ScanAdmissionRegistry::default();
        let root = Uuid::new_v4();
        let legacy = registry.register(Uuid::new_v4(), None)?;
        registry.bind_source(&legacy, root)?;
        assert!(matches!(
            registry.bind_source(&legacy, Uuid::new_v4()),
            Err(ScanAdmissionError::SourceIdentity)
        ));
        let second = registry.register(Uuid::new_v4(), Some(root))?;
        let third = registry.register(Uuid::new_v4(), None)?;
        assert!(matches!(
            registry.bind_source(&third, root),
            Err(ScanAdmissionError::SourceCapacity(_))
        ));
        registry.release(&second);
        registry.bind_source(&third, root)?;
        assert_eq!(registry.cancel_source(root).len(), 2);
        Ok(())
    }
}
