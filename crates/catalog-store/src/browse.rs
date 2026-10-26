//! Browse pages, layouts, folders and locations over the catalogue.

use std::collections::BTreeMap;
use std::path::Path;

use atlas_geometry_core::NormalizedRect;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    CanvasRect, CatalogError, CatalogStore, SearchBrowseAssetRecord, storage::database_boolean,
    storage::sqlite_usize,
};

pub const MAX_BROWSE_LOCATION_KEYS: usize = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseAssetRecord {
    pub asset_id: Uuid,
    pub location_key: Uuid,
    pub root_id: Uuid,
    pub absolute_path: String,
    pub relative_path: String,
    pub file_name: String,
    pub media_type: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub rating: u8,
    pub favorite: bool,
    pub label: Option<String>,
    pub missing: bool,
    pub geometry_revision: u64,
    pub quarter_turns: u8,
    pub straighten_degrees: f64,
    pub crop: Option<NormalizedRect>,
    pub preview_cache_path: Option<String>,
    pub canvas_rect: Option<CanvasRect>,
}

/// Complete-result metadata for native layout; deliberately excludes paths, previews and pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct BrowseLayoutAsset {
    pub asset_id: Uuid,
    pub location_key: Uuid,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub quarter_turns: u8,
    pub crop_width: f64,
    pub crop_height: f64,
    pub canvas_rect: Option<CanvasRect>,
}

