CREATE TABLE trash_operations (
  sequence INTEGER PRIMARY KEY AUTOINCREMENT,
  operation_id BLOB NOT NULL UNIQUE CHECK(length(operation_id) = 16),
  asset_id BLOB NOT NULL CHECK(length(asset_id) = 16),
  location_id BLOB NOT NULL CHECK(length(location_id) = 16),
  original_path_key BLOB NOT NULL,
  parent_file_id_key BLOB NOT NULL,
  trash_directory_key BLOB NOT NULL,
  trash_directory_file_id_key BLOB NOT NULL,
  source_file_id_key BLOB NOT NULL,
  recovery_bookmark BLOB CHECK(recovery_bookmark IS NULL OR length(recovery_bookmark) BETWEEN 1 AND 65536),
  byte_size INTEGER NOT NULL CHECK(byte_size >= 0),
  modified_at_seconds INTEGER NOT NULL,
  modified_at_nanoseconds INTEGER NOT NULL CHECK(modified_at_nanoseconds BETWEEN 0 AND 999999999),
  receipt_path_key BLOB,
  restore_path_key BLOB,
  state TEXT NOT NULL CHECK(state IN ('prepared', 'moved', 'trashed', 'restoring', 'restored', 'cancelled')),
  failure_code TEXT CHECK(failure_code IN ('source-unavailable', 'receipt-unavailable', 'identity-changed', 'catalogue-unavailable')),
  created_at_ms INTEGER NOT NULL CHECK(created_at_ms >= 0),
  updated_at_ms INTEGER NOT NULL CHECK(updated_at_ms >= created_at_ms),
  CHECK(original_path_key != trash_directory_key),
  CHECK(receipt_path_key IS NULL OR receipt_path_key != original_path_key),
  CHECK(state NOT IN ('moved', 'trashed', 'restoring', 'restored') OR receipt_path_key IS NOT NULL),
  CHECK(state NOT IN ('restoring', 'restored') OR restore_path_key IS NOT NULL)
) STRICT;

CREATE INDEX trash_operations_pending_idx ON trash_operations(state, sequence);
CREATE INDEX trash_operations_original_path_idx ON trash_operations(original_path_key, state);
CREATE UNIQUE INDEX trash_operations_live_location_idx ON trash_operations(location_id)
  WHERE state IN ('prepared', 'moved', 'trashed', 'restoring');

CREATE TRIGGER trash_operations_state_transition
BEFORE UPDATE OF state ON trash_operations
FOR EACH ROW WHEN NEW.state != OLD.state AND NOT (
  (OLD.state = 'prepared' AND NEW.state IN ('moved', 'cancelled'))
  OR (OLD.state = 'moved' AND NEW.state = 'trashed')
  OR (OLD.state = 'trashed' AND NEW.state = 'restoring')
  OR (OLD.state = 'restoring' AND NEW.state = 'restored')
)
BEGIN SELECT RAISE(ABORT, 'invalid trash operation state transition'); END;

CREATE TRIGGER trash_operations_evidence_immutable
BEFORE UPDATE OF operation_id, asset_id, location_id, original_path_key, parent_file_id_key,
  trash_directory_key, trash_directory_file_id_key, source_file_id_key, byte_size,
  modified_at_seconds, modified_at_nanoseconds, recovery_bookmark, created_at_ms ON trash_operations
BEGIN SELECT RAISE(ABORT, 'trash operation evidence is immutable'); END;

CREATE TRIGGER trash_operations_receipt_immutable
BEFORE UPDATE OF receipt_path_key ON trash_operations
WHEN OLD.receipt_path_key IS NOT NULL AND NEW.receipt_path_key IS NOT OLD.receipt_path_key
BEGIN SELECT RAISE(ABORT, 'trash receipt is immutable'); END;

CREATE TRIGGER trash_operations_restore_path_immutable
BEFORE UPDATE OF restore_path_key ON trash_operations
WHEN OLD.restore_path_key IS NOT NULL AND NEW.restore_path_key IS NOT OLD.restore_path_key
BEGIN SELECT RAISE(ABORT, 'trash restore path is immutable'); END;
