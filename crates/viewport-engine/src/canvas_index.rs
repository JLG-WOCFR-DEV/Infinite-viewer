//! Rebuildable, session-local `SQLite` R-Tree. Durable geometry comes from the v2 board journal.
mod overview;
use crate::WorldRect;
use overview::Overview;
use rusqlite::{Connection, Result, params};
use std::collections::{BTreeMap, HashMap};
const DETAIL_LIMIT: usize = 96;
const PITCH: f64 = 224.0;
pub struct CanvasIndex {
    db: Connection,
    columns: usize,
    edits: HashMap<usize, WorldRect>,
    overview: Overview,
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
        Ok(Self {
            db,
            columns,
            edits: HashMap::new(),
            overview: Overview::new(total, columns),
        })
    }
    #[must_use]
    pub fn extent(&self) -> WorldRect {
        self.overview.extent()
    }
    /// Applies changes and restores removed overrides to their initial cells.
    /// # Errors
    /// Returns an error if the spatial transaction fails.
    pub fn update(&mut self, next: HashMap<usize, WorldRect>) -> Result<()> {
        if self.edits == next {
            return Ok(());
        }
        let mut changed = Vec::new();
        let tx = self.db.transaction()?;
        {
            let mut stmt = tx.prepare("INSERT OR REPLACE INTO boxes VALUES(?,?,?,?,?)")?;
            for &i in self.edits.keys().filter(|i| !next.contains_key(i)) {
                changed.push((i, initial(i, self.columns)));
                insert(&mut stmt, i, initial(i, self.columns))?;
            }
            for (&i, p) in &next {
                if self.edits.get(&i) != Some(p) {
                    if i >= self.overview.len() {
                        return Err(rusqlite::Error::InvalidQuery);
                    }
                    changed.push((i, *p));
                    insert(&mut stmt, i, *p)?;
                }
            }
        }
        tx.commit()?;
        for (i, r) in changed {
            self.overview.update(i, r);
        }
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
        Ok(self.overview.query(view))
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
        let region = WorldRect::from_xywh(-10.0, 480.0, 16_750.0, 19_450.0);
        let expected = (0..50_000)
            .filter(|&i| i != last && initial(i, index.columns).intersects(region))
            .count();
        let partial = index.query(region)?;
        assert!(partial.overview && partial.boxes.len() <= 96);
        assert_eq!(partial.count, expected);
        assert!(partial.boxes.values().all(|b| b.min_x >= region.min_x
            && b.max_x <= region.max_x
            && b.min_y >= region.min_y
            && b.max_y <= region.max_y));
        index.update(HashMap::new())?;
        assert!(index.query(new)?.boxes.is_empty());
        assert_eq!(index.query(old)?.boxes.get(&last), Some(&old));
        Ok(())
    }
}
