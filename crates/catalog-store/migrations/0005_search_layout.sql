CREATE INDEX asset_locations_root_layout_idx
  ON asset_locations(root_id, relative_path COLLATE NOCASE, asset_id);
