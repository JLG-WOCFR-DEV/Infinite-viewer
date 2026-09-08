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
        if next_bytes > self.max_bytes_per_frame || next_uploads > self.max_uploads_per_frame {
            self.deferred_uploads = self.deferred_uploads.saturating_add(1);
            return false;
        }

        self.used_bytes = next_bytes;
        self.used_uploads = next_uploads;
        true
    }

    pub const fn record_deferred(&mut self) {
        self.deferred_uploads = self.deferred_uploads.saturating_add(1);
    }

    #[must_use]
    pub const fn remaining_bytes(self) -> u64 {
        self.max_bytes_per_frame.saturating_sub(self.used_bytes)
    }

    #[must_use]
    pub const fn remaining_uploads(self) -> u32 {
        self.max_uploads_per_frame.saturating_sub(self.used_uploads)
    }

    /// Number of RGBA8 rows that fit in `remaining_bytes` for a `width`-wide strip.
    #[must_use]
    pub fn atlas_strip_row_count(width: u32, remaining_bytes: u64) -> u32 {
        let stride = u64::from(width).saturating_mul(4);
        remaining_bytes
            .checked_div(stride)
            .map_or(0, |rows| u32::try_from(rows).unwrap_or(u32::MAX))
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
    fn atlas_strips_fit_the_frame_budget_instead_of_raising_it() {
        assert_eq!(
            UploadBudget::atlas_strip_row_count(2_048, 8 * 1_024 * 1_024),
            1_024
        );
        assert_eq!(
            UploadBudget::atlas_strip_row_count(2_048, 8 * 1_024 * 1_024 - 1),
            1_023
        );
        assert_eq!(UploadBudget::atlas_strip_row_count(0, 8 * 1_024 * 1_024), 0);
        let mut budget = UploadBudget::new(8 * 1_024 * 1_024, 2);
        let first_rows = UploadBudget::atlas_strip_row_count(2_048, budget.remaining_bytes());
        let first_bytes = u64::from(first_rows) * 2_048 * 4;
        assert!(budget.try_reserve(first_bytes));
        let second_rows = UploadBudget::atlas_strip_row_count(2_048, budget.remaining_bytes());
        assert_eq!(second_rows, 0);
        assert_eq!(budget.remaining_uploads(), 1);
    }
}
