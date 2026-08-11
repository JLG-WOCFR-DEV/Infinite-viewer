ALTER TABLE asset_locations RENAME TO asset_locations_v7;

CREATE TABLE asset_locations_v8 (
  location_id BLOB PRIMARY KEY NOT NULL CHECK(length(location_id) = 16),
  asset_id BLOB NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  root_id BLOB NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
  relative_path TEXT NOT NULL,
  relative_path_key BLOB,
  relative_path_display TEXT NOT NULL,
  file_id TEXT,
  file_id_key BLOB,
  path_key_verified INTEGER NOT NULL DEFAULT 0
    CHECK(
      (path_key_verified = 0 AND relative_path_key IS NULL)
      OR (path_key_verified = 1 AND relative_path_key IS NOT NULL)
    ),
  byte_size INTEGER NOT NULL CHECK(byte_size >= 0),
  modified_at INTEGER NOT NULL,
  last_seen_at INTEGER NOT NULL,
  asset_id_search TEXT,
  last_seen_scan_id BLOB CHECK(last_seen_scan_id IS NULL OR length(last_seen_scan_id) = 16)
) STRICT;

CREATE UNIQUE INDEX active_root_scans_root_scan_unique
  ON active_root_scans(root_id, scan_id);

CREATE TABLE scan_observations (
  root_id BLOB NOT NULL,
  scan_id BLOB NOT NULL CHECK(length(scan_id) = 16),
  relative_path_key BLOB NOT NULL,
  relative_path_display TEXT NOT NULL,
  file_id_key BLOB,
  byte_size INTEGER NOT NULL CHECK(byte_size >= 0),
  modified_at INTEGER NOT NULL,
  media_type TEXT,
  width INTEGER,
  height INTEGER,
  CHECK(
    (media_type IS NULL AND width IS NULL AND height IS NULL)
    OR (media_type IS NOT NULL AND width IS NOT NULL AND height IS NOT NULL AND width > 0 AND height > 0)
  ),
  PRIMARY KEY(scan_id, relative_path_key),
  FOREIGN KEY(root_id, scan_id)
    REFERENCES active_root_scans(root_id, scan_id)
    ON DELETE CASCADE
) STRICT;
