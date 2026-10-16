-- Dimension snapshots accompany geometry rows only for proportional resizing.
-- Legacy translation rows keep their exact x/y history unchanged.
CREATE TABLE board_size_history (
  board_id BLOB NOT NULL,
  sequence INTEGER NOT NULL,
  node_id BLOB NOT NULL CHECK(length(node_id)=16),
  before_width REAL NOT NULL CHECK(before_width > 0 AND before_width <= 1000000),
  before_height REAL NOT NULL CHECK(before_height > 0 AND before_height <= 1000000),
  after_width REAL NOT NULL CHECK(after_width > 0 AND after_width <= 1000000),
  after_height REAL NOT NULL CHECK(after_height > 0 AND after_height <= 1000000),
  PRIMARY KEY(board_id,sequence,node_id),
  FOREIGN KEY(board_id,sequence,node_id) REFERENCES board_geometry_history(board_id,sequence,node_id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
