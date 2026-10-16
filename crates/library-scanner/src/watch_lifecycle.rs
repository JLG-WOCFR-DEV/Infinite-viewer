//! A watch generation owns at most one queued/running rescan. No executor or IPC.
use crate::ScanAdmissionToken;

pub const MAX_WATCHED_ROOTS: usize = 24;

/// Bounded root ownership, independent of a platform backend or executor.
#[derive(Debug)]
pub struct WatchRegistry<T> {
    entries: std::collections::HashMap<Uuid, T>,
}

impl<T> Default for WatchRegistry<T> {
    fn default() -> Self {
        Self {
            entries: std::collections::HashMap::new(),
        }
    }
}

impl<T> WatchRegistry<T> {
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    #[must_use]
    pub fn get(&self, root: &Uuid) -> Option<&T> {
        self.entries.get(root)
    }
    pub fn keys(&self) -> impl Iterator<Item = &Uuid> {
        self.entries.keys()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Uuid, &T)> {
        self.entries.iter()
    }

    /// # Errors
    /// Rejects a new root at capacity, without changing existing ownership.
    pub fn ensure_capacity(&self, root: Uuid) -> Result<(), &'static str> {
        if !self.entries.contains_key(&root) && self.entries.len() >= MAX_WATCHED_ROOTS {
            return Err("at most 24 library sources can be watched");
        }
        Ok(())
    }
    /// # Errors
    /// Rejects a new root at capacity; replacement preserves all other roots.
    pub fn insert(&mut self, root: Uuid, value: T) -> Result<Option<T>, &'static str> {
        self.ensure_capacity(root)?;
        Ok(self.entries.insert(root, value))
    }
    pub fn remove(&mut self, root: &Uuid) -> Option<T> {
        self.entries.remove(root)
    }
}
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct WatchLease {
    pub root_id: Uuid,
    pub watch_id: Uuid,
    active: Arc<AtomicBool>,
    scan: Arc<Mutex<Option<ScanAdmissionToken>>>,
}

impl WatchLease {
    #[must_use]
    pub fn new(root_id: Uuid, watch_id: Uuid) -> Self {
        Self {
            root_id,
            watch_id,
            active: Arc::new(AtomicBool::new(true)),
            scan: Arc::new(Mutex::new(None)),
        }
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    /// Links registration before catalogue admission. Stop and attachment share a lock.
    ///
    /// # Errors
    /// Rejects stopped generations, duplicate work and poisoned lifecycle state.
    pub fn attach_scan(&self, token: ScanAdmissionToken) -> Result<WatchScanGuard, &'static str> {
        let mut scan = self.scan.lock().map_err(|_| "watch scan lock is poisoned")?;
        if !self.is_active() || !token.is_valid() {
            let _ = token.invalidate();
            return Err("watch generation is stopped");
        }
        if scan.is_some() {
            return Err("watch generation already owns a rescan");
        }
        let generation_id = token.generation_id;
        *scan = Some(token);
        drop(scan);
        Ok(WatchScanGuard {
            lease: self.clone(),
            generation_id,
        })
    }

    /// Stops future work and invalidates both enumeration and late publication.
    ///
    /// # Errors
    /// Reports poisoned state after marking the generation inactive.
    pub fn stop(&self) -> Result<(), &'static str> {
        self.active.store(false, Ordering::Release);
        let scan = self.scan.lock().map_err(|_| "watch scan lock is poisoned")?;
        if let Some(token) = scan.as_ref() {
            let _ = token.invalidate();
        }
        drop(scan);
        Ok(())
    }
}

#[derive(Debug)]
pub struct WatchScanGuard {
    lease: WatchLease,
    generation_id: Uuid,
}

