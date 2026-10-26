//! Legacy canvas positions.

use std::collections::HashSet;

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use crate::{CanvasRect, CatalogError, CatalogStore, schema::record_board_node_source};

pub const MAX_CANVAS_POSITION_BATCH: usize = 4_096;

impl CatalogStore {
    /// Persists one freeform Canvas rectangle on the root's default board.
    ///
    /// The opaque location capability is checked against the requested root before any board is
    /// created. The default board and asset node are then upserted in one immediate transaction so
    /// another catalogue writer cannot expose a partial placement.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::InvalidCanvasRect`] for unsafe world coordinates,
    /// [`CatalogError::AssetLocationNotFound`] when the capability is stale or belongs to another
    /// root, or the underlying `SQLite` error.
    pub fn set_canvas_position(
        &mut self,
        root_id: Uuid,
        location_key: Uuid,
        rect: CanvasRect,
        updated_at_ms: i64,
    ) -> Result<CanvasRect, CatalogError> {
        let positions = self.set_canvas_positions(root_id, &[(location_key, rect)], updated_at_ms)?;
        Ok(positions[0].1)
    }

    /// Persists a bounded group of freeform Canvas rectangles atomically.
    ///
    /// Every opaque location capability must belong to the requested root. Validation, default-board
    /// creation and all node upserts share one immediate transaction, so a multi-image gesture is
    /// either fully visible or fully rolled back.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::InvalidCanvasPositionBatch`] for an empty or oversized group,
    /// [`CatalogError::DuplicateCanvasPosition`] for repeated locations, the same capability and
    /// rectangle errors as [`Self::set_canvas_position`], or the underlying `SQLite` error.
    pub fn set_canvas_positions(
        &mut self,
        root_id: Uuid,
        positions: &[(Uuid, CanvasRect)],
        updated_at_ms: i64,
    ) -> Result<Vec<(Uuid, CanvasRect)>, CatalogError> {
        if positions.is_empty() || positions.len() > MAX_CANVAS_POSITION_BATCH {
            return Err(CatalogError::InvalidCanvasPositionBatch);
        }
        let mut seen = HashSet::with_capacity(positions.len());
        let mut validated = Vec::with_capacity(positions.len());
        for &(location_key, rect) in positions {
            if !seen.insert(location_key) {
                return Err(CatalogError::DuplicateCanvasPosition(location_key));
            }
            validated.push((
                location_key,
                CanvasRect::new(rect.x, rect.y, rect.width, rect.height)?,
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut resolved = Vec::with_capacity(validated.len());
        {
            let mut resolve = transaction.prepare_cached(
                "SELECT asset_id
                 FROM asset_locations
                 WHERE root_id = ?1 AND location_id = ?2 AND path_key_verified = 1",
            )?;
            for &(location_key, rect) in &validated {
                let asset_id = resolve
                    .query_row(params![root_id, location_key], |row| row.get::<_, Uuid>(0))
                    .optional()?
                    .ok_or(CatalogError::AssetLocationNotFound)?;
                resolved.push((location_key, asset_id, rect));
            }
        }

        let proposed_board_id = Uuid::new_v4();
        transaction.execute(
            "INSERT INTO boards (
               id, name, camera_x, camera_y, camera_log2_zoom,
               created_at, updated_at, root_id, is_default
             ) VALUES (?1, 'Canvas', 0, 0, 0, ?2, ?2, ?3, 1)
             ON CONFLICT DO NOTHING",
            params![proposed_board_id, updated_at_ms, root_id],
        )?;
        let board_id = transaction.query_row(
            "SELECT id FROM boards WHERE root_id = ?1 AND is_default = 1",
            [root_id],
            |row| row.get::<_, Uuid>(0),
        )?;
        {
            let mut upsert = transaction.prepare_cached(
                "INSERT INTO board_nodes (
                   id, board_id, asset_id, parent_id, node_kind,
                   x, y, width, height, rotation_degrees, z_order,
                   locked, collapsed, payload_json, updated_at, location_id
                 ) VALUES (
                   ?1, ?2, ?3, NULL, 'asset',
                   ?4, ?5, ?6, ?7, 0,
                   COALESCE((SELECT MAX(z_order) + 1 FROM board_nodes WHERE board_id = ?2), 0),
                   0, 0, NULL, ?8, ?9
                 )
                 ON CONFLICT(id) DO UPDATE SET
                   asset_id = excluded.asset_id,
                   x = excluded.x,
                   y = excluded.y,
                   width = excluded.width,
                   height = excluded.height,
                   updated_at = excluded.updated_at",
            )?;
            let mut lookup = transaction.prepare_cached(
                "SELECT node_id FROM board_legacy_locations WHERE board_id = ?1 AND location_id = ?2",
            )?;
            let mut map = transaction.prepare_cached("INSERT INTO board_legacy_locations(board_id, location_id, node_id) VALUES (?1, ?2, ?3) ON CONFLICT(board_id, location_id) DO NOTHING")?;
            for &(location_key, asset_id, rect) in &resolved {
                let node_id = lookup
                    .query_row(params![board_id, location_key], |row| row.get::<_, Uuid>(0))
                    .optional()?
                    .unwrap_or_else(Uuid::new_v4);
                upsert.execute(params![
                    node_id,
                    board_id,
                    asset_id,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    updated_at_ms,
                    location_key,
                ])?;
                map.execute(params![board_id, location_key, node_id])?;
                record_board_node_source(&transaction, node_id, location_key)?;
            }
        }
        transaction.execute(
            "UPDATE boards SET updated_at = ?2 WHERE id = ?1",
            params![board_id, updated_at_ms],
        )?;
        transaction.commit()?;
        Ok(validated)
    }
}
