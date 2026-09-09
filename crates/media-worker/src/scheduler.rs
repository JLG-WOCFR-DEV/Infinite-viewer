use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

use atlas_media_protocol::{MediaJob, MediaJobKey};
use thiserror::Error;
use uuid::Uuid;

pub const MAX_QUEUED_MEDIA_JOBS: usize = 16_384;

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerError {
    #[error("media scheduler queue is full")]
    QueueFull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerSnapshot {
    pub queued_jobs: usize,
    pub active_keys: usize,
    pub cancelled_jobs: usize,
    pub superseded_jobs: u64,
}

#[derive(Debug, Default)]
pub struct MediaScheduler {
    queue: BTreeMap<QueueOrder, QueuedJob>,
    latest_by_key: HashMap<MediaJobKey, QueueOrder>,
    order_by_job_id: HashMap<Uuid, QueueOrder>,
    next_sequence: u64,
    superseded_jobs: u64,
}

impl MediaScheduler {
    /// Adds a job while preserving the latest-wins ordering contract.
    ///
    /// # Errors
    ///
    /// Returns [`SchedulerError::QueueFull`] when the bounded queue already contains the maximum
    /// number of distinct active jobs.
    pub fn submit(&mut self, job: MediaJob) -> Result<(), SchedulerError> {
        let key = job.key();
        let replaced_order = self.latest_by_key.get(&key).copied();
        if replaced_order.is_none() && self.queue.len() >= MAX_QUEUED_MEDIA_JOBS {
            return Err(SchedulerError::QueueFull);
        }
        if let Some(previous_order) = replaced_order
            && let Some(previous) = self.remove_order(previous_order)
            && previous.job.id != job.id
        {
            self.superseded_jobs = self.superseded_jobs.saturating_add(1);
        }
        if let Some(previous_order) = self.order_by_job_id.get(&job.id).copied() {
            self.remove_order(previous_order);
        }

        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1);
        let order = QueueOrder {
            priority: job.priority,
            sequence,
        };
        self.latest_by_key.insert(key.clone(), order);
        self.order_by_job_id.insert(job.id, order);
        self.queue.insert(order, QueuedJob { key, job });
        Ok(())
    }

    pub fn cancel(&mut self, job_id: Uuid) {
        if let Some(order) = self.order_by_job_id.get(&job_id).copied() {
            self.remove_order(order);
        }
    }

    pub fn pop_next(&mut self) -> Option<MediaJob> {
        let (order, queued) = self.queue.pop_last()?;
        self.order_by_job_id.remove(&queued.job.id);
        self.remove_active_key_if_matches(&queued.key, order);
        Some(queued.job)
    }

    #[must_use]
    pub fn snapshot(&self) -> SchedulerSnapshot {
        SchedulerSnapshot {
            queued_jobs: self.queue.len(),
            active_keys: self.latest_by_key.len(),
            cancelled_jobs: 0,
            superseded_jobs: self.superseded_jobs,
        }
    }

    fn remove_active_key_if_matches(&mut self, key: &MediaJobKey, order: QueueOrder) {
        if self.latest_by_key.get(key) == Some(&order) {
            self.latest_by_key.remove(key);
        }
    }

    fn remove_order(&mut self, order: QueueOrder) -> Option<QueuedJob> {
        let queued = self.queue.remove(&order)?;
        self.order_by_job_id.remove(&queued.job.id);
        self.remove_active_key_if_matches(&queued.key, order);
        Some(queued)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QueueOrder {
    priority: atlas_media_protocol::JobPriority,
    sequence: u64,
}

impl Ord for QueueOrder {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| other.sequence.cmp(&self.sequence))
    }
}

impl PartialOrd for QueueOrder {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct QueuedJob {
    key: MediaJobKey,
    job: MediaJob,
}

#[cfg(test)]
mod tests {
    use atlas_media_protocol::{JobPriority, MediaJob, MediaJobKind, MediaSource};
    use std::path::PathBuf;

    use uuid::Uuid;

    use super::{MAX_QUEUED_MEDIA_JOBS, MediaScheduler, SchedulerError};

    fn test_absolute_path() -> PathBuf {
        #[cfg(windows)]
        {
            PathBuf::from(r"C:\infinite-viewer-fixture\image.jpg")
        }
        #[cfg(not(windows))]
        {
            PathBuf::from("/tmp/image.jpg")
        }
    }

