-- A semantic gesture stores changed composition rows only. Source evidence stays
-- on the retained node, independently of its visibility and the undo cursor.
ALTER TABLE board_nodes ADD COLUMN present INTEGER NOT NULL DEFAULT 1 CHECK(present IN (0,1));
ALTER TABLE board_nodes ADD COLUMN instance_crop_json TEXT
  CHECK(instance_crop_json IS NULL OR
    (json_valid(instance_crop_json) AND json_type(instance_crop_json) = 'array' AND json_array_length(instance_crop_json) = 4));
CREATE INDEX board_nodes_present_page_idx ON board_nodes(board_id, present, id);
CREATE INDEX board_nodes_present_z_idx ON board_nodes(board_id, present, z_order, id);
CREATE INDEX board_nodes_parent_idx ON board_nodes(board_id, parent_id, present, id);

CREATE TABLE board_history_state (
  board_id BLOB PRIMARY KEY NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  cursor_sequence INTEGER NOT NULL DEFAULT 0 CHECK(cursor_sequence >= 0),
  next_sequence INTEGER NOT NULL DEFAULT 1 CHECK(next_sequence > cursor_sequence)
) STRICT, WITHOUT ROWID;
INSERT INTO board_history_state(board_id) SELECT id FROM boards WHERE document_kind = 'moodboard';
CREATE TABLE board_history (
  board_id BLOB NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  sequence INTEGER NOT NULL CHECK(sequence > 0),
  operation_id BLOB NOT NULL UNIQUE CHECK(length(operation_id) = 16),
  before_json TEXT NOT NULL CHECK(json_valid(before_json)),
  after_json TEXT NOT NULL CHECK(json_valid(after_json)),
  byte_count INTEGER NOT NULL CHECK(byte_count > 0),
  PRIMARY KEY(board_id, sequence)
) STRICT, WITHOUT ROWID;
CREATE TABLE board_operation_receipts (
  operation_id BLOB PRIMARY KEY NOT NULL CHECK(length(operation_id) = 16),
  board_id BLOB NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  request_hash BLOB NOT NULL CHECK(length(request_hash) = 32),
  committed_revision INTEGER NOT NULL CHECK(committed_revision >= 0)
) STRICT, WITHOUT ROWID;
CREATE INDEX board_operation_receipts_retention_idx ON board_operation_receipts(board_id, committed_revision DESC);
