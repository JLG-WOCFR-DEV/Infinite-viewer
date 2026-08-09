use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

use atlas_media_protocol::{MediaJob, MediaJobKey};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerSnapshot {
    pub queued_jobs: usize,
    pub active_keys: usize,
    pub cancelled_jobs: usize,
    pub superseded_jobs: u64,
}

#[derive(Debug, Default)]
pub struct MediaScheduler {
    queue: BinaryHeap<QueuedJob>,
    latest_by_key: HashMap<MediaJobKey, Uuid>,
    cancelled: HashSet<Uuid>,
    next_sequence: u64,
    superseded_jobs: u64,
}

impl MediaScheduler {
    pub fn submit(&mut self, job: MediaJob) {
        let key = job.key();
        if let Some(previous_id) = self.latest_by_key.insert(key.clone(), job.id)
            && previous_id != job.id
        {
            self.cancelled.insert(previous_id);
            self.superseded_jobs = self.superseded_jobs.saturating_add(1);
        }

        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1);
        self.queue.push(QueuedJob { sequence, key, job });
    }

    pub fn cancel(&mut self, job_id: Uuid) {
        self.cancelled.insert(job_id);
    }

    pub fn pop_next(&mut self) -> Option<MediaJob> {
        while let Some(queued) = self.queue.pop() {
            if self.cancelled.remove(&queued.job.id) {
                self.remove_active_key_if_matches(&queued.key, queued.job.id);
                continue;
            }
            if self.latest_by_key.get(&queued.key) != Some(&queued.job.id) {
                continue;
            }

            self.latest_by_key.remove(&queued.key);
            return Some(queued.job);
        }
        None
    }

    #[must_use]
    pub fn snapshot(&self) -> SchedulerSnapshot {
        SchedulerSnapshot {
            queued_jobs: self.queue.len(),
            active_keys: self.latest_by_key.len(),
            cancelled_jobs: self.cancelled.len(),
            superseded_jobs: self.superseded_jobs,
        }
    }

    fn remove_active_key_if_matches(&mut self, key: &MediaJobKey, job_id: Uuid) {
        if self.latest_by_key.get(key) == Some(&job_id) {
            self.latest_by_key.remove(key);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct QueuedJob {
    sequence: u64,
    key: MediaJobKey,
    job: MediaJob,
}

impl Ord for QueuedJob {
    fn cmp(&self, other: &Self) -> Ordering {
        self.job
            .priority
            .cmp(&other.job.priority)
            .then_with(|| other.sequence.cmp(&self.sequence))
    }
}

impl PartialOrd for QueuedJob {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use atlas_media_protocol::{JobPriority, MediaJob, MediaJobKind, MediaSource};
    use uuid::Uuid;

    use super::MediaScheduler;

    fn job(asset_id: Uuid, priority: JobPriority, max_edge: u16) -> MediaJob {
        MediaJob {
            id: Uuid::new_v4(),
            asset_id,
            priority,
            geometry_revision: 0,
            source: MediaSource {
                path: "/tmp/image.jpg".to_owned(),
                expected_byte_size: None,
                expected_modified_at_ms: None,
            },
            kind: MediaJobKind::DecodePreview { max_edge },
        }
    }

    #[test]
    fn pops_focus_before_background_jobs() {
        let asset = Uuid::new_v4();
        let mut scheduler = MediaScheduler::default();
        scheduler.submit(job(asset, JobPriority::Metadata, 160));
        scheduler.submit(job(Uuid::new_v4(), JobPriority::Focus, 1_280));

        assert_eq!(
            scheduler.pop_next().map(|value| value.priority),
            Some(JobPriority::Focus)
        );
    }

    #[test]
    fn latest_equivalent_job_supersedes_older_request() {
        let asset = Uuid::new_v4();
        let first = job(asset, JobPriority::Visible, 640);
        let second = job(asset, JobPriority::Focus, 640);
        let second_id = second.id;
        let mut scheduler = MediaScheduler::default();
        scheduler.submit(first);
        scheduler.submit(second);

        assert_eq!(scheduler.snapshot().superseded_jobs, 1);
        assert_eq!(scheduler.pop_next().map(|value| value.id), Some(second_id));
        assert!(scheduler.pop_next().is_none());
    }

    #[test]
    fn cancellation_removes_job_from_delivery() {
        let queued = job(Uuid::new_v4(), JobPriority::Visible, 640);
        let queued_id = queued.id;
        let mut scheduler = MediaScheduler::default();
        scheduler.submit(queued);
        scheduler.cancel(queued_id);

        assert!(scheduler.pop_next().is_none());
    }
}
