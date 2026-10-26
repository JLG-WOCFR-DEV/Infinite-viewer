//! Explicit aggregate history namespace, without transporting a query as a root.

use atlas_rename_core::RenameOwner;
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::{CatalogError, CatalogStore, UserRenameOperation};

#[derive(Clone, Copy)]
pub enum HistoryScope {
    Root(Uuid),
    SourceQuery(Uuid),
}
impl HistoryScope {
    pub const fn matches(self, owner: RenameOwner) -> bool {
        match (self, owner) {
            (Self::Root(expected), RenameOwner::Root(actual)) => expected.as_u128() == actual.as_u128(),
            (Self::SourceQuery(expected), RenameOwner::SourceQuery(actual)) => {
                expected.as_u128() == actual.query_id.as_u128()
            }
            _ => false,
        }
    }
}

/// A stable history boundary in the query namespace, distinct from root cursors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceQueryRenameCursor {
    query_id: Uuid,
    created_at_ms: i64,
    operation_id: Uuid,
}
impl SourceQueryRenameCursor {
    /// Encodes a namespace-bound, versioned cursor without native evidence.
    #[must_use]
    pub fn encode_token(self) -> String {
        format!(
            "ivq1_{}_{}_{}",
            self.query_id.simple(),
            self.created_at_ms,
            self.operation_id.simple()
        )
    }
    /// Decodes a cursor and rejects any other query or root namespace.
    ///
    /// # Errors
    /// Rejects malformed, noncanonical, nil or negative boundaries.
    pub fn decode_token(expected_query_id: Uuid, token: &str) -> Result<Self, CatalogError> {
        if token.len() > 96 {
            return Err(CatalogError::InvalidRenameOperationQuery);
        }
        let mut parts = token.split('_');
        if parts.next() != Some("ivq1") {
            return Err(CatalogError::InvalidRenameOperationQuery);
        }
        let invalid = || CatalogError::InvalidRenameOperationQuery;
        let query_id = Uuid::parse_str(parts.next().ok_or_else(invalid)?).map_err(|_| invalid())?;
        let created_at_ms = parts
            .next()
            .ok_or_else(invalid)?
            .parse::<i64>()
            .map_err(|_| invalid())?;
        let operation_id = Uuid::parse_str(parts.next().ok_or_else(invalid)?).map_err(|_| invalid())?;
        let cursor = Self {
            query_id,
            created_at_ms,
            operation_id,
        };
        if parts.next().is_some()
            || query_id.is_nil()
            || query_id != expected_query_id
            || operation_id.is_nil()
            || created_at_ms < 0
            || cursor.encode_token() != token
        {
            return Err(invalid());
        }
        Ok(cursor)
    }
}

/// Redacted aggregate operations ordered by immutable creation evidence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceQueryRenameOperationsPage {
    /// The explicit semantic owner of the page.
    pub query_id: Uuid,
    /// Summaries contain no root capabilities or native paths.
    pub operations: Vec<UserRenameOperation>,
    /// Namespace-bound cursor for the next older page.
    pub next_cursor: Option<SourceQueryRenameCursor>,
}

