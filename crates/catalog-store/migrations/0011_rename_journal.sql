CREATE TABLE rename_operations (
  operation_id BLOB PRIMARY KEY NOT NULL CHECK(length(operation_id) = 16),
  root_id BLOB NOT NULL CHECK(length(root_id) = 16),
  plan_hash BLOB NOT NULL CHECK(length(plan_hash) = 32),
  analysis_hash BLOB NOT NULL CHECK(length(analysis_hash) = 32),
  state TEXT NOT NULL CHECK(state IN (
    'prepared', 'staging', 'publishing', 'catalog_pending', 'rolling_back',
    'completed', 'rolled_back', 'cancelled', 'needs_attention'
  )),
  entry_count INTEGER NOT NULL CHECK(entry_count BETWEEN 1 AND 10000),
  revision INTEGER NOT NULL DEFAULT 0 CHECK(revision >= 0),
  failure_code TEXT CHECK(failure_code IS NULL OR length(failure_code) BETWEEN 1 AND 64),
  created_at_ms INTEGER NOT NULL CHECK(created_at_ms >= 0),
  updated_at_ms INTEGER NOT NULL CHECK(updated_at_ms >= created_at_ms)
) STRICT;

CREATE UNIQUE INDEX rename_operations_active_root_unique
  ON rename_operations(root_id)
  WHERE state NOT IN ('completed', 'rolled_back', 'cancelled');

CREATE INDEX rename_operations_state_updated_idx
  ON rename_operations(state, updated_at_ms, operation_id);

CREATE TABLE rename_entries (
  operation_id BLOB NOT NULL REFERENCES rename_operations(operation_id) ON DELETE CASCADE,
  entry_index INTEGER NOT NULL CHECK(entry_index BETWEEN 0 AND 9999),
  publish_order INTEGER NOT NULL CHECK(publish_order BETWEEN 0 AND 9999),
  asset_id BLOB NOT NULL CHECK(length(asset_id) = 16),
  location_id BLOB NOT NULL CHECK(length(location_id) = 16),
  source_path_key BLOB NOT NULL,
  target_path_key BLOB NOT NULL,
  staging_path_key BLOB NOT NULL,
  source_file_id_key BLOB NOT NULL,
  source_byte_size INTEGER NOT NULL CHECK(source_byte_size >= 0),
  source_modified_at_seconds INTEGER NOT NULL,
  source_modified_at_nanoseconds INTEGER NOT NULL
    CHECK(source_modified_at_nanoseconds BETWEEN 0 AND 999999999),
  transition_kind TEXT NOT NULL CHECK(transition_kind IN ('case_only', 'rename')),
  depends_on_location_id BLOB CHECK(depends_on_location_id IS NULL OR length(depends_on_location_id) = 16),
  cycle_ordinal INTEGER CHECK(cycle_ordinal IS NULL OR cycle_ordinal >= 0),
  state TEXT NOT NULL CHECK(state IN (
    'planned', 'staged', 'published', 'catalogued', 'rolling_back',
    'completed', 'rolled_back', 'cancelled', 'needs_attention'
  )),
  post_file_id_key BLOB,
  post_byte_size INTEGER CHECK(post_byte_size IS NULL OR post_byte_size >= 0),
  post_modified_at_seconds INTEGER,
  post_modified_at_nanoseconds INTEGER
    CHECK(post_modified_at_nanoseconds IS NULL OR post_modified_at_nanoseconds BETWEEN 0 AND 999999999),
  failure_code TEXT CHECK(failure_code IS NULL OR length(failure_code) BETWEEN 1 AND 64),
  updated_at_ms INTEGER NOT NULL CHECK(updated_at_ms >= 0),
  PRIMARY KEY(operation_id, entry_index),
  UNIQUE(operation_id, publish_order),
  UNIQUE(operation_id, location_id),
  UNIQUE(operation_id, source_path_key),
  UNIQUE(operation_id, target_path_key),
  UNIQUE(operation_id, staging_path_key),
  CHECK(source_path_key != target_path_key),
  CHECK(source_path_key != staging_path_key),
  CHECK(target_path_key != staging_path_key),
  CHECK(
    (post_file_id_key IS NULL AND post_byte_size IS NULL
      AND post_modified_at_seconds IS NULL AND post_modified_at_nanoseconds IS NULL)
    OR
    (post_file_id_key IS NOT NULL AND post_byte_size IS NOT NULL
      AND post_modified_at_seconds IS NOT NULL AND post_modified_at_nanoseconds IS NOT NULL)
  )
) STRICT;

CREATE INDEX rename_entries_state_idx
  ON rename_entries(operation_id, state, publish_order);

CREATE INDEX rename_entries_location_idx
  ON rename_entries(location_id, operation_id);

CREATE TRIGGER rename_operations_state_transition
BEFORE UPDATE OF state ON rename_operations
FOR EACH ROW
WHEN NEW.state != OLD.state AND NOT (
  (OLD.state = 'prepared' AND NEW.state IN ('staging', 'cancelled'))
  OR (OLD.state = 'staging' AND NEW.state IN ('publishing', 'rolling_back', 'needs_attention'))
  OR (OLD.state = 'publishing' AND NEW.state IN ('catalog_pending', 'rolling_back', 'needs_attention'))
  OR (OLD.state = 'catalog_pending' AND NEW.state IN ('completed', 'rolling_back', 'needs_attention'))
  OR (OLD.state = 'rolling_back' AND NEW.state IN ('rolled_back', 'needs_attention'))
  OR (OLD.state = 'needs_attention' AND NEW.state = 'rolling_back')
)
BEGIN
  SELECT RAISE(ABORT, 'invalid rename operation state transition');
END;

CREATE TRIGGER rename_entries_state_transition
BEFORE UPDATE OF state ON rename_entries
FOR EACH ROW
WHEN NEW.state != OLD.state AND NOT (
  (OLD.state = 'planned' AND NEW.state IN ('staged', 'cancelled'))
  OR (OLD.state = 'staged' AND NEW.state IN ('published', 'rolling_back', 'needs_attention'))
  OR (OLD.state = 'published' AND NEW.state IN ('catalogued', 'rolling_back', 'needs_attention'))
  OR (OLD.state = 'catalogued' AND NEW.state IN ('completed', 'needs_attention'))
  OR (OLD.state = 'rolling_back' AND NEW.state IN ('rolled_back', 'needs_attention'))
  OR (OLD.state = 'needs_attention' AND NEW.state = 'rolling_back')
)
BEGIN
  SELECT RAISE(ABORT, 'invalid rename entry state transition');
END;
