ALTER TABLE boards
  ADD COLUMN root_id BLOB REFERENCES roots(id) ON DELETE CASCADE;

ALTER TABLE boards
  ADD COLUMN is_default INTEGER NOT NULL DEFAULT 0 CHECK(is_default IN (0, 1));

ALTER TABLE board_nodes
  ADD COLUMN location_id BLOB REFERENCES asset_locations(location_id) ON DELETE CASCADE;

CREATE UNIQUE INDEX IF NOT EXISTS boards_default_root_idx
  ON boards(root_id)
  WHERE root_id IS NOT NULL AND is_default = 1;

CREATE INDEX IF NOT EXISTS boards_root_idx
  ON boards(root_id, updated_at DESC)
  WHERE root_id IS NOT NULL;

CREATE UNIQUE INDEX IF NOT EXISTS board_nodes_location_idx
  ON board_nodes(board_id, location_id)
  WHERE location_id IS NOT NULL;
