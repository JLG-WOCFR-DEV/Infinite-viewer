-- Canonical bounds stay double precision. The RTree supplies conservative candidates.
CREATE TABLE board_spatial_documents (
  spatial_board_id INTEGER PRIMARY KEY,
  board_id BLOB NOT NULL UNIQUE REFERENCES boards(id) ON DELETE CASCADE
) STRICT;
INSERT INTO board_spatial_documents(board_id) SELECT id FROM boards WHERE document_kind = 'moodboard';

CREATE TABLE board_spatial_entries (
  spatial_id INTEGER PRIMARY KEY,
  node_id BLOB NOT NULL UNIQUE REFERENCES board_nodes(id) ON DELETE CASCADE,
  spatial_board_id INTEGER NOT NULL REFERENCES board_spatial_documents(spatial_board_id) ON DELETE CASCADE,
  min_x REAL NOT NULL, max_x REAL NOT NULL,
  min_y REAL NOT NULL, max_y REAL NOT NULL,
  CHECK(min_x <= max_x AND min_y <= max_y)
) STRICT;
CREATE INDEX board_spatial_min_x_idx ON board_spatial_entries(spatial_board_id, min_x);
CREATE INDEX board_spatial_max_x_idx ON board_spatial_entries(spatial_board_id, max_x);
CREATE INDEX board_spatial_min_y_idx ON board_spatial_entries(spatial_board_id, min_y);
CREATE INDEX board_spatial_max_y_idx ON board_spatial_entries(spatial_board_id, max_y);
CREATE VIRTUAL TABLE board_spatial_index USING rtree(
  spatial_id, min_x, max_x, min_y, max_y, min_board, max_board
);

CREATE TRIGGER board_spatial_entry_insert AFTER INSERT ON board_spatial_entries BEGIN
  INSERT INTO board_spatial_index VALUES(new.spatial_id, new.min_x, new.max_x, new.min_y, new.max_y, new.spatial_board_id, new.spatial_board_id);
END;
CREATE TRIGGER board_spatial_entry_update AFTER UPDATE ON board_spatial_entries BEGIN
  UPDATE board_spatial_index SET min_x=new.min_x, max_x=new.max_x, min_y=new.min_y, max_y=new.max_y,
    min_board=new.spatial_board_id, max_board=new.spatial_board_id WHERE spatial_id=new.spatial_id;
END;
CREATE TRIGGER board_spatial_entry_delete AFTER DELETE ON board_spatial_entries BEGIN
  DELETE FROM board_spatial_index WHERE spatial_id=old.spatial_id;
END;

INSERT INTO board_spatial_entries(node_id, spatial_board_id, min_x, max_x, min_y, max_y)
SELECT n.id, d.spatial_board_id,
  board_spatial_bound(n.x,n.y,n.width,n.height,n.rotation_degrees,0),
  board_spatial_bound(n.x,n.y,n.width,n.height,n.rotation_degrees,1),
  board_spatial_bound(n.x,n.y,n.width,n.height,n.rotation_degrees,2),
  board_spatial_bound(n.x,n.y,n.width,n.height,n.rotation_degrees,3)
FROM board_nodes n JOIN board_spatial_documents d ON d.board_id=n.board_id WHERE n.present=1;

CREATE TRIGGER board_spatial_document_insert AFTER INSERT ON boards WHEN new.document_kind='moodboard' BEGIN
  INSERT INTO board_spatial_documents(board_id) VALUES(new.id);
END;
CREATE TRIGGER board_spatial_document_kind_update AFTER UPDATE OF document_kind ON boards WHEN old.document_kind != new.document_kind BEGIN
  DELETE FROM board_spatial_documents WHERE board_id=old.id;
  INSERT INTO board_spatial_documents(board_id) SELECT new.id WHERE new.document_kind='moodboard';
  INSERT INTO board_spatial_entries(node_id, spatial_board_id, min_x, max_x, min_y, max_y)
  SELECT n.id, d.spatial_board_id,
    board_spatial_bound(n.x,n.y,n.width,n.height,n.rotation_degrees,0),
    board_spatial_bound(n.x,n.y,n.width,n.height,n.rotation_degrees,1),
    board_spatial_bound(n.x,n.y,n.width,n.height,n.rotation_degrees,2),
    board_spatial_bound(n.x,n.y,n.width,n.height,n.rotation_degrees,3)
  FROM board_nodes n JOIN board_spatial_documents d ON d.board_id=n.board_id WHERE n.board_id=new.id AND n.present=1;
END;
CREATE TRIGGER board_spatial_node_insert AFTER INSERT ON board_nodes WHEN new.present=1 BEGIN
  INSERT INTO board_spatial_entries(node_id, spatial_board_id, min_x, max_x, min_y, max_y)
  SELECT new.id, d.spatial_board_id,
    board_spatial_bound(new.x,new.y,new.width,new.height,new.rotation_degrees,0),
    board_spatial_bound(new.x,new.y,new.width,new.height,new.rotation_degrees,1),
    board_spatial_bound(new.x,new.y,new.width,new.height,new.rotation_degrees,2),
    board_spatial_bound(new.x,new.y,new.width,new.height,new.rotation_degrees,3)
  FROM board_spatial_documents d WHERE d.board_id=new.board_id;
END;
CREATE TRIGGER board_spatial_node_update AFTER UPDATE OF board_id,present,x,y,width,height,rotation_degrees ON board_nodes BEGIN
  DELETE FROM board_spatial_entries WHERE node_id=old.id AND
    (new.present=0 OR NOT EXISTS(SELECT 1 FROM board_spatial_documents WHERE board_id=new.board_id));
  INSERT INTO board_spatial_entries(node_id, spatial_board_id, min_x, max_x, min_y, max_y)
  SELECT new.id, d.spatial_board_id,
    board_spatial_bound(new.x,new.y,new.width,new.height,new.rotation_degrees,0),
    board_spatial_bound(new.x,new.y,new.width,new.height,new.rotation_degrees,1),
    board_spatial_bound(new.x,new.y,new.width,new.height,new.rotation_degrees,2),
    board_spatial_bound(new.x,new.y,new.width,new.height,new.rotation_degrees,3)
  FROM board_spatial_documents d WHERE d.board_id=new.board_id AND new.present=1
  ON CONFLICT(node_id) DO UPDATE SET spatial_board_id=excluded.spatial_board_id,
    min_x=excluded.min_x, max_x=excluded.max_x, min_y=excluded.min_y, max_y=excluded.max_y;
END;
