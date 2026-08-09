ALTER TABLE asset_locations ADD COLUMN asset_id_search TEXT;

UPDATE asset_locations
SET asset_id_search = lower(
  substr(hex(asset_id), 1, 8) || '-' ||
  substr(hex(asset_id), 9, 4) || '-' ||
  substr(hex(asset_id), 13, 4) || '-' ||
  substr(hex(asset_id), 17, 4) || '-' ||
  substr(hex(asset_id), 21, 12)
);

CREATE INDEX asset_locations_root_search_idx
  ON asset_locations(root_id, asset_id_search);
