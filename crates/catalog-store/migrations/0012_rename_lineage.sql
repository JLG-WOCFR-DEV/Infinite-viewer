ALTER TABLE rename_operations
  ADD COLUMN parent_operation_id BLOB
    REFERENCES rename_operations(operation_id) ON DELETE RESTRICT
    CHECK(parent_operation_id IS NULL OR length(parent_operation_id) = 16);

ALTER TABLE rename_operations
  ADD COLUMN operation_kind TEXT NOT NULL DEFAULT 'legacy'
    CHECK(
      (operation_kind IN ('legacy', 'forward') AND parent_operation_id IS NULL)
      OR
      (operation_kind = 'undo'
        AND parent_operation_id IS NOT NULL
        AND parent_operation_id != operation_id)
    );

CREATE INDEX rename_operations_parent_idx
  ON rename_operations(parent_operation_id);

CREATE UNIQUE INDEX rename_operations_live_undo_parent_unique
  ON rename_operations(parent_operation_id)
  WHERE operation_kind = 'undo' AND state NOT IN ('cancelled', 'rolled_back');

CREATE TRIGGER rename_operations_legacy_insert_forbidden
BEFORE INSERT ON rename_operations
FOR EACH ROW
WHEN NEW.operation_kind = 'legacy'
BEGIN
  SELECT RAISE(ABORT, 'legacy rename lineage is reserved for migration backfill');
END;

CREATE TRIGGER rename_operations_provenance_immutable
BEFORE UPDATE OF
  operation_id, root_id, operation_kind, parent_operation_id,
  plan_hash, analysis_hash, entry_count, created_at_ms
ON rename_operations
FOR EACH ROW
WHEN NEW.operation_id IS NOT OLD.operation_id
  OR NEW.root_id IS NOT OLD.root_id
  OR NEW.operation_kind != OLD.operation_kind
  OR NEW.parent_operation_id IS NOT OLD.parent_operation_id
  OR NEW.plan_hash IS NOT OLD.plan_hash
  OR NEW.analysis_hash IS NOT OLD.analysis_hash
  OR NEW.entry_count IS NOT OLD.entry_count
  OR NEW.created_at_ms IS NOT OLD.created_at_ms
BEGIN
  SELECT RAISE(ABORT, 'rename operation provenance is immutable');
END;
