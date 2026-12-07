//! A v2-owned journal. A gesture is one `SQLite` transaction, including all selected photos.
//! The single worker preserves submission order across folder changes. Each board has its own cursor.
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use native_path_key::NativePathKey;
use rusqlite::{Connection, TransactionBehavior, params};
use uuid::Uuid;
use viewport_engine::{CanvasPlacement, WorldRect};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Key(#[from] native_path_key::NativePathKeyError),
    #[error("canvas storage worker disconnected")]
    Disconnected,
}

#[must_use]
pub fn board_key(path: &Path, source: Option<uuid::Uuid>) -> Option<Vec<u8>> {
    let mut key = NativePathKey::from_absolute_path(path).ok()?.as_blob().to_vec();
    if let Some(id) = source {
        key.extend(id.as_bytes());
    }
    Some(key)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub title: String,
    pub bounds: WorldRect,
}

#[derive(Default)]
pub struct Snapshot {
    pub frames: BTreeMap<Uuid, Frame>,
    pub placements: HashMap<PathBuf, CanvasPlacement>,
    pub aspects: HashMap<PathBuf, f64>,
    pub revision: i64,
    pub can_undo: bool,
    pub can_redo: bool,
    pub conflict: bool,
}

pub enum Operation {
    Read,
    Place(Vec<(PathBuf, CanvasPlacement, f64)>),
    Frame(Uuid, Option<Frame>),
    Undo,
    Redo,
}
struct Request {
    board: Vec<u8>,
    revision: i64,
    operation: Operation,
    result: Sender<Result<Snapshot, Error>>,
}

pub struct Store {
    data: Option<PathBuf>,
    worker: Option<(Sender<Request>, JoinHandle<()>)>,
}

impl Store {
    #[must_use]
    pub const fn new(data: Option<PathBuf>) -> Self {
        Self { data, worker: None }
    }

    /// Submits a persistent Canvas operation to the background SQLite worker.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] if the worker thread cannot be spawned or has closed its channel.
    pub fn submit(
        &mut self,
        board: Vec<u8>,
        revision: i64,
        operation: Operation,
    ) -> Result<Receiver<Result<Snapshot, Error>>, Error> {
        if self.worker.is_none() {
            let (send, receive) = mpsc::channel::<Request>();
            let data = self.data.clone();
            let thread = std::thread::Builder::new()
                .name("canvas-journal".into())
                .spawn(move || {
                    let mut db = None;
                    for req in receive {
                        let result = (|| {
                            let db = match &mut db {
                                Some(connection) => connection,
                                None => db.insert(open(data.as_deref())?),
                            };
                            execute(db, &req.board, req.revision, req.operation)
                        })();
                        let _ = req.result.send(result);
                    }
                })?;
            self.worker = Some((send, thread));
        }
        let (send, recv) = mpsc::channel();
        let (worker, _) = self.worker.as_ref().ok_or(Error::Disconnected)?;
        worker
            .send(Request {
                board,
                revision,
                operation,
                result: send,
            })
            .map_err(|_| Error::Disconnected)?;
        Ok(recv)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        if let Some((sender, thread)) = self.worker.take() {
            drop(sender);
            let _ = thread.join();
        }
    }
}

