#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadBudgetSnapshot {
    pub used_bytes: u64,
    pub max_bytes: u64,
    pub used_uploads: u32,
    pub max_uploads: u32,
    pub deferred_uploads: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadBudget {
    max_bytes_per_frame: u64,
    max_uploads_per_frame: u32,
    used_bytes: u64,
    used_uploads: u32,
    deferred_uploads: u64,
}

impl UploadBudget {
    #[must_use]
    pub const fn new(max_bytes_per_frame: u64, max_uploads_per_frame: u32) -> Self {
        Self {
            max_bytes_per_frame,
            max_uploads_per_frame,
            used_bytes: 0,
            used_uploads: 0,
            deferred_uploads: 0,
        }
    }

    pub const fn begin_frame(&mut self) {
        self.used_bytes = 0;
        self.used_uploads = 0;
    }

    pub const fn try_reserve(&mut self, bytes: u64) -> bool {
        let next_bytes = self.used_bytes.saturating_add(bytes);
        let next_uploads = self.used_uploads.saturating_add(1);
        // Always permit the first upload of a frame even if it exceeds the byte cap,
        // so a single large preview can never permanently stall the upload queue.
        if next_uploads > self.max_uploads_per_frame
            || (self.used_uploads > 0 && next_bytes > self.max_bytes_per_frame)
        {
            self.deferred_uploads = self.deferred_uploads.saturating_add(1);
            return false;
        }

        self.used_bytes = next_bytes;
        self.used_uploads = next_uploads;
        true
    }

    #[must_use]
    pub const fn snapshot(self) -> UploadBudgetSnapshot {
        UploadBudgetSnapshot {
            used_bytes: self.used_bytes,
            max_bytes: self.max_bytes_per_frame,
            used_uploads: self.used_uploads,
            max_uploads: self.max_uploads_per_frame,
            deferred_uploads: self.deferred_uploads,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::UploadBudget;

    #[test]
    fn enforces_byte_and_operation_limits() {
        let mut budget = UploadBudget::new(1_024, 2);
        assert!(budget.try_reserve(512));
        assert!(budget.try_reserve(512));
        assert!(!budget.try_reserve(1));

        let snapshot = budget.snapshot();
        assert_eq!(snapshot.used_bytes, 1_024);
        assert_eq!(snapshot.used_uploads, 2);
        assert_eq!(snapshot.deferred_uploads, 1);
    }

    #[test]
    fn resets_per_frame_without_losing_deferred_counter() {
        let mut budget = UploadBudget::new(100, 1);
        assert!(budget.try_reserve(100));
        assert!(!budget.try_reserve(1));
        budget.begin_frame();
        assert!(budget.try_reserve(50));
        assert_eq!(budget.snapshot().deferred_uploads, 1);
    }

    #[test]
    fn allows_first_oversized_upload_per_frame_without_deadlock() {
        let mut budget = UploadBudget::new(8 * 1_024 * 1_024, 2);
        assert!(budget.try_reserve(12 * 1_024 * 1_024));
        assert!(!budget.try_reserve(1_024));
        assert_eq!(budget.snapshot().used_uploads, 1);
        assert_eq!(budget.snapshot().deferred_uploads, 1);

        budget.begin_frame();
        assert!(budget.try_reserve(1_024));
        assert_eq!(budget.snapshot().used_uploads, 1);

        let mut zero_uploads = UploadBudget::new(8 * 1_024 * 1_024, 0);
        assert!(!zero_uploads.try_reserve(1_024));
    }
}
