//! Semantic append: placement and source validation stay in the catalogue transaction.
use crate::{
    BoardNodeId, BoardNodeMutation, BoardTransform, CanvasRect, CatalogError, MAX_BOARD_MUTATION_NODES,
};
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoardAppendAsset {
    pub id: BoardNodeId,
    pub asset_id: Uuid,
    pub location_key: Uuid,
}
pub fn validate(assets: &[BoardAppendAsset]) -> Result<(), CatalogError> {
    if assets.is_empty() || assets.len() > MAX_BOARD_MUTATION_NODES {
        return Err(CatalogError::BoardOperationLimit);
    }
    let mut ids = HashSet::new();
    for asset in assets {
        BoardNodeId::new(asset.id.uuid())?;
        if asset.asset_id.is_nil() || asset.location_key.is_nil() || !ids.insert(asset.id.uuid()) {
            return Err(CatalogError::InvalidBoardOperation);
        }
    }
    Ok(())
}
pub fn mutations(
    tx: &Transaction<'_>,
    board: Uuid,
    assets: &[BoardAppendAsset],
) -> Result<Vec<BoardNodeMutation>, CatalogError> {
    // Includes collapsed/locked content so appending never covers an existing composition.
    let bottom: Option<f64> = tx.query_row("SELECT MAX(e.max_y) FROM board_spatial_entries e JOIN board_spatial_documents d USING(spatial_board_id) WHERE d.board_id=?1", [board], |r| r.get(0))?;
    let mut y = bottom.map_or(0.0, |edge| edge + 32.0);
    let mut x = 0.0;
    let mut row_height: f64 = 0.0;
    let mut result = Vec::with_capacity(assets.len());
    for asset in assets {
        let (width, height): (Option<u32>, Option<u32>) = tx.query_row(
            "SELECT a.width,a.height FROM assets a JOIN asset_locations l ON l.asset_id=a.id WHERE a.id=?1 AND l.location_id=?2 AND a.missing=0 AND l.file_action_missing=0",
            params![asset.asset_id, asset.location_key], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let aspect = match (width, height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => f64::from(w) / f64::from(h),
            _ => 4.0 / 3.0,
        };
        let w = (240.0 * aspect).clamp(80.0, 960.0);
        let h = w / aspect;
        if x > 0.0 && x + w > 1600.0 {
            x = 0.0;
            y += row_height + 24.0;
            row_height = 0.0;
        }
        result.push(BoardNodeMutation::AddAsset {
            id: asset.id,
            asset_id: asset.asset_id,
            location_key: asset.location_key,
            parent: None,
            transform: BoardTransform {
                rect: CanvasRect::new(x, y, w, h)?,
                rotation_degrees: 0.0,
                crop: None,
            },
        });
        x += w + 24.0;
        row_height = row_height.max(h);
    }
    Ok(result)
}
