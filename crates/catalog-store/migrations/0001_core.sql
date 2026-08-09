CREATE TABLE IF NOT EXISTS roots (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  path TEXT NOT NULL UNIQUE,
  volume_id TEXT,
  created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS assets (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  content_hash TEXT,
  media_type TEXT NOT NULL,
  width INTEGER CHECK(width IS NULL OR width > 0),
  height INTEGER CHECK(height IS NULL OR height > 0),
  captured_at INTEGER,
  rating INTEGER NOT NULL DEFAULT 0 CHECK(rating BETWEEN 0 AND 5),
  favorite INTEGER NOT NULL DEFAULT 0 CHECK(favorite IN (0, 1)),
  label TEXT,
  missing INTEGER NOT NULL DEFAULT 0 CHECK(missing IN (0, 1)),
  geometry_revision INTEGER NOT NULL DEFAULT 0 CHECK(geometry_revision >= 0),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX IF NOT EXISTS assets_content_hash_unique
  ON assets(content_hash)
  WHERE content_hash IS NOT NULL;
CREATE INDEX IF NOT EXISTS assets_captured_at_idx ON assets(captured_at);
CREATE INDEX IF NOT EXISTS assets_rating_idx ON assets(rating);
CREATE INDEX IF NOT EXISTS assets_favorite_idx ON assets(favorite);

CREATE TABLE IF NOT EXISTS asset_locations (
  asset_id BLOB NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  root_id BLOB NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
  relative_path TEXT NOT NULL,
  file_id TEXT,
  byte_size INTEGER NOT NULL CHECK(byte_size >= 0),
  modified_at INTEGER NOT NULL,
  last_seen_at INTEGER NOT NULL,
  PRIMARY KEY (asset_id, root_id, relative_path)
) STRICT;

CREATE UNIQUE INDEX IF NOT EXISTS asset_locations_path_unique
  ON asset_locations(root_id, relative_path);
CREATE INDEX IF NOT EXISTS asset_locations_file_id_idx
  ON asset_locations(root_id, file_id)
  WHERE file_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS asset_metadata (
  asset_id BLOB NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  namespace TEXT NOT NULL,
  key TEXT NOT NULL,
  value_json TEXT NOT NULL CHECK(json_valid(value_json)),
  PRIMARY KEY (asset_id, namespace, key)
) STRICT;

CREATE TABLE IF NOT EXISTS collections (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  parent_id BLOB REFERENCES collections(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  kind TEXT NOT NULL CHECK(kind IN ('manual', 'smart', 'folder')),
  query_json TEXT CHECK(query_json IS NULL OR json_valid(query_json)),
  sort_order INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS collections_parent_idx ON collections(parent_id, sort_order);

CREATE TABLE IF NOT EXISTS collection_items (
  collection_id BLOB NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
  asset_id BLOB NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  position INTEGER NOT NULL DEFAULT 0,
  added_at INTEGER NOT NULL,
  PRIMARY KEY (collection_id, asset_id)
) STRICT;

CREATE INDEX IF NOT EXISTS collection_items_position_idx
  ON collection_items(collection_id, position);

CREATE TABLE IF NOT EXISTS boards (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  name TEXT NOT NULL,
  camera_x REAL NOT NULL DEFAULT 0,
  camera_y REAL NOT NULL DEFAULT 0,
  camera_log2_zoom REAL NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS board_nodes (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  board_id BLOB NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  asset_id BLOB REFERENCES assets(id) ON DELETE SET NULL,
  parent_id BLOB REFERENCES board_nodes(id) ON DELETE CASCADE,
  node_kind TEXT NOT NULL CHECK(node_kind IN ('asset', 'stack', 'group', 'note')),
  x REAL NOT NULL,
  y REAL NOT NULL,
  width REAL NOT NULL CHECK(width >= 0),
  height REAL NOT NULL CHECK(height >= 0),
  rotation_degrees REAL NOT NULL DEFAULT 0,
  z_order INTEGER NOT NULL DEFAULT 0,
  locked INTEGER NOT NULL DEFAULT 0 CHECK(locked IN (0, 1)),
  collapsed INTEGER NOT NULL DEFAULT 0 CHECK(collapsed IN (0, 1)),
  payload_json TEXT CHECK(payload_json IS NULL OR json_valid(payload_json)),
  updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS board_nodes_board_z_idx ON board_nodes(board_id, z_order);
CREATE INDEX IF NOT EXISTS board_nodes_asset_idx ON board_nodes(asset_id);

CREATE TABLE IF NOT EXISTS tags (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  parent_id BLOB REFERENCES tags(id) ON DELETE SET NULL,
  name TEXT NOT NULL COLLATE NOCASE,
  normalized_name TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  UNIQUE(parent_id, normalized_name)
) STRICT;

CREATE TABLE IF NOT EXISTS asset_tags (
  asset_id BLOB NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  tag_id BLOB NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  assigned_at INTEGER NOT NULL,
  PRIMARY KEY (asset_id, tag_id)
) STRICT;

CREATE INDEX IF NOT EXISTS asset_tags_tag_idx ON asset_tags(tag_id, asset_id);

CREATE TABLE IF NOT EXISTS geometry_edits (
  asset_id BLOB PRIMARY KEY NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  quarter_turns INTEGER NOT NULL DEFAULT 0 CHECK(quarter_turns BETWEEN 0 AND 3),
  flip_horizontal INTEGER NOT NULL DEFAULT 0 CHECK(flip_horizontal IN (0, 1)),
  flip_vertical INTEGER NOT NULL DEFAULT 0 CHECK(flip_vertical IN (0, 1)),
  straighten_degrees REAL NOT NULL DEFAULT 0 CHECK(straighten_degrees BETWEEN -45 AND 45),
  crop_x REAL,
  crop_y REAL,
  crop_width REAL,
  crop_height REAL,
  revision INTEGER NOT NULL CHECK(revision >= 0),
  updated_at INTEGER NOT NULL,
  CHECK(
    (crop_x IS NULL AND crop_y IS NULL AND crop_width IS NULL AND crop_height IS NULL)
    OR
    (crop_x BETWEEN 0 AND 1 AND crop_y BETWEEN 0 AND 1
      AND crop_width > 0 AND crop_width <= 1
      AND crop_height > 0 AND crop_height <= 1
      AND crop_x + crop_width <= 1.000001
      AND crop_y + crop_height <= 1.000001)
  )
) STRICT;

CREATE TABLE IF NOT EXISTS cache_entries (
  cache_key TEXT PRIMARY KEY NOT NULL,
  asset_id BLOB NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  representation TEXT NOT NULL,
  lod INTEGER NOT NULL CHECK(lod > 0),
  geometry_revision INTEGER NOT NULL CHECK(geometry_revision >= 0),
  color_space TEXT NOT NULL,
  relative_path TEXT NOT NULL,
  byte_size INTEGER NOT NULL CHECK(byte_size >= 0),
  last_accessed_at INTEGER NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS cache_entries_asset_idx
  ON cache_entries(asset_id, representation, lod, geometry_revision);
CREATE INDEX IF NOT EXISTS cache_entries_lru_idx ON cache_entries(last_accessed_at);

CREATE TABLE IF NOT EXISTS import_jobs (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  root_id BLOB REFERENCES roots(id) ON DELETE SET NULL,
  state TEXT NOT NULL CHECK(state IN ('queued', 'running', 'paused', 'completed', 'failed', 'cancelled')),
  discovered_count INTEGER NOT NULL DEFAULT 0 CHECK(discovered_count >= 0),
  completed_count INTEGER NOT NULL DEFAULT 0 CHECK(completed_count >= 0),
  error_count INTEGER NOT NULL DEFAULT 0 CHECK(error_count >= 0),
  last_error TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS saved_searches (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  name TEXT NOT NULL,
  query_json TEXT NOT NULL CHECK(json_valid(query_json)),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
