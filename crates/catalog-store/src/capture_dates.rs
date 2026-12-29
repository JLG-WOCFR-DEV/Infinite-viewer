//! Capture dates read by a scan, from its batches to the catalogue.
//!
//! Which asset a scanned path belongs to is only known when the scan completes, so the dates wait in between. They
//! wait in a temporary table of the owning connection rather than in `scan_observations`: a new column there would
//! raise the schema version, and the read-only viewer refuses any catalogue that is not at its own version.
//! Losing the table is harmless. Dates that never arrive leave the catalogue as it was, and the next scan reads
//! them again.

use atlas_library_scanner::ScannedAsset;
use rusqlite::{Transaction, params};
use uuid::Uuid;

use crate::CatalogError;

/// Prepares the table and forgets the dates of scans that ended without completing.
pub fn begin_in_transaction(transaction: &Transaction<'_>) -> Result<(), CatalogError> {
    create_table_in_transaction(transaction)?;
    transaction.execute(
        "DELETE FROM temp.pending_capture_dates
         WHERE scan_id NOT IN (SELECT scan_id FROM active_root_scans)",
        [],
    )?;
    Ok(())
}

/// Keeps the dates of one batch. A photo without a date leaves no row.
pub fn stage_in_transaction(
    transaction: &Transaction<'_>,
    scan_id: Uuid,
    assets: &[ScannedAsset],
) -> Result<(), CatalogError> {
    create_table_in_transaction(transaction)?;
    let mut stage = transaction.prepare_cached(
        "INSERT OR REPLACE INTO temp.pending_capture_dates (scan_id, relative_path_key, captured_at)
         VALUES (?1, ?2, ?3)",
    )?;
    for asset in assets {
        if let Some(captured_at_ms) = asset.captured_at_ms {
            stage.execute(params![
                scan_id,
                asset.relative_path_key.as_blob(),
                captured_at_ms
            ])?;
        }
    }
    Ok(())
}

/// Writes the dates of a scan to its assets, once their locations are reconciled.
pub fn publish_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
    now_ms: i64,
) -> Result<(), CatalogError> {
    create_table_in_transaction(transaction)?;
    // CROSS JOIN keeps the dates on the outside, so each one is an index lookup in the locations.
    transaction.execute(
        "UPDATE assets SET captured_at = dated.captured_at, updated_at = ?3
         FROM (
           SELECT locations.asset_id, pending.captured_at
           FROM temp.pending_capture_dates pending
           CROSS JOIN asset_locations locations
             ON locations.root_id = ?1 AND locations.relative_path_key = pending.relative_path_key
           WHERE pending.scan_id = ?2
         ) AS dated
         WHERE assets.id = dated.asset_id AND assets.captured_at IS NOT dated.captured_at",
        params![root_id, scan_id, now_ms],
    )?;
    transaction.execute(
        "DELETE FROM temp.pending_capture_dates WHERE scan_id = ?1",
        [scan_id],
    )?;
    Ok(())
}

fn create_table_in_transaction(transaction: &Transaction<'_>) -> Result<(), CatalogError> {
    transaction.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS pending_capture_dates (
           scan_id BLOB NOT NULL,
           relative_path_key BLOB NOT NULL,
           captured_at INTEGER NOT NULL,
           PRIMARY KEY(scan_id, relative_path_key)
         ) WITHOUT ROWID;",
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "capture_dates_tests.rs"]
mod tests;
