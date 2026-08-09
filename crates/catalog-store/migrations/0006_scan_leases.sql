CREATE TABLE active_root_scans (
  root_id BLOB PRIMARY KEY NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
  scan_id BLOB NOT NULL UNIQUE CHECK(length(scan_id) = 16),
  started_at INTEGER NOT NULL,
  lease_expires_at INTEGER NOT NULL,
  processed_count INTEGER NOT NULL CHECK(processed_count >= 0),
  total_count INTEGER NOT NULL CHECK(total_count >= 0),
  discovered_count INTEGER NOT NULL CHECK(discovered_count >= 0),
  issue_count INTEGER NOT NULL CHECK(issue_count >= 0),
  CHECK(processed_count <= total_count)
) STRICT;

CREATE INDEX active_root_scans_expiry_idx
  ON active_root_scans(lease_expires_at);

ALTER TABLE asset_locations
  ADD COLUMN last_seen_scan_id BLOB CHECK(last_seen_scan_id IS NULL OR length(last_seen_scan_id) = 16);

CREATE INDEX asset_locations_root_scan_idx
  ON asset_locations(root_id, last_seen_scan_id);
