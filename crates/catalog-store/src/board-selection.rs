//! Native, compact selection predicates. No selection arrays cross the UI boundary.
use crate::{BoardNodeId, BoardSpatialBounds, CatalogError, CatalogStore};
use rusqlite::OptionalExtension;
use std::collections::BTreeSet;
use uuid::Uuid;

pub const MAX_BOARD_SELECTION_EXCEPTIONS: usize = 100_000;
#[derive(Clone, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BoardSelectionToken {
    all: bool,
    exceptions: BTreeSet<Uuid>,
}
impl BoardSelectionToken {
    pub(crate) fn validate(&self) -> Result<(), CatalogError> {
        if self.exceptions.len() > MAX_BOARD_SELECTION_EXCEPTIONS || self.exceptions.iter().any(Uuid::is_nil)
        {
            return Err(CatalogError::BoardOperationLimit);
        }
        Ok(())
    }
    pub(crate) fn exception_ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.exceptions.iter().copied()
    }
    #[must_use]
    pub const fn all() -> Self {
        Self {
            all: true,
            exceptions: BTreeSet::new(),
        }
    }
    #[must_use]
    pub fn contains(&self, id: BoardNodeId) -> bool {
        self.all != self.exceptions.contains(&id.uuid())
    }
    /// Replaces or toggles one verified occurrence. Tombstone IDs survive undo/redo.
    /// # Errors
    /// Exceeds the document's maximum node count.
    pub fn point(&mut self, id: Option<BoardNodeId>, toggle: bool) -> Result<(), CatalogError> {
        if !toggle {
            *self = Self::default();
        }
        if let Some(id) = id {
            if toggle && self.exceptions.remove(&id.uuid()) {
                return Ok(());
            }
            if self.exceptions.len() == MAX_BOARD_SELECTION_EXCEPTIONS {
                return Err(CatalogError::BoardOperationLimit);
            }
            self.exceptions.insert(id.uuid());
        }
        Ok(())
    }
    #[must_use]
    pub fn exception_count(&self) -> usize {
        self.exceptions.len()
    }
    #[must_use]
    pub fn all_without_exceptions(&self) -> bool {
        self.all && self.exceptions.is_empty()
    }
}
#[derive(Clone, Copy, Debug)]
pub struct BoardSelectionSnapshot {
    pub revision: u64,
    pub count: usize,
    pub single_node: Option<BoardNodeId>,
    pub bounds: Option<BoardSpatialBounds>,
}
/// A durable predicate normalized against the current document, including nonresident occurrences.
#[derive(Clone, Debug)]
pub struct BoardRestoredSelection {
    pub token: BoardSelectionToken,
    pub snapshot: BoardSelectionSnapshot,
    pub active: Option<BoardNodeId>,
}
/// Point queries avoid walking a large document for a sparse selection. Dense predicates instead
/// share the document walk used by Select All. The density probe uses a covering index and stops
/// after twice the exception count, so even its unsuccessful work is bounded by the selection.
fn walk_selection(
    tx: &rusqlite::Transaction<'_>,
    board: Uuid,
    token: &BoardSelectionToken,
) -> Result<bool, CatalogError> {
    if token.all {
        return Ok(true);
    }
    if token.exceptions.len() < 4096 {
        return Ok(false);
    }
    let limit =
        i64::try_from(token.exceptions.len() * 2 + 1).map_err(|_| CatalogError::BoardOperationLimit)?;
    let mut statement =
        tx.prepare("SELECT count(*) FROM (SELECT 1 FROM board_nodes WHERE board_id=?1 LIMIT ?2)")?;
    let count: i64 = statement.query_row(rusqlite::params![board, limit], |row| row.get(0))?;
    #[cfg(test)]
    crate::viewer_session::tests::phase_probe::record_statement(&statement);
    Ok(count < limit)
}
impl CatalogStore {
    /// Normalizes only the active hint against a fixed document revision. The predicate is not
    /// changed or fully evaluated; callers must still validate it in their write transaction.
    /// # Errors
    /// Stale/deleted document, malformed predicate or stored hierarchy, or database failure.
    pub fn board_selection_active(
        &mut self,
        board: Uuid,
        revision: u64,
        token: &BoardSelectionToken,
        active: Option<BoardNodeId>,
    ) -> Result<Option<BoardNodeId>, CatalogError> {
        token.validate()?;
        let tx = self.connection.transaction()?;
        crate::board_documents::check_revision(&tx, board, revision, false)?;
        let active = Self::visible_selected_active(&tx, board, token, active)?;
        tx.commit()?;
        Ok(active)
    }

