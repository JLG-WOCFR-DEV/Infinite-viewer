ALTER TABLE roots ADD COLUMN path_key BLOB;
ALTER TABLE roots ADD COLUMN path_display TEXT;
ALTER TABLE roots ADD COLUMN directory_file_id_key BLOB;
ALTER TABLE roots ADD COLUMN path_key_verified INTEGER NOT NULL DEFAULT 0
  CHECK(
    (path_key_verified = 0 AND path_key IS NULL)
    OR (path_key_verified = 1 AND path_key IS NOT NULL)
  );

ALTER TABLE asset_locations RENAME TO asset_locations_v6;

CREATE TABLE asset_locations_v7 (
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
  last_seen_scan_id BLOB CHECK(last_seen_scan_id IS NULL OR length(last_seen_scan_id) = 16),
  UNIQUE(asset_id, root_id, relative_path),
  UNIQUE(root_id, relative_path)
) STRICT;
