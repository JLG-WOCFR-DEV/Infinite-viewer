-- No root is chosen implicitly and no legacy catalogue or Canvas row is changed.
CREATE TABLE chosen_sources (
  root_id BLOB PRIMARY KEY NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
  name TEXT NOT NULL CHECK(length(trim(name)) BETWEEN 1 AND 80),
  position INTEGER NOT NULL UNIQUE CHECK(position >= 0),
  chosen_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE source_queries (
  id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 16),
  revision INTEGER NOT NULL DEFAULT 0 CHECK(revision >= 0),
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE source_query_members (
  query_id BLOB NOT NULL REFERENCES source_queries(id) ON DELETE CASCADE,
  root_id BLOB NOT NULL REFERENCES chosen_sources(root_id) ON DELETE CASCADE,
  position INTEGER NOT NULL CHECK(position BETWEEN 0 AND 23),
  PRIMARY KEY(query_id, root_id),
  UNIQUE(query_id, position)
) STRICT;
CREATE INDEX source_query_members_root_idx ON source_query_members(root_id, query_id);

CREATE TABLE source_query_items (
  query_id BLOB NOT NULL REFERENCES source_queries(id) ON DELETE CASCADE,
  item_id BLOB NOT NULL CHECK(length(item_id) = 16),
  -- A retired path binding becomes NULL if another file takes its former name.
  absolute_path_key BLOB,
  location_id BLOB REFERENCES asset_locations(location_id) ON DELETE SET NULL,
  root_id BLOB REFERENCES roots(id) ON DELETE SET NULL,
  PRIMARY KEY(query_id, item_id),
  UNIQUE(query_id, absolute_path_key)
) STRICT;
CREATE UNIQUE INDEX source_query_items_location_idx ON source_query_items(query_id, location_id)
  WHERE location_id IS NOT NULL;

CREATE TRIGGER source_query_scope_revision AFTER UPDATE OF preferred_scan_depth ON roots
WHEN OLD.preferred_scan_depth IS NOT NEW.preferred_scan_depth
BEGIN
  UPDATE source_queries SET revision = revision + 1
  WHERE id IN (SELECT query_id FROM source_query_members WHERE root_id = NEW.id);
END;
CREATE TRIGGER source_query_root_path_revision AFTER UPDATE OF path_key, path_key_verified ON roots
WHEN OLD.path_key IS NOT NEW.path_key OR OLD.path_key_verified IS NOT NEW.path_key_verified
BEGIN
  UPDATE source_queries SET revision = revision + 1
  WHERE id IN (SELECT query_id FROM source_query_members WHERE root_id = NEW.id);
END;
CREATE TRIGGER source_query_scan_insert_revision AFTER INSERT ON root_scan_state
BEGIN
  UPDATE source_queries SET revision = revision + 1, updated_at_ms = MAX(updated_at_ms, NEW.last_scan_completed_at)
  WHERE id IN (SELECT query_id FROM source_query_members WHERE root_id = NEW.root_id);
END;
CREATE TRIGGER source_query_scan_update_revision AFTER UPDATE ON root_scan_state
WHEN OLD.last_completed_scan_id IS NOT NEW.last_completed_scan_id
  OR OLD.last_scan_completed_at IS NOT NEW.last_scan_completed_at
BEGIN
  UPDATE source_queries SET revision = revision + 1, updated_at_ms = MAX(updated_at_ms, NEW.last_scan_completed_at)
  WHERE id IN (SELECT query_id FROM source_query_members WHERE root_id = NEW.root_id);
END;
CREATE TRIGGER source_query_asset_revision AFTER UPDATE OF rating, favorite, label, missing, geometry_revision, width, height, media_type, captured_at ON assets
WHEN OLD.rating IS NOT NEW.rating OR OLD.favorite IS NOT NEW.favorite OR OLD.label IS NOT NEW.label
  OR OLD.missing IS NOT NEW.missing OR OLD.geometry_revision IS NOT NEW.geometry_revision
  OR OLD.width IS NOT NEW.width OR OLD.height IS NOT NEW.height
  OR OLD.media_type IS NOT NEW.media_type OR OLD.captured_at IS NOT NEW.captured_at
BEGIN
  UPDATE source_queries SET revision = revision + 1
  WHERE id IN (
    SELECT members.query_id FROM source_query_members members
    JOIN asset_locations locations ON locations.root_id = members.root_id WHERE locations.asset_id = NEW.id
  );
END;
CREATE TRIGGER source_query_location_insert_revision AFTER INSERT ON asset_locations
BEGIN
  UPDATE source_queries SET revision = revision + 1
  WHERE id IN (SELECT query_id FROM source_query_members WHERE root_id = NEW.root_id);
END;
CREATE TRIGGER source_query_location_delete_revision BEFORE DELETE ON asset_locations
BEGIN
  UPDATE source_queries SET revision = revision + 1
  WHERE id IN (SELECT query_id FROM source_query_members WHERE root_id = OLD.root_id);
END;
CREATE TRIGGER source_query_location_update_revision AFTER UPDATE ON asset_locations
WHEN OLD.root_id IS NOT NEW.root_id OR OLD.asset_id IS NOT NEW.asset_id
  OR OLD.relative_path_key IS NOT NEW.relative_path_key OR OLD.path_key_verified IS NOT NEW.path_key_verified
  OR OLD.byte_size IS NOT NEW.byte_size
  OR OLD.modified_at IS NOT NEW.modified_at OR OLD.modified_at_seconds IS NOT NEW.modified_at_seconds
  OR OLD.modified_at_nanoseconds IS NOT NEW.modified_at_nanoseconds
BEGIN
  UPDATE source_queries SET revision = revision + 1
  WHERE id IN (SELECT query_id FROM source_query_members WHERE root_id IN (OLD.root_id, NEW.root_id));
END;