impl BrowseLayoutAsset {
    #[must_use]
    pub fn display_aspect(&self) -> f64 {
        let source = match (self.width, self.height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => f64::from(width) / f64::from(height),
            _ => 4.0 / 3.0,
        };
        let oriented = if self.quarter_turns % 2 == 1 {
            1.0 / source
        } else {
            source
        };
        oriented * self.crop_width.clamp(0.000_1, 1.0) / self.crop_height.clamp(0.000_1, 1.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowsePage {
    pub root_id: Uuid,
    pub offset: usize,
    pub total: usize,
    pub assets: Vec<BrowseAssetRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseClassificationFilter {
    pub minimum_rating: Option<u8>,
    pub favorite_only: bool,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BrowseSortField {
    #[default]
    Name,
    Modified,
    Captured,
    Size,
    Rating,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BrowseSortDirection {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseSort {
    pub field: BrowseSortField,
    pub direction: BrowseSortDirection,
}

pub const fn browse_order_sql(sort: BrowseSort) -> &'static str {
    match (sort.field, sort.direction) {
        (BrowseSortField::Name, BrowseSortDirection::Asc) => {
            "locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Name, BrowseSortDirection::Desc) => {
            "locations.relative_path COLLATE NOCASE DESC, assets.id DESC"
        }
        (BrowseSortField::Modified, BrowseSortDirection::Asc) => {
            "locations.modified_at_seconds ASC, locations.modified_at_nanoseconds ASC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Modified, BrowseSortDirection::Desc) => {
            "locations.modified_at_seconds DESC, locations.modified_at_nanoseconds DESC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Captured, BrowseSortDirection::Asc) => {
            "assets.captured_at IS NULL ASC, assets.captured_at ASC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Captured, BrowseSortDirection::Desc) => {
            "assets.captured_at IS NULL ASC, assets.captured_at DESC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Size, BrowseSortDirection::Asc) => {
            "locations.byte_size ASC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Size, BrowseSortDirection::Desc) => {
            "locations.byte_size DESC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Rating, BrowseSortDirection::Asc) => {
            "assets.rating ASC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Rating, BrowseSortDirection::Desc) => {
            "assets.rating DESC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
    }
}

const MAX_BROWSE_FOLDER_DEPTH: usize = 6;
const MAX_BROWSE_FOLDERS: usize = 256;
const MAX_BROWSE_FOLDER_PREFIX_CHARS: usize = 240;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseFolder {
    pub prefix: String,
    pub name: String,
    pub depth: u8,
    pub asset_count: usize,
}

fn normalize_browse_folder_prefix(value: &str) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in value.replace('\\', "/").split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains("..") {
            return None;
        }
        parts.push(part.to_owned());
    }
    if parts.is_empty() || parts.len() > MAX_BROWSE_FOLDER_DEPTH {
        return None;
    }
    let prefix = parts.join("/");
    if prefix.chars().count() > MAX_BROWSE_FOLDER_PREFIX_CHARS {
        return None;
    }
    Some(prefix)
}

fn browse_folder_like_pattern(prefix: &str) -> String {
    format!(
        "{}/{}",
        prefix
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_"),
        "%"
    )
}

pub fn browse_folder_like_param(prefix: Option<&str>) -> Result<Option<String>, CatalogError> {
    match prefix {
        None | Some("") => Ok(None),
        Some(value) => {
            let normalized =
                normalize_browse_folder_prefix(value).ok_or(CatalogError::InvalidBrowseFolderPrefix)?;
            Ok(Some(browse_folder_like_pattern(&normalized)))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseLocationsPage {
    pub root_id: Uuid,
    pub total: usize,
    pub assets: Vec<SearchBrowseAssetRecord>,
}

impl CatalogStore {
    /// Loads one stable page of browse assets for a root.
    ///
    /// # Errors
    ///
    /// Returns an error when paging values cannot be represented, `SQLite` access fails, or a stored
    /// browse row is malformed.
    pub fn list_browse_assets(
        &self,
        root_id: Uuid,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        self.list_filtered_browse_assets(root_id, &BrowseClassificationFilter::default(), offset, limit)
    }

    /// Loads one stable, classification-filtered page of browse assets for a root.
    ///
    /// Filters combine with `AND`. Rating means a minimum from one to five, favourite is an
    /// opt-in constraint, and a label matches exactly. Pagination is applied after filtering so
    /// consumers can assign dense layout indices from the returned offset.
    ///
    /// # Errors
    ///
    /// Returns an error when the minimum rating is outside one to five, paging values cannot be
    /// represented, `SQLite` access fails, or a stored browse row is malformed.
    pub fn list_filtered_browse_assets(
        &self,
        root_id: Uuid,
        filter: &BrowseClassificationFilter,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        self.list_sorted_browse_assets(root_id, filter, BrowseSort::default(), None, offset, limit)
    }

    /// Loads one classification-filtered page using the caller-selected browse order.
    ///
    /// # Errors
    ///
    /// Returns an error when the minimum rating is invalid or a stored browse row is malformed.
    pub fn list_sorted_browse_assets(
        &self,
        root_id: Uuid,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        folder_prefix: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        self.list_scoped_browse_assets(root_id, None, filter, sort, folder_prefix, offset, limit)
    }

    /// Reads the complete ordered layout metadata in one `SQLite` statement. Uses the same scope and
    /// ordering as browse pages, without the correlated preview-cache lookup for each image.
    ///
    /// # Errors
    /// Returns an error for an invalid rating, malformed stored geometry or a `SQLite` failure.
    pub fn list_browse_layout(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
    ) -> Result<Vec<BrowseLayoutAsset>, CatalogError> {
        self.list_sorted_browse_layout(root_id, collection_id, filter, BrowseSort::default(), None)
    }

    /// Reads the complete ordered layout metadata using the caller-selected browse order.
    ///
    /// # Errors
    /// Returns an error for an invalid rating, malformed stored geometry or a `SQLite` failure.
    pub fn list_sorted_browse_layout(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        folder_prefix: Option<&str>,
    ) -> Result<Vec<BrowseLayoutAsset>, CatalogError> {
        if let Some(rating) = filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let folder_like = browse_folder_like_param(folder_prefix)?;
        let layout_sql = format!(
            "SELECT assets.id, locations.location_id, assets.width, assets.height,
                    COALESCE(geometry.quarter_turns, 0),
                    COALESCE(geometry.crop_width, 1.0), COALESCE(geometry.crop_height, 1.0),
                    node.x, node.y, node.width, node.height
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
             LEFT JOIN boards board ON board.root_id = locations.root_id AND board.is_default = 1
             LEFT JOIN board_legacy_locations legacy ON legacy.board_id = board.id
               AND legacy.location_id = locations.location_id
             LEFT JOIN board_nodes node ON node.id = legacy.node_id AND node.node_kind = 'asset'
             WHERE locations.root_id = ?1 AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')
             ORDER BY
               CASE WHEN ?5 IS NULL THEN 0 ELSE (
                 SELECT items.position FROM collection_items items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ) END,
               {}",
            browse_order_sql(sort)
        );
        let mut statement = self.connection.prepare_cached(&layout_sql)?;
        let rows = statement.query_map(
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
            ],
            |row| {
                let canvas_rect = row
                    .get::<_, Option<f64>>(7)?
                    .map(|x| {
                        Ok::<_, rusqlite::Error>(CanvasRect {
                            x,
                            y: row.get(8)?,
                            width: row.get(9)?,
                            height: row.get(10)?,
                        })
                    })
                    .transpose()?;
                Ok(BrowseLayoutAsset {
                    asset_id: row.get(0)?,
                    location_key: row.get(1)?,
                    width: row.get(2)?,
                    height: row.get(3)?,
                    quarter_turns: row.get(4)?,
                    crop_width: row.get(5)?,
                    crop_height: row.get(6)?,
                    canvas_rect,
                })
            },
        )?;
        let mut assets = Vec::new();
        for row in rows {
            let asset = row?;
            if let Some(rect) = asset.canvas_rect {
                CanvasRect::new(rect.x, rect.y, rect.width, rect.height)?;
            }
            assets.push(asset);
        }
        Ok(assets)
    }

    /// Lists distinct parent folders for the current root or collection, with recursive asset counts.
    ///
    /// # Errors
    ///
    /// Returns a `SQLite` error when the catalogue cannot be read.
    pub fn list_browse_folders(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
    ) -> Result<Vec<BrowseFolder>, CatalogError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT locations.relative_path
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             WHERE locations.root_id = ?1
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items items
                 WHERE items.collection_id = ?2 AND items.asset_id = assets.id
               ))",
        )?;
        let rows = statement.query_map(params![root_id, collection_id], |row| row.get::<_, String>(0))?;
        let mut counts = BTreeMap::<String, usize>::new();
        for row in rows {
            let relative_path = row?;
            let normalized = relative_path.replace('\\', "/");
            let mut parts = normalized
                .split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .collect::<Vec<_>>();
            if parts.len() <= 1 {
                continue;
            }
            parts.pop();
            let depth_limit = parts.len().min(MAX_BROWSE_FOLDER_DEPTH);
            for end in 1..=depth_limit {
                let prefix = parts[..end].join("/");
                *counts.entry(prefix).or_insert(0) += 1;
            }
        }
        Ok(counts
            .into_iter()
            .take(MAX_BROWSE_FOLDERS)
            .map(|(prefix, asset_count)| {
                let name = prefix
                    .rsplit_once('/')
                    .map_or(prefix.as_str(), |(_, leaf)| leaf)
                    .to_owned();
                let depth = u8::try_from(prefix.split('/').count().saturating_sub(1)).unwrap_or(0);
                BrowseFolder {
                    prefix,
                    name,
                    depth,
                    asset_count,
                }
            })
            .collect())
    }

    pub(crate) fn list_scoped_browse_assets(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        folder_prefix: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        if let Some(rating) = filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let folder_like = browse_folder_like_param(folder_prefix)?;
        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*)
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             WHERE locations.root_id = ?1
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')",
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
            ],
            |row| row.get::<_, i64>(0),
        )?;
        let total = usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "browse total",
        })?;
        let query_limit = sqlite_usize(limit.max(1), "browse limit")?;
        let query_offset = sqlite_usize(offset, "browse offset")?;
        let browse_sql = format!(
            "SELECT
               assets.id,
               locations.root_id,
               COALESCE(roots.path_display, roots.path),
               locations.relative_path,
               assets.media_type,
               assets.width,
               assets.height,
               assets.rating,
               assets.favorite,
               assets.label,
               assets.missing,
               assets.geometry_revision,
               COALESCE(geometry.quarter_turns, 0),
               COALESCE(geometry.straighten_degrees, 0),
               geometry.crop_x,
               geometry.crop_y,
               geometry.crop_width,
               geometry.crop_height,
               (
                 SELECT cache.relative_path
                 FROM cache_entries cache
                 WHERE cache.asset_id = assets.id
                   AND cache.representation = 'preview'
                   AND cache.geometry_revision = assets.geometry_revision
                   AND cache.source_location_id = locations.location_id
                   AND cache.source_file_id_key IS locations.file_id_key
                   AND cache.source_byte_size = locations.byte_size
                   AND cache.source_modified_at = locations.modified_at
                   AND instr(cache.relative_path, '/decoder-2/') > 0
                 ORDER BY ABS(cache.lod - 160), cache.created_at DESC
                 LIMIT 1
               ) AS preview_cache_path,
               locations.location_id,
               canvas_node.x,
               canvas_node.y,
               canvas_node.width,
               canvas_node.height
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             JOIN roots ON roots.id = locations.root_id
             LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
             LEFT JOIN boards canvas_board
               ON canvas_board.root_id = locations.root_id AND canvas_board.is_default = 1
             LEFT JOIN board_legacy_locations legacy
               ON legacy.board_id = canvas_board.id AND legacy.location_id = locations.location_id
             LEFT JOIN board_nodes canvas_node
               ON canvas_node.id = legacy.node_id AND canvas_node.node_kind = 'asset'
             WHERE locations.root_id = ?1
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')
             ORDER BY
               CASE WHEN ?5 IS NULL THEN 0 ELSE (
                 SELECT items.position FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ) END,
               {}
             LIMIT ?7 OFFSET ?8",
            browse_order_sql(sort)
        );
        let mut statement = self.connection.prepare_cached(&browse_sql)?;
        let rows = statement.query_map(
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
                query_limit,
                query_offset
            ],
            |row| stored_browse_asset_from_row(row, 0),
        )?;
        let mut assets = Vec::new();
        for row in rows {
            assets.push(row?.try_into_browse_asset()?);
        }
        Ok(BrowsePage {
            root_id,
            offset,
            total,
            assets,
        })
    }

    /// Loads the current browse rows and absolute layout positions for opaque location capabilities.
    ///
    /// The query remains root-scoped and bounded to the maximum rename batch size. It ranks the
    /// root once, then joins the requested capabilities through a temporary table so `SQLite` never
    /// receives one query per location.
    ///
    /// # Errors
    ///
    /// Returns an error when more than 10,000 capabilities are requested, `SQLite` access fails, or
    /// a stored browse row is malformed.
    pub fn list_browse_locations(
        &self,
        root_id: Uuid,
        location_keys: &[Uuid],
    ) -> Result<BrowseLocationsPage, CatalogError> {
        if location_keys.len() > MAX_BROWSE_LOCATION_KEYS {
            return Err(CatalogError::BrowseLocationLimitExceeded);
        }

        self.connection.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS requested_browse_locations (
               location_id BLOB PRIMARY KEY CHECK(length(location_id) = 16)
             ) WITHOUT ROWID;
             DELETE FROM requested_browse_locations;",
        )?;
        {
            let mut insert = self.connection.prepare_cached(
                "INSERT INTO requested_browse_locations(location_id) VALUES (?1)
                 ON CONFLICT(location_id) DO NOTHING",
            )?;
            for location_key in location_keys {
                insert.execute([location_key])?;
            }
        }

        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM asset_locations WHERE root_id = ?1 AND path_key_verified = 1",
            [root_id],
            |row| row.get::<_, i64>(0),
        )?;
        let total = usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "browse total",
        })?;
        let mut statement = self.connection.prepare_cached(
            "WITH ranked AS (
               SELECT
                 assets.id AS asset_id,
                 locations.root_id AS root_id,
                 COALESCE(roots.path_display, roots.path) AS root_path,
                 locations.relative_path AS relative_path,
                 assets.media_type AS media_type,
                 assets.width AS width,
                 assets.height AS height,
                 assets.rating AS rating,
                 assets.favorite AS favorite,
                 assets.label AS label,
                 (assets.missing OR locations.file_action_missing) AS missing,
                 assets.geometry_revision AS geometry_revision,
                 COALESCE(geometry.quarter_turns, 0) AS quarter_turns,
                 COALESCE(geometry.straighten_degrees, 0) AS straighten_degrees,
                 geometry.crop_x AS crop_x,
                 geometry.crop_y AS crop_y,
                 geometry.crop_width AS crop_width,
                 geometry.crop_height AS crop_height,
                 (
                   SELECT cache.relative_path
                   FROM cache_entries cache
                   WHERE cache.asset_id = assets.id
                     AND cache.representation = 'preview'
                     AND cache.geometry_revision = assets.geometry_revision
                     AND cache.source_location_id = locations.location_id
                     AND cache.source_file_id_key IS locations.file_id_key
                     AND cache.source_byte_size = locations.byte_size
                     AND cache.source_modified_at = locations.modified_at
                     AND instr(cache.relative_path, '/decoder-2/') > 0
                   ORDER BY ABS(cache.lod - 160), cache.created_at DESC
                   LIMIT 1
                 ) AS preview_cache_path,
                 locations.location_id AS location_id,
                 canvas_node.x AS canvas_x,
                 canvas_node.y AS canvas_y,
                 canvas_node.width AS canvas_width,
                 canvas_node.height AS canvas_height,
                 ROW_NUMBER() OVER (
                   ORDER BY locations.relative_path COLLATE NOCASE, assets.id
                 ) - 1 AS layout_index
               FROM asset_locations locations
               JOIN assets ON assets.id = locations.asset_id
               JOIN roots ON roots.id = locations.root_id
               LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
               LEFT JOIN boards canvas_board
                 ON canvas_board.root_id = locations.root_id AND canvas_board.is_default = 1
               LEFT JOIN board_legacy_locations legacy
                 ON legacy.board_id = canvas_board.id AND legacy.location_id = locations.location_id
               LEFT JOIN board_nodes canvas_node
                 ON canvas_node.id = legacy.node_id AND canvas_node.node_kind = 'asset'
               WHERE locations.root_id = ?1 AND locations.path_key_verified = 1
             )
             SELECT ranked.*
             FROM ranked
             JOIN requested_browse_locations requested
               ON requested.location_id = ranked.location_id
             ORDER BY ranked.layout_index",
        )?;
        let rows = statement.query_map([root_id], |row| {
            let stored = stored_browse_asset_from_row(row, 0)?;
            let layout_index = row.get::<_, i64>(24)?;
            Ok((stored, layout_index))
        })?;
        let mut assets = Vec::new();
        for row in rows {
            let (stored, layout_index) = row?;
            assets.push(SearchBrowseAssetRecord {
                layout_index: usize::try_from(layout_index).map_err(|_| CatalogError::IntegerOverflow {
                    field: "browse layout index",
                })?,
                asset: stored.try_into_browse_asset()?,
            });
        }
        Ok(BrowseLocationsPage {
            root_id,
            total,
            assets,
        })
    }

    pub(crate) fn scoped_browse_count(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
        folder_like: Option<&str>,
    ) -> Result<usize, CatalogError> {
        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*)
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             WHERE locations.root_id = ?1
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')",
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
            ],
            |row| row.get::<_, i64>(0),
        )?;
        usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "search context total",
        })
    }
}