    /// Restores a saved predicate without weakening validation of ordinary selection commands.
    /// Unknown/foreign exceptions are removed; tombstones and hidden descendants survive for undo.
    /// # Errors
    /// Missing/deleted document, malformed predicate, hierarchy or bounds, or database failure.
    pub fn restore_board_selection(
        &mut self,
        board: Uuid,
        token: &BoardSelectionToken,
        active: Option<BoardNodeId>,
    ) -> Result<BoardRestoredSelection, CatalogError> {
        let tx = self.connection.transaction()?;
        let revision = tx.query_row(
            "SELECT revision FROM boards WHERE id=?1 AND document_kind='moodboard' AND deleted_at IS NULL",
            [board],
            |row| row.get::<_, i64>(0),
        ).optional()?.ok_or(CatalogError::BoardDocumentNotFound(board))?;
        let revision = u64::try_from(revision).map_err(|_| CatalogError::InvalidBoardDocument)?;
        let restored = Self::restore_board_selection_in_transaction(&tx, board, revision, token, active)?;
        tx.commit()?;
        Ok(restored)
    }
    pub(crate) fn restore_board_selection_in_transaction(
        tx: &rusqlite::Transaction<'_>,
        board: Uuid,
        revision: u64,
        token: &BoardSelectionToken,
        active: Option<BoardNodeId>,
    ) -> Result<BoardRestoredSelection, CatalogError> {
        token.validate()?;
        let mut normalized = token.clone();
        if !token.exceptions.is_empty() {
            normalized.exceptions.clear();
            let mut statement = tx.prepare("SELECT id FROM board_nodes WHERE board_id=?1")?;
            let mut rows = statement.query([board])?;
            while let Some(row) = rows.next()? {
                let id: Uuid = row.get(0)?;
                if token.exceptions.contains(&id) {
                    normalized.exceptions.insert(id);
                }
            }
        }
        let snapshot = Self::board_selection_snapshot_in_transaction(tx, board, revision, &normalized)?;
        let active = Self::visible_selected_active(tx, board, &normalized, active)?;
        Ok(BoardRestoredSelection {
            token: normalized,
            snapshot,
            active,
        })
    }
    pub(crate) fn visible_selected_active(
        tx: &rusqlite::Transaction<'_>,
        board: Uuid,
        token: &BoardSelectionToken,
        active: Option<BoardNodeId>,
    ) -> Result<Option<BoardNodeId>, CatalogError> {
        let Some(active) = active.filter(|id| token.contains(*id)) else {
            return Ok(None);
        };
        let state = tx
            .query_row(
                "SELECT parent_id FROM board_nodes WHERE board_id=?1 AND id=?2 AND present=1",
                rusqlite::params![board, active.uuid()],
                |row| row.get::<_, Option<Uuid>>(0),
            )
            .optional()?;
        let Some(parent) = state else {
            return Ok(None);
        };
        let hidden = crate::board_visible_extent::BoardVisibility::default().hidden(tx, board, parent)?;
        Ok((!hidden).then_some(active))
    }
    /// Evaluates a document-wide selection against one revision, regardless of residency.
    /// Only IDs, hierarchy flags and canonical bounds are projected; no payloads or media joins.
    /// # Errors
    /// Stale/deleted document, foreign IDs or malformed stored hierarchy/bounds.
    pub fn board_selection_snapshot(
        &mut self,
        board: Uuid,
        revision: u64,
        token: &BoardSelectionToken,
    ) -> Result<BoardSelectionSnapshot, CatalogError> {
        let tx = self.connection.transaction()?;
        let snapshot = Self::board_selection_snapshot_in_transaction(&tx, board, revision, token)?;
        tx.commit()?;
        Ok(snapshot)
    }
    pub(crate) fn board_selection_snapshot_in_transaction(
        tx: &rusqlite::Transaction<'_>,
        board: Uuid,
        revision: u64,
        token: &BoardSelectionToken,
    ) -> Result<BoardSelectionSnapshot, CatalogError> {
        token.validate()?;
        crate::board_documents::check_revision(tx, board, revision, false)?;
        let mut visibility = crate::board_visible_extent::BoardVisibility::default();
        if !walk_selection(tx, board, token)? {
            let mut count = 0;
            let mut single_node = None;
            let mut bounds = None;
            {
                let mut statement=tx.prepare("SELECT n.parent_id,n.present,e.min_x,e.max_x,e.min_y,e.max_y FROM board_nodes n LEFT JOIN board_spatial_entries e ON e.node_id=n.id WHERE n.id=?1 AND n.board_id=?2")?;
                for id in &token.exceptions {
                    let row = statement.query_row(rusqlite::params![id, board], |r| {
                        Ok((
                            r.get::<_, Option<Uuid>>(0)?,
                            r.get::<_, bool>(1)?,
                            r.get::<_, Option<f64>>(2)?,
                            r.get::<_, Option<f64>>(3)?,
                            r.get::<_, Option<f64>>(4)?,
                            r.get::<_, Option<f64>>(5)?,
                        ))
                    })?;
                    if !row.1 || visibility.hidden(tx, board, row.0)? {
                        continue;
                    }
                    let rect = BoardSpatialBounds {
                        min_x: row.2.ok_or(CatalogError::InvalidBoardOperation)?,
                        max_x: row.3.ok_or(CatalogError::InvalidBoardOperation)?,
                        min_y: row.4.ok_or(CatalogError::InvalidBoardOperation)?,
                        max_y: row.5.ok_or(CatalogError::InvalidBoardOperation)?,
                    };
                    rect.validate()?;
                    count += 1;
                    single_node = if count == 1 {
                        Some(BoardNodeId::new(*id)?)
                    } else {
                        None
                    };
                    bounds = Some(union(bounds, rect));
                }
                #[cfg(test)]
                crate::viewer_session::tests::phase_probe::record_statement(&statement);
            }
            return Ok(BoardSelectionSnapshot {
                revision,
                count,
                single_node,
                bounds,
            });
        }
        let mut known = 0;
        let mut count = 0;
        let mut single_node = None;
        let mut bounds: Option<BoardSpatialBounds> = None;
        let mut statement = tx.prepare("SELECT n.id,n.parent_id,n.present,e.min_x,e.max_x,e.min_y,e.max_y FROM board_nodes n LEFT JOIN board_spatial_entries e ON e.node_id=n.id WHERE n.board_id=?1")?;
        let mut rows = statement.query([board])?;
        while let Some(row) = rows.next()? {
            let id: Uuid = row.get(0)?;
            if token.exceptions.contains(&id) {
                known += 1;
            }
            if !row.get::<_, bool>(2)?
                || !token.contains(BoardNodeId::new(id)?)
                || visibility.hidden(tx, board, row.get(1)?)?
            {
                continue;
            }
            let rect = BoardSpatialBounds {
                min_x: row.get(3)?,
                max_x: row.get(4)?,
                min_y: row.get(5)?,
                max_y: row.get(6)?,
            };
            rect.validate()?;
            count += 1;
            single_node = if count == 1 {
                Some(BoardNodeId::new(id)?)
            } else {
                None
            };
            bounds = Some(union(bounds, rect));
        }
        if known != token.exceptions.len() {
            return Err(CatalogError::InvalidBoardOperation);
        }
        drop(rows);
        #[cfg(test)]
        crate::viewer_session::tests::phase_probe::record_statement(&statement);
        drop(statement);
        Ok(BoardSelectionSnapshot {
            revision,
            count,
            single_node,
            bounds,
        })
    }
}
#[cfg(test)]
#[path = "board-selection-restore-tests.rs"]
mod restore_tests;
pub fn union(bounds: Option<BoardSpatialBounds>, rect: BoardSpatialBounds) -> BoardSpatialBounds {
    bounds.map_or(rect, |old| BoardSpatialBounds {
        min_x: old.min_x.min(rect.min_x),
        max_x: old.max_x.max(rect.max_x),
        min_y: old.min_y.min(rect.min_y),
        max_y: old.max_y.max(rect.max_y),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoardCommand, BoardNodeMutation, BoardTransform, CanvasRect};
    type TestResult = Result<(), Box<dyn std::error::Error>>;
    fn create(store: &mut CatalogStore) -> Result<Uuid, CatalogError> {
        let id = Uuid::new_v4();
        store.apply_board_operation(
            id,
            0,
            Uuid::new_v4(),
            &BoardCommand::CreateDocument {
                name: "Selection".into(),
            },
            1,
        )?;
        Ok(id)
    }
    fn note(
        store: &mut CatalogStore,
        board: Uuid,
        parent: Option<BoardNodeId>,
        group: bool,
    ) -> Result<BoardNodeId, CatalogError> {
        let id = BoardNodeId::new(Uuid::new_v4())?;
        let transform = BoardTransform {
            rect: CanvasRect::new(900_000_000.125, 20.0, 200.0, 100.0)?,
            rotation_degrees: 45.0,
            crop: None,
        };
        let mutation = if group {
            BoardNodeMutation::AddGroup {
                id,
                parent,
                transform,
            }
        } else {
            BoardNodeMutation::AddNote {
                id,
                text: "Private note body".into(),
                parent,
                transform,
            }
        };
        store.apply_board_operation(
            board,
            store.board_document(board)?.revision,
            Uuid::new_v4(),
            &BoardCommand::EditNodes {
                mutations: vec![mutation],
            },
            1,
        )?;
        Ok(id)
    }
    #[test]
    fn token_toggles_occurrences_all_and_none_without_expanding_all() -> TestResult {
        let first = BoardNodeId::new(Uuid::new_v4())?;
        let second = BoardNodeId::new(Uuid::new_v4())?;
        let mut token = BoardSelectionToken::all();
        assert_eq!(token.exception_count(), 0);
        assert!(token.contains(first));
        token.point(Some(first), true)?;
        assert!(!token.contains(first));
        assert!(token.contains(second));
        token.point(Some(first), true)?;
        assert!(token.contains(first));
        assert_eq!(token.exception_count(), 0);
        token.point(Some(second), false)?;
        assert!(!token.contains(first));
        assert!(token.contains(second));
        token.point(None, false)?;
        assert!(!token.contains(second));
        Ok(())
    }
    #[test]
    fn snapshot_fences_visibility_foreign_ids_and_retains_tombstones_for_undo() -> TestResult {
        let mut store = CatalogStore::open_in_memory(false)?;
        let board = create(&mut store)?;
        let foreign = create(&mut store)?;
        let group = note(&mut store, board, None, true)?;
        let child = note(&mut store, board, Some(group), false)?;
        let outside = note(&mut store, foreign, None, false)?;
        let mut token = BoardSelectionToken::all();
        let revision = store.board_document(board)?.revision;
        let all = store.board_selection_snapshot(board, revision, &token)?;
        assert_eq!(all.count, 2);
        assert!(all.bounds.ok_or("missing selected bounds")?.min_x < 900_000_000.125);
        store.apply_board_operation(
            board,
            revision,
            Uuid::new_v4(),
            &BoardCommand::EditNodes {
                mutations: vec![BoardNodeMutation::SetFlags {
                    id: group,
                    locked: false,
                    collapsed: true,
                }],
            },
            1,
        )?;
        assert!(store.board_selection_snapshot(board, revision, &token).is_err());
        let revision = store.board_document(board)?.revision;
        assert_eq!(store.board_selection_snapshot(board, revision, &token)?.count, 1);
        token.point(Some(child), false)?;
        assert_eq!(store.board_selection_snapshot(board, revision, &token)?.count, 0);
        store.apply_board_operation(board, revision, Uuid::new_v4(), &BoardCommand::Undo, 1)?;
        let revision = store.board_document(board)?.revision;
        assert_eq!(store.board_selection_snapshot(board, revision, &token)?.count, 1);
        store.apply_board_operation(
            board,
            revision,
            Uuid::new_v4(),
            &BoardCommand::EditNodes {
                mutations: vec![BoardNodeMutation::Remove { id: child }],
            },
            1,
        )?;
        let revision = store.board_document(board)?.revision;
        assert_eq!(store.board_selection_snapshot(board, revision, &token)?.count, 0);
        store.apply_board_operation(board, revision, Uuid::new_v4(), &BoardCommand::Undo, 1)?;
        let revision = store.board_document(board)?.revision;
        assert_eq!(store.board_selection_snapshot(board, revision, &token)?.count, 1);
        token.point(Some(outside), true)?;
        assert!(store.board_selection_snapshot(board, revision, &token).is_err());
        Ok(())
    }
    #[test]
    fn all_token_counts_50k_nodes_outside_any_resident_window() -> TestResult {
        let mut store = CatalogStore::open_in_memory(false)?;
        let board = create(&mut store)?;
        let first = BoardNodeId::new(Uuid::new_v4())?;
        let tx = store.connection.transaction()?;
        {
            let mut insert=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'note',?3,0,32,32,?4,'{\"text\":\"Private fixture\"}',1)")?;
            for index in 0..50_000_u32 {
                insert.execute(rusqlite::params![
                    if index == 0 { first.uuid() } else { Uuid::new_v4() },
                    board,
                    f64::from(index) * 64.0,
                    index
                ])?;
            }
        }
        tx.commit()?;
        let mut token = BoardSelectionToken::all();
        let snapshot = store.board_selection_snapshot(board, 0, &token)?;
        assert_eq!(snapshot.count, 50_000);
        assert_eq!(token.exception_count(), 0);
        token.point(Some(first), true)?;
        assert_eq!(store.board_selection_snapshot(board, 0, &token)?.count, 49_999);
        assert_eq!(token.exception_count(), 1);
        Ok(())
    }
}
