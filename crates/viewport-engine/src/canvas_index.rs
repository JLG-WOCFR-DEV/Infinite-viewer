//! Rebuildable, session-local `SQLite` R-Tree. Durable geometry comes from the v2 board journal.
use crate::WorldRect;
use rusqlite::{Connection, Result, params};
use std::collections::{BTreeMap, HashMap};
const DETAIL_LIMIT: usize = 96;
const PITCH: f64 = 224.0;
pub struct CanvasIndex {
    db: Connection,
    columns: usize,
    edits: HashMap<usize, WorldRect>,
    extent: WorldRect,
}
#[derive(Default)]
pub struct CanvasWindow {
    pub boxes: BTreeMap<usize, WorldRect>,
    pub overview: bool,
    pub count: usize,
}

#[allow(
    clippy::cast_precision_loss,
    reason = "photo indices address an in-memory collection"
)]
fn initial(index: usize, columns: usize) -> WorldRect {
    WorldRect::from_center_size(
        [(index % columns) as f64 * PITCH, (index / columns) as f64 * PITCH],
        [200.0; 2],
    )
}

fn insert(stmt: &mut rusqlite::Statement<'_>, id: usize, r: WorldRect) -> Result<()> {
    stmt.execute(params![
        i64::try_from(id).map_err(|_| rusqlite::Error::InvalidQuery)?,
        r.min_x,
        r.max_x,
        r.min_y,
        r.max_y
    ])?;
    Ok(())
}

fn unsigned(row: &rusqlite::Row<'_>, column: usize) -> Result<usize> {
    let value = row.get::<_, i64>(column)?;
    usize::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, value))
}
impl CanvasIndex {
    /// Constructs the deterministic initial layout.
    /// # Errors
    /// Returns storage errors from the in-memory R-Tree.
    pub fn build(total: usize) -> Result<Self> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch("CREATE VIRTUAL TABLE boxes USING rtree(id,x0,x1,y0,y1)")?;
        let columns = total.isqrt().max(1);
        let tx = db.transaction()?;
        {
            let mut stmt = tx.prepare("INSERT INTO boxes VALUES(?,?,?,?,?)")?;
            for i in 0..total {
                insert(&mut stmt, i, initial(i, columns))?;
            }
        }
        tx.commit()?;
        let mut index = Self {
            db,
            columns,
            edits: HashMap::new(),
            extent: initial(0, columns),
        };
        index.refresh_extent()?;
        Ok(index)
    }
    fn refresh_extent(&mut self) -> Result<()> {
        self.extent = self
            .db
            .query_row("SELECT coalesce(min(x0),0),coalesce(max(x1),1),coalesce(min(y0),0),coalesce(max(y1),1) FROM boxes", [], |row| {
                Ok(WorldRect {
                    min_x: row.get(0)?,
                    max_x: row.get(1)?,
                    min_y: row.get(2)?,
                    max_y: row.get(3)?,
                })
            })?;
        Ok(())
    }
    #[must_use]
    pub const fn extent(&self) -> WorldRect {
        self.extent
    }
    /// Applies changes and restores removed overrides to their initial cells.
    /// # Errors
    /// Returns an error if the spatial transaction fails.
    pub fn update(&mut self, next: HashMap<usize, WorldRect>) -> Result<()> {
        if self.edits == next {
            return Ok(());
        }
        let tx = self.db.transaction()?;
        {
            let mut stmt = tx.prepare("INSERT OR REPLACE INTO boxes VALUES(?,?,?,?,?)")?;
            for &i in self.edits.keys().filter(|i| !next.contains_key(i)) {
                insert(&mut stmt, i, initial(i, self.columns))?;
            }
            for (&i, p) in &next {
                if self.edits.get(&i) != Some(p) {
                    insert(&mut stmt, i, *p)?;
                }
            }
        }
        tx.commit()?;
        self.refresh_extent()?;
        self.edits = next;
        Ok(())
    }
    /// Returns individual photos or at most 96 representative cells with a total visible count.
    /// # Errors
    /// Returns errors reading the index.
    pub fn query(&self, view: WorldRect) -> Result<CanvasWindow> {
        const FILTER: &str = " FROM boxes WHERE x0<=?2 AND x1>=?1 AND y0<=?4 AND y1>=?3";
        let args = params![view.min_x, view.max_x, view.min_y, view.max_y];
        let mut result = CanvasWindow::default();
        let mut stmt = self.db.prepare_cached(&format!(
            "SELECT id,x0,x1,y0,y1{FILTER} LIMIT {}",
            DETAIL_LIMIT + 1
        ))?;
        let mut rows = stmt.query(args)?;
        while let Some(row) = rows.next()? {
            result.boxes.insert(
                unsigned(row, 0)?,
                WorldRect {
                    min_x: row.get(1)?,
                    max_x: row.get(2)?,
                    min_y: row.get(3)?,
                    max_y: row.get(4)?,
                },
            );
        }
        result.count = result.boxes.len();
        if result.count <= DETAIL_LIMIT {
            return Ok(result);
        }
        result.boxes.clear();
        result.overview = true;
        result.count = 0;
        // Bin by the centre of the intersection, including objects spanning the viewport.
        let mut stmt = self.db.prepare_cached(&format!(
            "SELECT min(id),max(?1,min(x0)),min(?2,max(x1)),max(?3,min(y0)),min(?4,max(y1)),count(*){FILTER}
          GROUP BY min(11,CAST(6*(max(x0,?1)+min(x1,?2)-2*?1)/(?2-?1) AS INTEGER)),
                   min(7,CAST(4*(max(y0,?3)+min(y1,?4)-2*?3)/(?4-?3) AS INTEGER))"
        ))?;
        let mut rows = stmt.query(args)?;
        while let Some(row) = rows.next()? {
            result.boxes.insert(
                unsigned(row, 0)?,
                WorldRect {
                    min_x: row.get(1)?,
                    max_x: row.get(2)?,
                    min_y: row.get(3)?,
                    max_y: row.get(4)?,
                },
            );
            result.count += unsigned(row, 5)?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moved_last_photo_is_indexed_and_undo_restores_its_original_cell() -> Result<()> {
        let mut index = CanvasIndex::build(50_000)?;
        let all = index.query(index.extent())?;
        assert!(all.overview && all.count == 50_000 && all.boxes.len() <= 96);
        let last = 49_999;
        let old = initial(last, index.columns);
        let new = old.translated(-220_000.0, 300_000.0);
        index.update(HashMap::from([(last, new)]))?;
        assert!(index.query(old)?.boxes.is_empty());
        assert_eq!(index.query(new)?.boxes.get(&last), Some(&new));
        // Hit by an edge, although the centre is outside the viewport.
        assert_eq!(
            index
                .query(WorldRect::from_xywh(new.min_x - 1.0, new.min_y, 2.0, 1.0))?
                .count,
            1
        );
        assert!(index.extent().intersects(new));
        index.update(HashMap::new())?;
        assert!(index.query(new)?.boxes.is_empty());
        assert_eq!(index.query(old)?.boxes.get(&last), Some(&old));
        Ok(())
    }
}