#[derive(Debug)]
pub struct StoredBrowseAsset {
    asset_id: Uuid,
    location_key: Uuid,
    root_id: Uuid,
    root_path: String,
    relative_path: String,
    media_type: String,
    width: Option<i64>,
    height: Option<i64>,
    rating: i64,
    favorite: i64,
    label: Option<String>,
    missing: i64,
    geometry_revision: i64,
    quarter_turns: i64,
    straighten_degrees: f64,
    crop_x: Option<f64>,
    crop_y: Option<f64>,
    crop_width: Option<f64>,
    crop_height: Option<f64>,
    preview_cache_path: Option<String>,
    canvas_x: Option<f64>,
    canvas_y: Option<f64>,
    canvas_width: Option<f64>,
    canvas_height: Option<f64>,
}

pub fn stored_browse_asset_from_row(
    row: &rusqlite::Row<'_>,
    start: usize,
) -> rusqlite::Result<StoredBrowseAsset> {
    Ok(StoredBrowseAsset {
        asset_id: row.get(start)?,
        root_id: row.get(start + 1)?,
        root_path: row.get(start + 2)?,
        relative_path: row.get(start + 3)?,
        media_type: row.get(start + 4)?,
        width: row.get(start + 5)?,
        height: row.get(start + 6)?,
        rating: row.get(start + 7)?,
        favorite: row.get(start + 8)?,
        label: row.get(start + 9)?,
        missing: row.get(start + 10)?,
        geometry_revision: row.get(start + 11)?,
        quarter_turns: row.get(start + 12)?,
        straighten_degrees: row.get(start + 13)?,
        crop_x: row.get(start + 14)?,
        crop_y: row.get(start + 15)?,
        crop_width: row.get(start + 16)?,
        crop_height: row.get(start + 17)?,
        preview_cache_path: row.get(start + 18)?,
        location_key: row.get(start + 19)?,
        canvas_x: row.get(start + 20)?,
        canvas_y: row.get(start + 21)?,
        canvas_width: row.get(start + 22)?,
        canvas_height: row.get(start + 23)?,
    })
}

