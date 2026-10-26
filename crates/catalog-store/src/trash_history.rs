//! Bounded, redacted history for the chrome; private receipts remain in the journal.
use super::{CatalogError, CatalogStore, TrashState, params};
use rusqlite::{OptionalExtension, Transaction};
use uuid::Uuid;

pub const MAX_TERMINAL_TRASH_HISTORY: usize = 256;
pub struct TrashHistoryEntry {
    pub operation_id: Uuid,
    pub file_name: String,
    pub state: TrashState,
    pub failure_code: Option<String>,
    pub updated_at_ms: i64,
}
pub struct TrashHistoryPage {
    pub entries: Vec<TrashHistoryEntry>,
    pub next_cursor: Option<Uuid>,
    pub total: usize,
    pub pending: usize,
    pub active: usize,
}
impl CatalogStore {
    /// Returns a bounded newest-first history without paths, identities or bookmark bytes.
    /// # Errors
    /// Invalid cursors, limits, malformed journal evidence or database errors.
    pub fn trash_history(
        &self,
        cursor: Option<Uuid>,
        limit: usize,
    ) -> Result<TrashHistoryPage, CatalogError> {
        if !(1..=50).contains(&limit) {
            return Err(CatalogError::InvalidTrashOperation);
        }
        let sequence: Option<i64> = if let Some(id) = cursor {
            Some(
                self.connection
                    .query_row(
                        "SELECT sequence FROM trash_operations WHERE operation_id = ?1",
                        [id],
                        |row| row.get(0),
                    )
                    .optional()?
                    .ok_or(CatalogError::InvalidTrashOperation)?,
            )
        } else {
            None
        };
        let mut statement = self.connection.prepare("SELECT operation_id, failure_code, updated_at_ms FROM trash_operations WHERE ?1 IS NULL OR sequence < ?1 ORDER BY sequence DESC LIMIT ?2")?;
        let rows = statement
            .query_map(
                params![
                    sequence,
                    i64::try_from(limit + 1).map_err(|_| CatalogError::InvalidTrashOperation)?
                ],
                |row| {
                    Ok((
                        row.get::<_, Uuid>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let has_more = rows.len() > limit;
        let mut entries = Vec::with_capacity(limit);
        for (id, failure_code, updated_at_ms) in rows.into_iter().take(limit) {
            let operation = self.read_trash(id)?;
            let path = operation.evidence.original_path.to_path_buf()?;
            let file_name = path
                .file_name()
                .ok_or(CatalogError::InvalidTrashOperation)?
                .to_string_lossy()
                .into_owned();
            entries.push(TrashHistoryEntry {
                operation_id: id,
                file_name,
                state: operation.state,
                failure_code,
                updated_at_ms,
            });
        }
        let next_cursor = if has_more {
            entries.last().map(|entry| entry.operation_id)
        } else {
            None
        };
        let (total, pending, active): (i64, i64, i64) = self.connection.query_row("SELECT COUNT(*), COALESCE(SUM(state IN ('prepared', 'moved', 'restoring')), 0), COALESCE(SUM(state IN ('prepared', 'moved', 'trashed', 'restoring')), 0) FROM trash_operations", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        let count = |value| usize::try_from(value).map_err(|_| CatalogError::InvalidTrashOperation);
        Ok(TrashHistoryPage {
            entries,
            next_cursor,
            total: count(total)?,
            pending: count(pending)?,
            active: count(active)?,
        })
    }

    /// Records a redacted recovery problem without changing its recoverable phase.
    /// # Errors
    /// Unknown or closed operations, invalid codes or database errors.
    pub fn set_trash_failure(&self, id: Uuid, code: &str, now: i64) -> Result<(), CatalogError> {
        if !matches!(
            code,
            "source-unavailable" | "receipt-unavailable" | "identity-changed" | "catalogue-unavailable"
        ) || now < 0
        {
            return Err(CatalogError::InvalidTrashOperation);
        }
        let count = self.connection.execute("UPDATE trash_operations SET failure_code = ?2, updated_at_ms = MAX(updated_at_ms, ?3) WHERE operation_id = ?1 AND state IN ('prepared', 'moved', 'trashed', 'restoring')", params![id, code, now])?;
        if count != 1 {
            return Err(CatalogError::InvalidTrashOperation);
        }
        Ok(())
    }

    /// Explicitly forgets a completed operation; this never changes a file or its availability.
    /// # Errors
    /// An unfinished operation cannot be discarded; missing records and database errors are rejected.
    pub fn forget_trash_history(&mut self, id: Uuid) -> Result<(), CatalogError> {
        let tx = self.connection.transaction()?;
        let count = tx.execute("DELETE FROM trash_operations WHERE operation_id = ?1 AND state IN ('trashed', 'restored', 'cancelled')", [id])?;
        if count != 1 {
            return Err(CatalogError::InvalidTrashOperation);
        }
        tx.commit()?;
        Ok(())
    }
}

pub fn prune_terminal(tx: &Transaction<'_>) -> Result<(), CatalogError> {
    tx.execute("DELETE FROM trash_operations WHERE sequence IN (SELECT sequence FROM trash_operations WHERE state IN ('restored', 'cancelled') ORDER BY updated_at_ms DESC, sequence DESC LIMIT -1 OFFSET ?1)", [i64::try_from(MAX_TERMINAL_TRASH_HISTORY).map_err(|_| CatalogError::InvalidTrashOperation)?])?;
    Ok(())
}
