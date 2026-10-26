//! Rotation and crop edits stored per asset.

use std::collections::HashSet;

use atlas_geometry_core::{GeometryEdit, NormalizedRect, PixelSize};
use rusqlite::{OptionalExtension, Transaction, params};
use uuid::Uuid;

use crate::{
    CatalogError, CatalogStore, storage::bool_as_integer, storage::database_boolean, storage::sqlite_integer,
};

impl CatalogStore {
    /// Rotates one asset and persists its new geometry revision.
    ///
    /// # Errors
    ///
    /// Returns an error when the asset or stored geometry is invalid, or persistence fails.
    pub fn rotate_asset(
        &mut self,
        asset_id: Uuid,
        clockwise: bool,
        updated_at: i64,
    ) -> Result<GeometryEdit, CatalogError> {
        let current = self.geometry_edit(asset_id)?.unwrap_or_default();
        let rotated = if clockwise {
            current.rotate_clockwise()
        } else {
            current.rotate_counterclockwise()
        };
        self.save_geometry_edit(asset_id, &rotated, updated_at)?;
        Ok(rotated)
    }

    /// Rotates a batch of assets in one transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for duplicate or missing assets, malformed geometry, or a failed `SQLite`
    /// transaction.
    pub fn rotate_assets(
        &mut self,
        asset_ids: &[Uuid],
        clockwise: bool,
        updated_at: i64,
    ) -> Result<Vec<(Uuid, GeometryEdit)>, CatalogError> {
        let mut unique_ids = HashSet::with_capacity(asset_ids.len());
        let mut edits = Vec::with_capacity(asset_ids.len());
        for asset_id in asset_ids {
            if !unique_ids.insert(*asset_id) {
                return Err(CatalogError::DuplicateAssetMutation(*asset_id));
            }
            if !self.asset_exists(*asset_id)? {
                return Err(CatalogError::AssetNotFound(*asset_id));
            }
            let current = self.geometry_edit(*asset_id)?.unwrap_or_default();
            let rotated = if clockwise {
                current.rotate_clockwise()
            } else {
                current.rotate_counterclockwise()
            };
            edits.push((*asset_id, rotated));
        }

        let transaction = self.connection.transaction()?;
        for (asset_id, edit) in &edits {
            save_geometry_edit_in_transaction(&transaction, *asset_id, edit, updated_at)?;
        }
        transaction.commit()?;
        Ok(edits)
    }

    /// Sets or clears a centered crop aspect ratio for an asset.
    ///
    /// # Errors
    ///
    /// Returns an error when the asset is missing usable dimensions, the aspect ratio is invalid,
    /// geometry cannot be represented, or persistence fails.
    pub fn set_asset_crop_aspect(
        &mut self,
        asset_id: Uuid,
        aspect_ratio: Option<f64>,
        updated_at: i64,
    ) -> Result<GeometryEdit, CatalogError> {
        let mut edit = self.geometry_edit(asset_id)?.unwrap_or_default();
        match aspect_ratio {
            Some(aspect_ratio) => {
                let (width, height) = self.asset_dimensions(asset_id)?;
                let source_size = PixelSize::new(width, height)
                    .map_err(|_| CatalogError::MissingAssetDimensions(asset_id))?;
                edit.set_centered_crop_for_aspect(source_size, aspect_ratio)?;
            }
            None => edit.set_crop(None)?,
        }
        self.save_geometry_edit(asset_id, &edit, updated_at)?;
        Ok(edit)
    }

    /// Sets crop and straighten geometry for an asset.
    ///
    /// # Errors
    ///
    /// Returns an error when the asset is missing usable dimensions, geometry is invalid, or
    /// persistence fails.
    pub fn set_asset_geometry(
        &mut self,
        asset_id: Uuid,
        crop: Option<NormalizedRect>,
        straighten_degrees: f64,
        updated_at: i64,
    ) -> Result<GeometryEdit, CatalogError> {
        let (width, height) = self.asset_dimensions(asset_id)?;
        let source_size =
            PixelSize::new(width, height).map_err(|_| CatalogError::MissingAssetDimensions(asset_id))?;
        let mut edit = self.geometry_edit(asset_id)?.unwrap_or_default();
        edit.set_crop_and_straighten(source_size, crop, straighten_degrees)?;
        self.save_geometry_edit(asset_id, &edit, updated_at)?;
        Ok(edit)
    }

    /// Persists a complete geometry edit and its asset revision atomically.
    ///
    /// # Errors
    ///
    /// Returns an error when the asset or edit is invalid, a revision exceeds `SQLite`'s range, or
    /// the transaction fails.
    pub fn save_geometry_edit(
        &mut self,
        asset_id: Uuid,
        edit: &GeometryEdit,
        updated_at: i64,
    ) -> Result<(), CatalogError> {
        let transaction = self.connection.transaction()?;
        save_geometry_edit_in_transaction(&transaction, asset_id, edit, updated_at)?;
        transaction.commit()?;
        Ok(())
    }

