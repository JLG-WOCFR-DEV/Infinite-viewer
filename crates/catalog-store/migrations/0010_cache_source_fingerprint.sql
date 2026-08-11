ALTER TABLE cache_entries
  ADD COLUMN source_location_id BLOB REFERENCES asset_locations(location_id) ON DELETE CASCADE;

ALTER TABLE cache_entries
  ADD COLUMN source_file_id_key BLOB;

ALTER TABLE cache_entries
  ADD COLUMN source_byte_size INTEGER CHECK(source_byte_size IS NULL OR source_byte_size >= 0);

ALTER TABLE cache_entries
  ADD COLUMN source_modified_at INTEGER;

CREATE INDEX cache_entries_source_location_idx
  ON cache_entries(source_location_id)
  WHERE source_location_id IS NOT NULL;
