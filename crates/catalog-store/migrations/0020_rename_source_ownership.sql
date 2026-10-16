-- The existing root_id remains an actual root anchor for legacy journal compatibility.
-- Semantic aggregate ownership is explicit and cannot be rewritten after preparation.
ALTER TABLE rename_operations ADD COLUMN owner_kind TEXT NOT NULL DEFAULT 'root'
  CHECK(owner_kind IN ('root', 'source_query'));
CREATE TABLE rename_query_owners (
  operation_id BLOB PRIMARY KEY NOT NULL REFERENCES rename_operations(operation_id) ON DELETE CASCADE,
  query_id BLOB NOT NULL REFERENCES source_queries(id) ON DELETE RESTRICT CHECK(length(query_id) = 16),
  expected_revision INTEGER NOT NULL CHECK(expected_revision >= 0)
) STRICT;
CREATE INDEX rename_query_owners_query_idx ON rename_query_owners(query_id, operation_id);
CREATE TABLE rename_entry_roots (
  operation_id BLOB NOT NULL,
  location_id BLOB NOT NULL CHECK(length(location_id) = 16),
  root_id BLOB NOT NULL CHECK(length(root_id) = 16),
  root_path_key BLOB,
  directory_file_id_key BLOB,
  PRIMARY KEY(operation_id, location_id),
  FOREIGN KEY(operation_id, location_id) REFERENCES rename_entries(operation_id, location_id) ON DELETE CASCADE
) STRICT;
INSERT INTO rename_entry_roots
SELECT entries.operation_id, entries.location_id, operation.root_id, roots.path_key, roots.directory_file_id_key
FROM rename_entries entries JOIN rename_operations operation USING(operation_id)
LEFT JOIN roots ON roots.id = operation.root_id;
CREATE TABLE rename_operation_roots (
  operation_id BLOB NOT NULL REFERENCES rename_operations(operation_id) ON DELETE CASCADE,
  root_id BLOB NOT NULL CHECK(length(root_id) = 16),
  PRIMARY KEY(operation_id, root_id)
) STRICT;
CREATE INDEX rename_operation_roots_root_idx ON rename_operation_roots(root_id, operation_id);
INSERT INTO rename_operation_roots SELECT operation_id, root_id FROM rename_operations;
CREATE TRIGGER rename_owner_kind_immutable BEFORE UPDATE OF owner_kind ON rename_operations
WHEN OLD.owner_kind IS NOT NEW.owner_kind BEGIN SELECT RAISE(ABORT, 'rename owner is immutable'); END;
CREATE TRIGGER rename_query_owner_valid BEFORE INSERT ON rename_query_owners
WHEN NOT EXISTS(SELECT 1 FROM rename_operations WHERE operation_id = NEW.operation_id AND owner_kind = 'source_query')
BEGIN SELECT RAISE(ABORT, 'rename query owner requires aggregate operation'); END;
CREATE TRIGGER rename_query_owner_immutable BEFORE UPDATE ON rename_query_owners
BEGIN SELECT RAISE(ABORT, 'rename query owner is immutable'); END;
CREATE TRIGGER rename_entry_root_immutable BEFORE UPDATE ON rename_entry_roots
BEGIN SELECT RAISE(ABORT, 'rename entry root is immutable'); END;
CREATE TRIGGER rename_operation_root_anchor AFTER INSERT ON rename_operations
BEGIN INSERT INTO rename_operation_roots VALUES (NEW.operation_id, NEW.root_id); END;
CREATE TRIGGER rename_entry_root_snapshot AFTER INSERT ON rename_entries
BEGIN
  INSERT INTO rename_entry_roots
  SELECT NEW.operation_id, NEW.location_id,
         CASE WHEN operation.owner_kind = 'root' THEN operation.root_id ELSE locations.root_id END,
         roots.path_key, roots.directory_file_id_key
  FROM rename_operations operation
  LEFT JOIN asset_locations locations ON locations.location_id = NEW.location_id
  LEFT JOIN roots ON roots.id = CASE WHEN operation.owner_kind = 'root' THEN operation.root_id ELSE locations.root_id END
  WHERE operation.operation_id = NEW.operation_id;
END;

CREATE TRIGGER rename_query_owner_delete_guard BEFORE DELETE ON rename_query_owners
WHEN EXISTS(SELECT 1 FROM rename_operations WHERE operation_id = OLD.operation_id)
BEGIN SELECT RAISE(ABORT, 'rename query owner is immutable'); END;
CREATE TRIGGER rename_entry_root_delete_guard BEFORE DELETE ON rename_entry_roots
WHEN EXISTS(SELECT 1 FROM rename_entries WHERE operation_id = OLD.operation_id AND location_id = OLD.location_id)
BEGIN SELECT RAISE(ABORT, 'rename entry root is immutable'); END;
CREATE TRIGGER rename_operation_root_immutable BEFORE UPDATE ON rename_operation_roots
BEGIN SELECT RAISE(ABORT, 'rename root reservation is immutable'); END;
CREATE TRIGGER rename_operation_root_delete_guard BEFORE DELETE ON rename_operation_roots
WHEN EXISTS(SELECT 1 FROM rename_operations WHERE operation_id = OLD.operation_id)
BEGIN SELECT RAISE(ABORT, 'rename root reservation is immutable'); END;

CREATE INDEX rename_entries_source_path_idx ON rename_entries(source_path_key, operation_id);
CREATE INDEX rename_entries_target_path_idx ON rename_entries(target_path_key, operation_id);
CREATE INDEX rename_entries_staging_path_idx ON rename_entries(staging_path_key, operation_id);

-- Preserve historical root journal compatibility while sealing aggregate plan provenance.
CREATE TRIGGER rename_query_entry_provenance_immutable BEFORE UPDATE ON rename_entries
WHEN EXISTS(SELECT 1 FROM rename_operations WHERE operation_id = OLD.operation_id AND owner_kind = 'source_query')
 AND (NEW.operation_id IS NOT OLD.operation_id OR NEW.entry_index IS NOT OLD.entry_index
      OR NEW.publish_order IS NOT OLD.publish_order OR NEW.asset_id IS NOT OLD.asset_id
      OR NEW.location_id IS NOT OLD.location_id OR NEW.source_path_key IS NOT OLD.source_path_key
      OR NEW.target_path_key IS NOT OLD.target_path_key OR NEW.staging_path_key IS NOT OLD.staging_path_key
      OR NEW.source_file_id_key IS NOT OLD.source_file_id_key OR NEW.source_byte_size IS NOT OLD.source_byte_size
      OR NEW.source_modified_at_seconds IS NOT OLD.source_modified_at_seconds
      OR NEW.source_modified_at_nanoseconds IS NOT OLD.source_modified_at_nanoseconds
      OR NEW.transition_kind IS NOT OLD.transition_kind OR NEW.depends_on_location_id IS NOT OLD.depends_on_location_id
      OR NEW.cycle_ordinal IS NOT OLD.cycle_ordinal)
BEGIN SELECT RAISE(ABORT, 'aggregate rename entry provenance is immutable'); END;
CREATE TRIGGER rename_query_entry_delete_guard BEFORE DELETE ON rename_entries
WHEN EXISTS(SELECT 1 FROM rename_operations WHERE operation_id = OLD.operation_id AND owner_kind = 'source_query')
BEGIN SELECT RAISE(ABORT, 'aggregate rename entry provenance is immutable'); END;