impl Drop for WatchScanGuard {
    fn drop(&mut self) {
        if let Ok(mut scan) = self.lease.scan.lock()
            && scan
                .as_ref()
                .is_some_and(|token| token.generation_id == self.generation_id)
        {
            scan.take();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScanAdmissionRegistry;

    #[test]
    fn registry_rejects_saturation_without_evicting_a_live_source() -> Result<(), &'static str> {
        let mut registry = WatchRegistry::default();
        let roots = (0..MAX_WATCHED_ROOTS).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
        for (index, root) in roots.iter().enumerate() {
            registry.insert(*root, index)?;
        }
        let extra = Uuid::new_v4();
        assert!(registry.ensure_capacity(extra).is_err());
        assert!(registry.insert(extra, 100).is_err());
        assert_eq!(registry.len(), MAX_WATCHED_ROOTS);
        for (index, root) in roots.iter().enumerate() {
            assert_eq!(registry.get(root), Some(&index));
        }
        assert_eq!(registry.remove(&roots[0]), Some(0));
        registry.insert(extra, 100)?;
        assert_eq!(registry.len(), MAX_WATCHED_ROOTS);
        Ok(())
    }

    #[test]
    fn registry_replaces_one_generation_at_capacity_and_preserves_other_roots() -> Result<(), &'static str> {
        let mut registry = WatchRegistry::default();
        let roots = (0..MAX_WATCHED_ROOTS).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
        for (index, root) in roots.iter().enumerate() {
            registry.insert(*root, index)?;
        }
        assert_eq!(registry.insert(roots[0], 100)?, Some(0));
        assert_eq!(registry.get(&roots[1]), Some(&1));
        assert_eq!(registry.len(), MAX_WATCHED_ROOTS);
        Ok(())
    }

    #[test]
    fn stop_invalidates_queued_work_and_rejects_late_attachment() -> Result<(), Box<dyn std::error::Error>> {
        let root = Uuid::new_v4();
        let lease = WatchLease::new(root, Uuid::new_v4());
        let mut registry = ScanAdmissionRegistry::default();
        let token = registry.register(Uuid::new_v4(), Some(root))?;
        let guard = lease.attach_scan(token.clone())?;
        lease.stop()?;
        assert!(!registry.is_current(&token));
        assert!(registry.start(&token).is_err());
        drop(guard);
        registry.release(&token);
        let late = registry.register(Uuid::new_v4(), Some(root))?;
        assert!(lease.attach_scan(late.clone()).is_err());
        assert!(!late.is_valid());
        Ok(())
    }

    #[test]
    fn completion_winner_cannot_publish_after_stop_and_replacement_is_independent()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = Uuid::new_v4();
        let old = WatchLease::new(root, Uuid::new_v4());
        let replacement = WatchLease::new(root, Uuid::new_v4());
        let mut registry = ScanAdmissionRegistry::default();
        let token = registry.register(Uuid::new_v4(), Some(root))?;
        let guard = old.attach_scan(token.clone())?;
        assert!(token.cancellation.try_begin_completion());
        old.stop()?;
        assert!(!token.cancellation.is_cancelled());
        assert!(!token.is_valid());
        assert!(replacement.is_active());
        drop(guard);
        registry.release(&token);
        let fresh = registry.register(Uuid::new_v4(), Some(root))?;
        let fresh_guard = replacement.attach_scan(fresh.clone())?;
        assert!(fresh.is_valid());
        drop(fresh_guard);
        let next = registry.register(Uuid::new_v4(), Some(root))?;
        let _next_guard = replacement.attach_scan(next)?;
        Ok(())
    }

    #[test]
    fn one_watch_does_not_cancel_another_and_duplicate_attachment_is_rejected()
    -> Result<(), Box<dyn std::error::Error>> {
        let first_root = Uuid::new_v4();
        let other_root = Uuid::new_v4();
        let first = WatchLease::new(first_root, Uuid::new_v4());
        let other = WatchLease::new(other_root, Uuid::new_v4());
        let mut registry = ScanAdmissionRegistry::default();
        let token = registry.register(Uuid::new_v4(), Some(first_root))?;
        let other_token = registry.register(Uuid::new_v4(), Some(other_root))?;
        let _guard = first.attach_scan(token.clone())?;
        let _other_guard = other.attach_scan(other_token.clone())?;
        assert!(first.attach_scan(token.clone()).is_err());
        first.stop()?;
        assert!(!token.is_valid());
        assert!(other_token.is_valid());
        Ok(())
    }
}