impl StoredBrowseAsset {
    pub(crate) fn try_into_browse_asset(self) -> Result<BrowseAssetRecord, CatalogError> {
        let width = self
            .width
            .map(|value| {
                u32::try_from(value).map_err(|_| CatalogError::IntegerOverflow { field: "asset width" })
            })
            .transpose()?;
        let height = self
            .height
            .map(|value| {
                u32::try_from(value).map_err(|_| CatalogError::IntegerOverflow {
                    field: "asset height",
                })
            })
            .transpose()?;
        let rating = u8::try_from(self.rating).map_err(|_| CatalogError::InvalidRating(u8::MAX))?;
        if rating > 5 {
            return Err(CatalogError::InvalidRating(rating));
        }
        let geometry_revision =
            u64::try_from(self.geometry_revision).map_err(|_| CatalogError::IntegerOverflow {
                field: "stored geometry revision",
            })?;
        let quarter_turns =
            u8::try_from(self.quarter_turns).map_err(|_| CatalogError::MalformedGeometry(self.asset_id))?;
        if quarter_turns > 3 {
            return Err(CatalogError::MalformedGeometry(self.asset_id));
        }
        let crop = match (self.crop_x, self.crop_y, self.crop_width, self.crop_height) {
            (None, None, None, None) => None,
            (Some(x), Some(y), Some(width), Some(height)) => Some(
                NormalizedRect::new(x, y, width, height)
                    .map_err(|_| CatalogError::MalformedGeometry(self.asset_id))?,
            ),
            _ => return Err(CatalogError::MalformedGeometry(self.asset_id)),
        };
        let canvas_rect = match (
            self.canvas_x,
            self.canvas_y,
            self.canvas_width,
            self.canvas_height,
        ) {
            (None, None, None, None) => None,
            (Some(x), Some(y), Some(width), Some(height)) => Some(CanvasRect::new(x, y, width, height)?),
            _ => return Err(CatalogError::InvalidCanvasRect),
        };
        let file_name = Path::new(&self.relative_path)
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let absolute_path = Path::new(&self.root_path)
            .join(Path::new(&self.relative_path))
            .to_string_lossy()
            .into_owned();
        Ok(BrowseAssetRecord {
            asset_id: self.asset_id,
            location_key: self.location_key,
            root_id: self.root_id,
            absolute_path,
            relative_path: self.relative_path,
            file_name,
            media_type: self.media_type,
            width,
            height,
            rating,
            favorite: database_boolean(self.favorite, self.asset_id)?,
            label: self.label,
            missing: database_boolean(self.missing, self.asset_id)?,
            geometry_revision,
            quarter_turns,
            straighten_degrees: self.straighten_degrees,
            crop,
            preview_cache_path: self.preview_cache_path,
            canvas_rect,
        })
    }
}