    fn job(
        asset_id: Uuid,
        priority: JobPriority,
        max_edge: u16,
    ) -> Result<MediaJob, atlas_media_protocol::NativeWireError> {
        Ok(MediaJob {
            id: Uuid::new_v4(),
            asset_id,
            priority,
            geometry_revision: 0,
            source: MediaSource::from_absolute_path(&test_absolute_path(), None, None, None)?,
            kind: MediaJobKind::DecodePreview { max_edge },
        })
    }

    #[test]
    fn older_focus_job_runs_before_a_newer_focus_job() -> Result<(), Box<dyn std::error::Error>> {
        let asset = Uuid::new_v4();
        let browse = job(asset, JobPriority::Focus, 160)?;
        let detail = job(asset, JobPriority::Focus, 4_096)?;
        let browse_id = browse.id;
        let detail_id = detail.id;
        let mut scheduler = MediaScheduler::default();
        scheduler.submit(browse)?;
        scheduler.submit(detail)?;

        assert_eq!(scheduler.pop_next().map(|value| value.id), Some(browse_id));
        assert_eq!(scheduler.pop_next().map(|value| value.id), Some(detail_id));
        Ok(())
    }

    #[test]
    fn pops_focus_before_background_jobs() -> Result<(), Box<dyn std::error::Error>> {
        let asset = Uuid::new_v4();
        let mut scheduler = MediaScheduler::default();
        scheduler.submit(job(asset, JobPriority::Metadata, 160)?)?;
        scheduler.submit(job(Uuid::new_v4(), JobPriority::Focus, 1_280)?)?;

        assert_eq!(
            scheduler.pop_next().map(|value| value.priority),
            Some(JobPriority::Focus)
        );
        Ok(())
    }

    #[test]
    fn latest_equivalent_job_supersedes_older_request() -> Result<(), Box<dyn std::error::Error>> {
        let asset = Uuid::new_v4();
        let first = job(asset, JobPriority::Visible, 640)?;
        let second = job(asset, JobPriority::Focus, 640)?;
        let second_id = second.id;
        let mut scheduler = MediaScheduler::default();
        scheduler.submit(first)?;
        scheduler.submit(second)?;

        assert_eq!(scheduler.snapshot().superseded_jobs, 1);
        assert_eq!(scheduler.snapshot().queued_jobs, 1);
        assert_eq!(scheduler.pop_next().map(|value| value.id), Some(second_id));
        assert!(scheduler.pop_next().is_none());
        Ok(())
    }

    #[test]
    fn cancellation_removes_job_from_delivery() -> Result<(), Box<dyn std::error::Error>> {
        let queued = job(Uuid::new_v4(), JobPriority::Visible, 640)?;
        let queued_id = queued.id;
        let mut scheduler = MediaScheduler::default();
        scheduler.submit(queued)?;
        scheduler.cancel(queued_id);

        assert_eq!(scheduler.snapshot().queued_jobs, 0);
        assert_eq!(scheduler.snapshot().cancelled_jobs, 0);
        assert!(scheduler.pop_next().is_none());
        Ok(())
    }

    #[test]
    fn rejects_unbounded_unique_queue_growth() -> Result<(), Box<dyn std::error::Error>> {
        let mut scheduler = MediaScheduler::default();
        for index in 0..MAX_QUEUED_MEDIA_JOBS {
            scheduler.submit(job(
                Uuid::from_u128(index as u128 + 1),
                JobPriority::Visible,
                640,
            )?)?;
        }
        let replacement = job(Uuid::from_u128(1), JobPriority::Focus, 640)?;
        scheduler.submit(replacement)?;
        assert_eq!(scheduler.snapshot().queued_jobs, MAX_QUEUED_MEDIA_JOBS);
        assert_eq!(
            scheduler.submit(job(Uuid::new_v4(), JobPriority::Visible, 640)?),
            Err(SchedulerError::QueueFull)
        );
        assert_eq!(scheduler.snapshot().queued_jobs, MAX_QUEUED_MEDIA_JOBS);
        scheduler.cancel(Uuid::new_v4());
        assert_eq!(scheduler.snapshot().cancelled_jobs, 0);
        Ok(())
    }
}
