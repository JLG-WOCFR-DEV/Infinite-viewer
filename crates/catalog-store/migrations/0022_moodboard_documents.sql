-- Extend the existing board model. Legacy placement uniqueness belongs to its adapter,
-- while named document nodes have independent occurrence identities. UUID-keyed
-- node and adapter tables use their primary key directly, avoiding a second rowid lookup.
ALTER TABLE boards ADD COLUMN document_kind TEXT NOT NULL DEFAULT 'legacy'
  CHECK(document_kind IN ('legacy', 'moodboard'));
ALTER TABLE boards ADD COLUMN revision INTEGER NOT NULL DEFAULT 0 CHECK(revision >= 0);
ALTER TABLE boards ADD COLUMN deleted_at INTEGER CHECK(deleted_at IS NULL OR deleted_at >= 0);

CREATE TABLE board_nodes_v22 (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  board_id BLOB NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  asset_id BLOB REFERENCES assets(id) ON DELETE SET NULL,
  parent_id BLOB REFERENCES board_nodes_v22(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
  node_kind TEXT NOT NULL CHECK(node_kind IN ('asset', 'stack', 'group', 'note')),
  x REAL NOT NULL, y REAL NOT NULL,
  width REAL NOT NULL CHECK(width >= 0), height REAL NOT NULL CHECK(height >= 0),
  rotation_degrees REAL NOT NULL DEFAULT 0,
  z_order INTEGER NOT NULL DEFAULT 0,
  locked INTEGER NOT NULL DEFAULT 0 CHECK(locked IN (0, 1)),
  collapsed INTEGER NOT NULL DEFAULT 0 CHECK(collapsed IN (0, 1)),
  payload_json TEXT CHECK(payload_json IS NULL OR json_valid(payload_json)),
  updated_at INTEGER NOT NULL,
  location_id BLOB REFERENCES asset_locations(location_id) ON DELETE SET NULL
) STRICT, WITHOUT ROWID;
INSERT INTO board_nodes_v22 SELECT * FROM board_nodes;

CREATE TABLE board_legacy_locations (
  board_id BLOB NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  location_id BLOB NOT NULL REFERENCES asset_locations(location_id) ON DELETE CASCADE,
  node_id BLOB NOT NULL UNIQUE REFERENCES board_nodes_v22(id) ON DELETE CASCADE,
  PRIMARY KEY(board_id, location_id)
) STRICT, WITHOUT ROWID;
INSERT INTO board_legacy_locations SELECT board_id, location_id, id FROM board_nodes WHERE location_id IS NOT NULL;
DROP TABLE board_nodes;
ALTER TABLE board_nodes_v22 RENAME TO board_nodes;
CREATE INDEX board_nodes_board_z_idx ON board_nodes(board_id, z_order, id);
CREATE INDEX board_nodes_asset_idx ON board_nodes(asset_id);
CREATE INDEX board_nodes_location_idx ON board_nodes(location_id) WHERE location_id IS NOT NULL;
CREATE INDEX boards_documents_idx ON boards(document_kind, deleted_at, id);

-- Relink evidence is private catalogue data and outlives removal of its source FK.
CREATE TABLE board_node_sources (
  node_id BLOB PRIMARY KEY NOT NULL REFERENCES board_nodes(id) ON DELETE CASCADE,
  original_asset_id BLOB CHECK(original_asset_id IS NULL OR length(original_asset_id) = 16),
  original_location_id BLOB CHECK(original_location_id IS NULL OR length(original_location_id) = 16),
  original_root_id BLOB CHECK(original_root_id IS NULL OR length(original_root_id) = 16),
  root_path_key BLOB,
  relative_path_key BLOB,
  file_id_key BLOB,
  byte_size INTEGER CHECK(byte_size IS NULL OR byte_size >= 0),
  modified_at_seconds INTEGER,
  modified_at_nanoseconds INTEGER CHECK(modified_at_nanoseconds IS NULL OR modified_at_nanoseconds BETWEEN 0 AND 999999999),
  relative_path_display TEXT,
  media_type TEXT,
  image_width INTEGER,
  image_height INTEGER
) STRICT, WITHOUT ROWID;
INSERT INTO board_node_sources
SELECT node.id, node.asset_id, node.location_id, location.root_id,
       root.path_key, location.relative_path_key, location.file_id_key,
       location.byte_size, location.modified_at_seconds, location.modified_at_nanoseconds,
       location.relative_path_display, asset.media_type, asset.width, asset.height
FROM board_nodes node
LEFT JOIN asset_locations location ON location.location_id = node.location_id
LEFT JOIN roots root ON root.id = location.root_id
LEFT JOIN assets asset ON asset.id = node.asset_id
WHERE node.node_kind = 'asset';

CREATE TRIGGER boards_moodboard_owner_insert BEFORE INSERT ON boards
WHEN NEW.document_kind = 'moodboard' AND (NEW.root_id IS NOT NULL OR NEW.is_default <> 0)
BEGIN SELECT RAISE(ABORT, 'moodboard cannot be owned by a catalogue root'); END;
CREATE TRIGGER boards_moodboard_owner_update BEFORE UPDATE OF document_kind, root_id, is_default ON boards
WHEN NEW.document_kind = 'moodboard' AND (NEW.root_id IS NOT NULL OR NEW.is_default <> 0)
BEGIN SELECT RAISE(ABORT, 'moodboard cannot be owned by a catalogue root'); END;
CREATE TRIGGER board_legacy_owner_insert BEFORE INSERT ON board_legacy_locations
WHEN NOT EXISTS(SELECT 1 FROM board_nodes n JOIN boards b ON b.id = n.board_id
 WHERE n.id = NEW.node_id AND n.board_id = NEW.board_id AND n.location_id = NEW.location_id
 AND b.document_kind = 'legacy')
BEGIN SELECT RAISE(ABORT, 'legacy mapping ownership mismatch'); END;
CREATE TRIGGER board_legacy_owner_update BEFORE UPDATE ON board_legacy_locations
WHEN NOT EXISTS(SELECT 1 FROM board_nodes n JOIN boards b ON b.id = n.board_id
 WHERE n.id = NEW.node_id AND n.board_id = NEW.board_id AND n.location_id = NEW.location_id
 AND b.document_kind = 'legacy')
BEGIN SELECT RAISE(ABORT, 'legacy mapping ownership mismatch'); END;