    /// Loads an asset's optional geometry edit.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails or the stored geometry row is malformed.
    pub fn geometry_edit(&self, asset_id: Uuid) -> Result<Option<GeometryEdit>, CatalogError> {
        let stored = self
            .connection
            .query_row(
                "SELECT quarter_turns, flip_horizontal, flip_vertical,
                        straighten_degrees, crop_x, crop_y, crop_width, crop_height, revision
                 FROM geometry_edits
                 WHERE asset_id = ?1",
                [asset_id],
                |row| {
                    Ok(StoredGeometry {
                        quarter_turns: row.get(0)?,
                        flip_horizontal: row.get(1)?,
                        flip_vertical: row.get(2)?,
                        straighten_degrees: row.get(3)?,
                        crop_x: row.get(4)?,
                        crop_y: row.get(5)?,
                        crop_width: row.get(6)?,
                        crop_height: row.get(7)?,
                        revision: row.get(8)?,
                    })
                },
            )
            .optional()?;

        stored.map(|row| row.into_geometry_edit(asset_id)).transpose()
    }
}

#[derive(Debug)]
struct StoredGeometry {
    quarter_turns: i64,
    flip_horizontal: i64,
    flip_vertical: i64,
    straighten_degrees: f64,
    crop_x: Option<f64>,
    crop_y: Option<f64>,
    crop_width: Option<f64>,
    crop_height: Option<f64>,
    revision: i64,
}

impl StoredGeometry {
    fn into_geometry_edit(self, asset_id: Uuid) -> Result<GeometryEdit, CatalogError> {
        let quarter_turns =
            u8::try_from(self.quarter_turns).map_err(|_| CatalogError::MalformedGeometry(asset_id))?;
        let revision = u64::try_from(self.revision).map_err(|_| CatalogError::MalformedGeometry(asset_id))?;
        let crop = match (self.crop_x, self.crop_y, self.crop_width, self.crop_height) {
            (None, None, None, None) => None,
            (Some(x), Some(y), Some(width), Some(height)) => Some(
                NormalizedRect::new(x, y, width, height)
                    .map_err(|_| CatalogError::MalformedGeometry(asset_id))?,
            ),
            _ => return Err(CatalogError::MalformedGeometry(asset_id)),
        };
        let edit = GeometryEdit {
            quarter_turns,
            flip_horizontal: database_boolean(self.flip_horizontal, asset_id)?,
            flip_vertical: database_boolean(self.flip_vertical, asset_id)?,
            straighten_degrees: self.straighten_degrees,
            crop,
            revision,
        };
        edit.validate()
            .map_err(|_| CatalogError::MalformedGeometry(asset_id))?;
        Ok(edit)
    }
}

fn save_geometry_edit_in_transaction(
    transaction: &Transaction<'_>,
    asset_id: Uuid,
    edit: &GeometryEdit,
    updated_at: i64,
) -> Result<(), CatalogError> {
    edit.validate()?;
    let revision = sqlite_integer(edit.revision, "geometry revision")?;
    let (crop_x, crop_y, crop_width, crop_height) = edit.crop.map_or((None, None, None, None), |crop| {
        (Some(crop.x), Some(crop.y), Some(crop.width), Some(crop.height))
    });

    let updated = transaction.execute(
        "UPDATE assets
         SET geometry_revision = ?1, updated_at = ?2
         WHERE id = ?3",
        params![revision, updated_at, asset_id],
    )?;
    if updated == 0 {
        return Err(CatalogError::AssetNotFound(asset_id));
    }

    transaction.execute(
        "INSERT INTO geometry_edits (
           asset_id, quarter_turns, flip_horizontal, flip_vertical,
           straighten_degrees, crop_x, crop_y, crop_width, crop_height,
           revision, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(asset_id) DO UPDATE SET
           quarter_turns = excluded.quarter_turns,
           flip_horizontal = excluded.flip_horizontal,
           flip_vertical = excluded.flip_vertical,
           straighten_degrees = excluded.straighten_degrees,
           crop_x = excluded.crop_x,
           crop_y = excluded.crop_y,
           crop_width = excluded.crop_width,
           crop_height = excluded.crop_height,
           revision = excluded.revision,
           updated_at = excluded.updated_at",
        params![
            asset_id,
            i64::from(edit.quarter_turns),
            bool_as_integer(edit.flip_horizontal),
            bool_as_integer(edit.flip_vertical),
            edit.straighten_degrees,
            crop_x,
            crop_y,
            crop_width,
            crop_height,
            revision,
            updated_at
        ],
    )?;
    Ok(())
}
