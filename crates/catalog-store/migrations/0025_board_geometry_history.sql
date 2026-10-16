-- Exact world positions for document-wide gestures. No note bodies or source
-- references are duplicated in this history. Deleting/pruning the parent entry
-- removes its position rows in the same transaction.
ALTER TABLE board_history ADD COLUMN geometry_count INTEGER NOT NULL DEFAULT 0
  CHECK(geometry_count BETWEEN 0 AND 100000);
CREATE TABLE board_geometry_history (
  board_id BLOB NOT NULL,
  sequence INTEGER NOT NULL,
  node_id BLOB NOT NULL CHECK(length(node_id)=16),
  before_x REAL NOT NULL,
  before_y REAL NOT NULL,
  after_x REAL NOT NULL,
  after_y REAL NOT NULL,
  PRIMARY KEY(board_id,sequence,node_id),
  FOREIGN KEY(board_id,sequence) REFERENCES board_history(board_id,sequence) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