fn open(data: Option<&Path>) -> Result<Connection, Error> {
    let db = if let Some(data) = data {
        std::fs::create_dir_all(data)?;
        Connection::open(data.join("canvas.sqlite3"))?
    } else {
        Connection::open_in_memory()?
    };
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS canvas_aspects(asset BLOB PRIMARY KEY,aspect REAL NOT NULL);
        CREATE TABLE IF NOT EXISTS frame_edits (
        board BLOB NOT NULL, step INTEGER NOT NULL, id BLOB NOT NULL, title TEXT,
        x REAL,y REAL,w REAL,h REAL, PRIMARY KEY(board,step,id)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS boards (
        board BLOB PRIMARY KEY, cursor INTEGER NOT NULL DEFAULT 0, revision INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS edits (
        board BLOB NOT NULL, step INTEGER NOT NULL, asset BLOB NOT NULL,
        x REAL NOT NULL, y REAL NOT NULL, width REAL NOT NULL CHECK(width > 0),
        PRIMARY KEY(board,step,asset)) WITHOUT ROWID;",
    )?;
    Ok(db)
}

fn execute(db: &mut Connection, board: &[u8], revision: i64, op: Operation) -> Result<Snapshot, Error> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("INSERT OR IGNORE INTO boards(board) VALUES (?)", [board])?;
    let (mut cursor, mut version): (i64, i64) =
        tx.query_row("SELECT cursor,revision FROM boards WHERE board=?", [board], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let mut last: i64 = tx.query_row(
        "SELECT max(coalesce((SELECT max(step) FROM edits WHERE board=?1),0),coalesce((SELECT max(step) FROM frame_edits WHERE board=?1),0))",
        [board],
        |r| r.get(0),
    )?;
    let conflict = revision != version && !matches!(op, Operation::Read);
    if !conflict {
        if matches!(op, Operation::Frame(..))
            || matches!(&op, Operation::Place(changes) if !changes.is_empty())
        {
            tx.execute(
                "DELETE FROM frame_edits WHERE board=? AND step>?",
                params![board, cursor],
            )?;
            tx.execute(
                "DELETE FROM edits WHERE board=? AND step>?",
                params![board, cursor],
            )?;
        }
        let next = match op {
            Operation::Frame(id, frame) => {
                let (title, rect) = frame.map_or((None, [0.0; 4]), |f| (Some(f.title), f.bounds.to_xywh()));
                tx.execute(
                    "INSERT INTO frame_edits VALUES (?,?,?,?,?,?,?,?)",
                    params![
                        board,
                        cursor + 1,
                        id.as_bytes().as_slice(),
                        title,
                        rect[0],
                        rect[1],
                        rect[2],
                        rect[3]
                    ],
                )?;
                last = cursor + 1;
                Some(last)
            }
            Operation::Place(changes) if !changes.is_empty() => {
                let mut insert = tx.prepare("INSERT INTO edits VALUES (?,?,?,?,?,?)")?;
                for (path, place, aspect) in changes {
                    let key = NativePathKey::from_absolute_path(&path)?;
                    tx.execute(
                        "INSERT OR REPLACE INTO canvas_aspects VALUES(?,?)",
                        params![key.as_blob(), aspect],
                    )?;
                    insert.execute(params![
                        board,
                        cursor + 1,
                        key.as_blob(),
                        place.center[0],
                        place.center[1],
                        place.width
                    ])?;
                }
                last = cursor + 1;
                Some(last)
            }
            Operation::Undo if cursor > 0 => Some(cursor - 1),
            Operation::Redo if cursor < last => Some(cursor + 1),
            _ => None,
        };
        if let Some(next) = next {
            cursor = next;
            version += 1;
            tx.execute(
                "UPDATE boards SET cursor=?, revision=? WHERE board=?",
                params![cursor, version, board],
            )?;
        }
    }
    let mut state = Snapshot {
        revision: version,
        can_undo: cursor > 0,
        can_redo: cursor < last,
        conflict,
        ..Snapshot::default()
    };
    {
        // SQLite's single MAX selects the row at that step; (board,step,asset) is unique.
        let mut stmt = tx.prepare(
            "SELECT asset,x,y,width,max(step),aspect FROM edits LEFT JOIN canvas_aspects USING(asset) WHERE board=? AND step<=? GROUP BY asset",
        )?;
        let mut rows = stmt.query(params![board, cursor])?;
        while let Some(row) = rows.next()? {
            let key = NativePathKey::from_blob(row.get::<_, Vec<u8>>(0)?)?;
            let path = key.to_path_buf()?;
            if let Some(aspect) = row.get::<_, Option<f64>>(5)? {
                state.aspects.insert(path.clone(), aspect);
            }
            state.placements.insert(
                path,
                CanvasPlacement {
                    center: [row.get(1)?, row.get(2)?],
                    width: row.get(3)?,
                },
            );
        }
    }
    {
        let mut stmt = tx.prepare("SELECT id,title,x,y,w,h,max(step) FROM frame_edits WHERE board=? AND step<=? GROUP BY id HAVING title IS NOT NULL")?;
        let mut rows = stmt.query(params![board, cursor])?;
        while let Some(row) = rows.next()? {
            let id = Uuid::from_bytes(row.get(0)?);
            state.frames.insert(
                id,
                Frame {
                    title: row.get(1)?,
                    bounds: WorldRect::from_xywh(row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?),
                },
            );
        }
    }
    tx.commit()?;
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_history_interleaves_with_photos_across_reopen() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let mut db = open(Some(root.path()))?;
        let id = Uuid::new_v4();
        let frame = Frame {
            title: "Été".into(),
            bounds: WorldRect::from_xywh(-20.0, 12.0, 100.0, 80.0),
        };
        execute(&mut db, b"A", 0, Operation::Frame(id, Some(frame.clone())))?;
        let photo = (
            root.path().join("a.jpg"),
            CanvasPlacement {
                center: [0.0, 0.0],
                width: 42.0,
            },
            1.0,
        );
        execute(&mut db, b"A", 1, Operation::Place(vec![photo]))?;
        execute(&mut db, b"A", 2, Operation::Frame(id, None))?;
        drop(db);
        let mut db = open(Some(root.path()))?;
        assert!(execute(&mut db, b"A", 0, Operation::Read)?.frames.is_empty());
        let restored = execute(&mut db, b"A", 3, Operation::Undo)?;
        assert_eq!(restored.frames.get(&id), Some(&frame));
        assert_eq!(restored.placements.len(), 1);
        execute(&mut db, b"A", 4, Operation::Undo)?;
        let renamed = Frame {
            title: "Hiver".into(),
            ..frame
        };
        let state = execute(&mut db, b"A", 5, Operation::Frame(id, Some(renamed.clone())))?;
        assert!(!state.can_redo && state.placements.is_empty());
        assert_eq!(state.frames.get(&id), Some(&renamed));
        assert!(execute(&mut db, b"B", 0, Operation::Read)?.frames.is_empty());
        Ok(())
    }

    #[test]
    fn grouped_history_survives_reopen_and_branches_atomically() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let a = root.path().join("a.jpg");
        let b = root.path().join("b.jpg");
        let first = CanvasPlacement {
            center: [12.0, -75.0],
            width: 280.0,
        };
        let second = CanvasPlacement {
            center: [42.0, 60.0],
            width: 89.0,
        };
        let mut db = open(Some(root.path()))?;
        execute(
            &mut db,
            b"board",
            0,
            Operation::Place(vec![(a.clone(), first, 1.5), (b.clone(), second, 1.5)]),
        )?;
        drop(db);
        let mut db = open(Some(root.path()))?;
        let state = execute(&mut db, b"board", 0, Operation::Read)?;
        assert_eq!(state.placements.len(), 2);
        assert!(execute(&mut db, b"board", 0, Operation::Undo)?.conflict);
        let state = execute(&mut db, b"board", 1, Operation::Undo)?;
        assert!(state.placements.is_empty() && state.can_redo);
        drop(db);
        let mut db = open(Some(root.path()))?;
        let state = execute(&mut db, b"board", 2, Operation::Redo)?;
        assert_eq!(state.placements.get(&a), Some(&first));
        assert_eq!(state.placements.get(&b), Some(&second));
        execute(&mut db, b"board", 3, Operation::Undo)?;
        assert!(
            execute(
                &mut db,
                b"board",
                4,
                Operation::Place(vec![(a, second, 1.5), (PathBuf::from("invalid"), first, 1.5)])
            )
            .is_err()
        );
        assert!(execute(&mut db, b"board", 0, Operation::Read)?.can_redo);
        let state = execute(
            &mut db,
            b"board",
            4,
            Operation::Place(vec![(b.clone(), first, 1.5)]),
        )?;
        assert!(!state.can_redo && state.can_undo);
        assert_eq!(state.placements, HashMap::from([(b, first)]));
        assert!(
            execute(&mut db, b"other", 0, Operation::Read)?
                .placements
                .is_empty()
        );
        Ok(())
    }
}
