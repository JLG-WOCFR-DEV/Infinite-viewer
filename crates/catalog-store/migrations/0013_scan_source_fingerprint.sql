ALTER TABLE asset_locations
  ADD COLUMN modified_at_seconds INTEGER;

ALTER TABLE asset_locations
  ADD COLUMN modified_at_nanoseconds INTEGER
    CHECK(
      (modified_at_seconds IS NULL) = (modified_at_nanoseconds IS NULL)
      AND
      (modified_at_nanoseconds IS NULL OR modified_at_nanoseconds BETWEEN 0 AND 999999999)
    );

ALTER TABLE scan_observations
  ADD COLUMN modified_at_seconds INTEGER;

ALTER TABLE scan_observations
  ADD COLUMN modified_at_nanoseconds INTEGER
    CHECK(
      (modified_at_seconds IS NULL) = (modified_at_nanoseconds IS NULL)
      AND
      (modified_at_nanoseconds IS NULL OR modified_at_nanoseconds BETWEEN 0 AND 999999999)
    );

ALTER TABLE root_scan_state
  ADD COLUMN last_completed_scan_id BLOB
    CHECK(last_completed_scan_id IS NULL OR length(last_completed_scan_id) = 16);