impl CatalogStore {
    /// Loads stable history for one query, including sources removed after preparation.
    ///
    /// # Errors
    /// Rejects nil owners, invalid limits, foreign cursors and malformed journal evidence.
    pub fn list_source_query_rename_operations(
        &self,
        query_id: Uuid,
        cursor: Option<SourceQueryRenameCursor>,
        limit: usize,
    ) -> Result<SourceQueryRenameOperationsPage, CatalogError> {
        if query_id.is_nil()
            || !(1..=super::rename::MAX_USER_RENAME_OPERATION_PAGE_SIZE).contains(&limit)
            || cursor.is_some_and(|cursor| {
                cursor.query_id != query_id || cursor.created_at_ms < 0 || cursor.operation_id.is_nil()
            })
        {
            return Err(CatalogError::InvalidRenameOperationQuery);
        }
        ensure_owned_aggregates(&self.connection)?;
        let query = format!("{} WHERE operation.owner_kind = 'source_query' AND owner.query_id = ?1
          AND (?2 IS NULL OR operation.created_at_ms < ?2 OR (operation.created_at_ms = ?2 AND operation.operation_id < ?3))
          ORDER BY operation.created_at_ms DESC, operation.operation_id DESC LIMIT ?4", super::rename::USER_RENAME_OPERATION_BASE_QUERY);
        let mut statement = self.connection.prepare(&query)?;
        let mut rows = statement.query(params![
            query_id,
            cursor.map(|cursor| cursor.created_at_ms),
            cursor.map(|cursor| cursor.operation_id),
            super::storage::sqlite_usize(limit + 1, "query rename history limit")?
        ])?;
        let mut operations = Vec::with_capacity(limit + 1);
        while let Some(row) = rows.next()? {
            operations.push(super::rename::user_rename_operation_from_row(
                row,
                HistoryScope::SourceQuery(query_id),
            )?);
        }
        let more = operations.len() > limit;
        operations.truncate(limit);
        let next_cursor = if more {
            operations.last().map(|operation| SourceQueryRenameCursor {
                query_id,
                created_at_ms: operation.created_at_ms,
                operation_id: operation.operation_id,
            })
        } else {
            None
        };
        Ok(SourceQueryRenameOperationsPage {
            query_id,
            operations,
            next_cursor,
        })
    }

    /// Loads one redacted operation only in its explicit query namespace.
    ///
    /// # Errors
    /// Rejects invalid identities and malformed ownership, including a missing owner row.
    pub fn source_query_rename_operation_status(
        &self,
        query_id: Uuid,
        operation_id: Uuid,
    ) -> Result<Option<UserRenameOperation>, CatalogError> {
        if query_id.is_nil() || operation_id.is_nil() {
            return Err(CatalogError::InvalidRenameOperationQuery);
        }
        let header = self
            .connection
            .query_row(
                "SELECT root_id, owner_kind FROM rename_operations WHERE operation_id = ?1",
                [operation_id],
                |row| Ok((row.get::<_, Uuid>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((root_id, kind)) = header else {
            return Ok(None);
        };
        if kind == "root" {
            return Ok(None);
        }
        let owner = super::rename_scope::load_owner(&self.connection, operation_id, root_id)?;
        if !HistoryScope::SourceQuery(query_id).matches(owner) {
            return Ok(None);
        }
        let query = format!(
            "{} WHERE operation.owner_kind = 'source_query' AND owner.query_id = ?1 AND operation.operation_id = ?2",
            super::rename::USER_RENAME_OPERATION_BASE_QUERY
        );
        let mut statement = self.connection.prepare(&query)?;
        let mut rows = statement.query(params![query_id, operation_id])?;
        let result = rows
            .next()?
            .map(|row| {
                super::rename::user_rename_operation_from_row(row, HistoryScope::SourceQuery(query_id))
            })
            .transpose()?;
        if rows.next()?.is_some() {
            return Err(CatalogError::MalformedRenameJournal);
        }
        Ok(result)
    }
}

fn ensure_owned_aggregates(connection: &rusqlite::Connection) -> Result<(), CatalogError> {
    let unowned: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM rename_operations operation LEFT JOIN rename_query_owners owner USING(operation_id) WHERE operation.owner_kind = 'source_query' AND owner.operation_id IS NULL)", [], |row| row.get(0))?;
    if unowned {
        return Err(CatalogError::MalformedRenameJournal);
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use atlas_rename_core::{RenameEntryRoot, RenameOperationState, SourceQueryRenameContext};

    #[test]
    fn query_history_cursor_never_accepts_a_root_or_foreign_query_namespace() -> Result<(), CatalogError> {
        let query = Uuid::new_v4();
        let cursor = SourceQueryRenameCursor {
            query_id: query,
            operation_id: Uuid::new_v4(),
            created_at_ms: 9,
        };
        let token = cursor.encode_token();
        assert_eq!(SourceQueryRenameCursor::decode_token(query, &token)?, cursor);
        assert!(SourceQueryRenameCursor::decode_token(Uuid::new_v4(), &token).is_err());
        assert!(super::super::UserRenameOperationCursor::decode_token(query, &token).is_err());
        assert!(SourceQueryRenameCursor::decode_token(query, &token.replace("ivq1", "ivr1")).is_err());
        assert!(SourceQueryRenameCursor::decode_token(query, &token.replace("_9_", "_-1_")).is_err());
        Ok(())
    }

    #[test]
    fn query_history_is_stable_separate_and_survives_membership_removal()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        image::ImageBuffer::from_pixel(7, 5, image::Rgba([11_u8, 23, 37, 255]))
            .save(directory.path().join("before.png"))?;
        let mut store = CatalogStore::open_in_memory(true)?;
        crate::tests::reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let seed = crate::tests::prepared_operation_for_single_location(
            &store,
            directory.path(),
            Uuid::new_v4(),
            100,
        )?;
        let root = seed.root_id();
        store.choose_sources(&[(root, "Chosen".into())], 10)?;
        let query = store.create_source_query(&[root], 10)?;
        let other = store.create_source_query(&[root], 10)?;
        let context = SourceQueryRenameContext {
            query_id: query.query_id,
            expected_revision: query.revision,
        };
        let mut ids = Vec::new();
        for time in [100, 110, 120] {
            let raw = crate::tests::prepared_operation_for_single_location(
                &store,
                directory.path(),
                Uuid::new_v4(),
                time,
            )?;
            let roots = raw
                .entries()
                .iter()
                .map(|entry| RenameEntryRoot {
                    location_id: entry.location_id(),
                    root_id: root,
                })
                .collect();
            let operation = raw.with_source_query(context, roots)?;
            ids.push(operation.operation_id());
            store.prepare_rename_operation(&operation)?;
            store.transition_rename_operation(
                operation.operation_id(),
                0,
                RenameOperationState::Prepared,
                RenameOperationState::Cancelled,
                200,
                None,
            )?;
        }
        let first = store.list_source_query_rename_operations(query.query_id, None, 1)?;
        assert_eq!(first.operations[0].operation_id, ids[2]);
        let cursor = first.next_cursor.ok_or("missing cursor")?;
        let token = cursor.encode_token();
        let next = store.list_source_query_rename_operations(
            query.query_id,
            Some(SourceQueryRenameCursor::decode_token(query.query_id, &token)?),
            2,
        )?;
        assert_eq!(
            next.operations
                .iter()
                .map(|operation| operation.operation_id)
                .collect::<Vec<_>>(),
            vec![ids[1], ids[0]]
        );
        assert!(next.next_cursor.is_none());
        assert!(
            store
                .list_source_query_rename_operations(other.query_id, None, 1)?
                .operations
                .is_empty()
        );
        assert!(
            store
                .list_user_rename_operations(root, None, 10)?
                .operations
                .is_empty()
        );
        assert!(
            store
                .source_query_rename_operation_status(other.query_id, ids[0])?
                .is_none()
        );
        assert!(store.rename_operation_status(root, ids[0])?.is_none());
        store.remove_chosen_source(root, 300)?;
        assert_eq!(
            store
                .list_source_query_rename_operations(query.query_id, None, 10)?
                .operations
                .len(),
            3
        );
        assert!(
            store
                .source_query_rename_operation_status(query.query_id, ids[0])?
                .is_some()
        );
        store
            .connection
            .execute_batch("DROP TRIGGER rename_query_owner_delete_guard")?;
        store.connection.execute(
            "DELETE FROM rename_query_owners WHERE operation_id = ?1",
            [ids[0]],
        )?;
        assert!(matches!(
            store.source_query_rename_operation_status(query.query_id, ids[0]),
            Err(CatalogError::MalformedRenameJournal)
        ));
        assert!(matches!(
            store.list_source_query_rename_operations(query.query_id, None, 10),
            Err(CatalogError::MalformedRenameJournal)
        ));
        assert!(store.rename_operation_status(root, ids[0])?.is_none());
        Ok(())
    }
}
