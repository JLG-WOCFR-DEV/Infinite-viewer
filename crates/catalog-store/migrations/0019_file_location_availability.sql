-- Reversible file actions retire a physical location without deleting its identity or board references.
ALTER TABLE asset_locations ADD COLUMN file_action_missing INTEGER NOT NULL DEFAULT 0
  CHECK(file_action_missing IN (0, 1));
CREATE TRIGGER source_query_file_availability_revision AFTER UPDATE OF file_action_missing ON asset_locations
WHEN OLD.file_action_missing IS NOT NEW.file_action_missing
BEGIN
  UPDATE source_queries SET revision = revision + 1
  WHERE id IN (SELECT query_id FROM source_query_members WHERE root_id = NEW.root_id);
END;
