//! Named documents extend the existing boards. Private source evidence stays in `SQLite`.
use super::{CanvasRect, CatalogError, CatalogStore, params};
use rusqlite::{OptionalExtension, Row, Transaction};
use uuid::Uuid;

const MAX_DOCUMENT_PAGE: usize = 100;
const MAX_NODE_PAGE: usize = 256;

/// Occurrence identity, distinct from the media resource and catalogue location.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "Uuid", into = "Uuid")]
pub struct BoardNodeId(Uuid);
impl TryFrom<Uuid> for BoardNodeId {
    type Error = CatalogError;
    fn try_from(value: Uuid) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}
impl From<BoardNodeId> for Uuid {
    fn from(value: BoardNodeId) -> Self {
        value.uuid()
    }
}
impl BoardNodeId {
    /// Builds a non-nil occurrence capability.
    /// # Errors
    /// Rejects a nil identifier.
    pub const fn new(id: Uuid) -> Result<Self, CatalogError> {
        if id.is_nil() {
            return Err(CatalogError::InvalidBoardDocument);
        }
        Ok(Self(id))
    }
    #[must_use]
    pub const fn uuid(self) -> Uuid {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BoardCamera {
    pub x: f64,
    pub y: f64,
    pub log2_zoom: f64,
}
impl BoardCamera {
    /// Validates a durable camera bookmark; runtime camera ownership remains native.
    /// # Errors
    /// Rejects non-finite or unsupported coordinates/scale.
    pub fn new(x: f64, y: f64, log2_zoom: f64) -> Result<Self, CatalogError> {
        if ![x, y, log2_zoom].into_iter().all(f64::is_finite)
            || x.abs() > 1_000_000_000.0
            || y.abs() > 1_000_000_000.0
            || !(-32.0..=32.0).contains(&log2_zoom)
        {
            return Err(CatalogError::InvalidBoardDocument);
        }
        Ok(Self { x, y, log2_zoom })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct BoardDocument {
    pub id: Uuid,
    pub name: String,
    pub revision: u64,
    pub camera: BoardCamera,
    pub deleted_at_ms: Option<i64>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}
pub struct BoardDocumentsPage {
    pub documents: Vec<BoardDocument>,
    pub next_after_id: Option<Uuid>,
}
/// Path-free node projection. No private relink evidence implements serialization.
#[derive(Clone, Debug, PartialEq)]
pub struct BoardAssetNode {
    pub id: BoardNodeId,
    pub board_id: Uuid,
    pub asset_id: Option<Uuid>,
    pub location_key: Option<Uuid>,
    pub rect: CanvasRect,
    pub rotation_degrees: f64,
    pub file_name: Option<String>,
    pub missing: bool,
}
pub struct BoardAssetNodesPage {
    pub nodes: Vec<BoardAssetNode>,
    pub next_after_id: Option<BoardNodeId>,
}
pub const DOCUMENT_COLUMNS: &str =
    "id, name, revision, camera_x, camera_y, camera_log2_zoom, deleted_at, created_at, updated_at";
fn read_revision(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value = row.get::<_, i64>(index)?;
    u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
}
fn stored_error(index: usize, error: CatalogError) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Real, Box::new(error))
}
pub fn document(row: &Row<'_>) -> rusqlite::Result<BoardDocument> {
    Ok(BoardDocument {
        id: row.get(0)?,
        name: row.get(1)?,
        revision: read_revision(row, 2)?,
        camera: BoardCamera::new(row.get(3)?, row.get(4)?, row.get(5)?)
            .map_err(|error| stored_error(3, error))?,
        deleted_at_ms: row.get(6)?,
        created_at_ms: row.get(7)?,
        updated_at_ms: row.get(8)?,
    })
}
pub fn name(value: &str) -> Result<&str, CatalogError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 200 || value.chars().any(char::is_control) {
        return Err(CatalogError::InvalidBoardDocument);
    }
    Ok(value)
}
pub const fn time(value: i64) -> Result<(), CatalogError> {
    if value < 0 {
        return Err(CatalogError::InvalidBoardDocument);
    }
    Ok(())
}
pub fn check_revision(
    tx: &Transaction<'_>,
    id: Uuid,
    expected: u64,
    allow_deleted: bool,
) -> Result<(), CatalogError> {
    let state = tx
        .query_row(
            "SELECT revision, deleted_at FROM boards WHERE id = ?1 AND document_kind = 'moodboard'",
            [id],
            |row| Ok((read_revision(row, 0)?, row.get::<_, Option<i64>>(1)?)),
        )
        .optional()?
        .ok_or(CatalogError::BoardDocumentNotFound(id))?;
    if state.0 != expected {
        return Err(CatalogError::BoardRevisionConflict);
    }
    if !allow_deleted && state.1.is_some() {
        return Err(CatalogError::BoardDocumentNotFound(id));
    }
    Ok(())
}
pub fn increment_revision(tx: &Transaction<'_>, id: Uuid, now: i64) -> Result<(), CatalogError> {
    let changed = tx.execute("UPDATE boards SET revision = revision + 1, updated_at = MAX(updated_at, ?2) WHERE id = ?1 AND revision < 9223372036854775807", params![id, now])?;
    if changed != 1 {
        return Err(CatalogError::InvalidBoardDocument);
    }
    Ok(())
}
impl CatalogStore {
    /// Creates a root-independent named document using a caller-owned stable identity.
    /// # Errors
    /// Rejects malformed input or a duplicate document identity.
    #[cfg(test)]
    pub fn create_board_document(
        &mut self,
        id: Uuid,
        title: &str,
        now: i64,
    ) -> Result<BoardDocument, CatalogError> {
        self.apply_board_operation(
            id,
            0,
            Uuid::new_v4(),
            &super::BoardCommand::CreateDocument { name: title.into() },
            now,
        )?;
        self.board_document(id)
    }
    /// Reads one document, including its recoverable deleted state.
    /// # Errors
    /// Missing document or malformed database row.
    pub fn board_document(&self, id: Uuid) -> Result<BoardDocument, CatalogError> {
        self.connection
            .query_row(
                &format!(
                    "SELECT {DOCUMENT_COLUMNS} FROM boards WHERE id = ?1 AND document_kind = 'moodboard'"
                ),
                [id],
                document,
            )
            .optional()?
            .ok_or(CatalogError::BoardDocumentNotFound(id))
    }
    /// Pages document identities in stable key order, independently of current library selection.
    /// # Errors
    /// Rejects unsafe page limits and database failures.
    pub fn board_documents(
        &self,
        after: Option<Uuid>,
        limit: usize,
        include_deleted: bool,
    ) -> Result<BoardDocumentsPage, CatalogError> {
        if !(1..=MAX_DOCUMENT_PAGE).contains(&limit) {
            return Err(CatalogError::InvalidBoardDocument);
        }
        let mut stmt = self.connection.prepare(&format!("SELECT {DOCUMENT_COLUMNS} FROM boards WHERE document_kind = 'moodboard' AND (?1 OR deleted_at IS NULL) AND (?2 IS NULL OR id > ?2) ORDER BY id LIMIT ?3"))?;
        let mut documents = stmt
            .query_map(
                params![
                    include_deleted,
                    after,
                    i64::try_from(limit + 1).map_err(|_| CatalogError::InvalidBoardDocument)?
                ],
                document,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let has_more = documents.len() > limit;
        documents.truncate(limit);
        let next_after_id = if has_more {
            documents.last().map(|row| row.id)
        } else {
            None
        };
        Ok(BoardDocumentsPage {
            documents,
            next_after_id,
        })
    }
    /// Renames a document without modifying an original or any node.
    /// # Errors
    /// Invalid name, stale revision, deleted document or database failure.
    #[cfg(test)]
    pub fn rename_board_document(
        &mut self,
        id: Uuid,
        expected: u64,
        title: &str,
        now: i64,
    ) -> Result<BoardDocument, CatalogError> {
        self.apply_board_operation(
            id,
            expected,
            Uuid::new_v4(),
            &super::BoardCommand::Rename { name: title.into() },
            now,
        )?;
        self.board_document(id)
    }
    /// Soft-deletes or restores a document. Its nodes, references and camera remain intact.
    /// # Errors
    /// Invalid timestamp, stale revision or missing document.
    #[cfg(test)]
    pub fn set_board_document_deleted(
        &mut self,
        id: Uuid,
        expected: u64,
        deleted: bool,
        now: i64,
    ) -> Result<BoardDocument, CatalogError> {
        self.apply_board_operation(
            id,
            expected,
            Uuid::new_v4(),
            &super::BoardCommand::SetDeleted { deleted },
            now,
        )?;
        self.board_document(id)
    }
    /// Saves a native camera bookmark at a semantic boundary, never per pointer frame.
    /// # Errors
    /// Invalid camera, stale revision or unavailable document.
    #[cfg(test)]
    pub fn save_board_camera(
        &mut self,
        id: Uuid,
        expected: u64,
        camera: BoardCamera,
        now: i64,
    ) -> Result<BoardDocument, CatalogError> {
        self.apply_board_operation(
            id,
            expected,
            Uuid::new_v4(),
            &super::BoardCommand::SaveCamera { camera },
            now,
        )?;
        self.board_document(id)
    }
    /// Adds one independent occurrence of a validated catalogue resource.
    /// # Errors
    /// Rejects foreign source capabilities, unsafe rectangles, stale revisions and duplicate node IDs.
    #[cfg(test)]
    pub fn add_board_asset_node(
        &mut self,
        board_id: Uuid,
        expected: u64,
        node_id: BoardNodeId,
        source: (Uuid, Uuid),
        rect: CanvasRect,
        now: i64,
    ) -> Result<BoardDocument, CatalogError> {
        self.apply_board_operation(
            board_id,
            expected,
            Uuid::new_v4(),
            &super::BoardCommand::EditNodes {
                mutations: vec![super::BoardNodeMutation::AddAsset {
                    id: node_id,
                    asset_id: source.0,
                    location_key: source.1,
                    parent: None,
                    transform: super::BoardTransform {
                        rect,
                        rotation_degrees: 0.0,
                        crop: None,
                    },
                }],
            },
            now,
        )?;
        self.board_document(board_id)
    }
    /// Reads bounded path-free occurrences, retaining missing source references and geometry.
    /// # Errors
    /// Invalid page limits, unavailable document or malformed stored rows.
    pub fn board_asset_nodes(
        &self,
        board_id: Uuid,
        after: Option<BoardNodeId>,
        limit: usize,
    ) -> Result<BoardAssetNodesPage, CatalogError> {
        if !(1..=MAX_NODE_PAGE).contains(&limit) {
            return Err(CatalogError::InvalidBoardDocument);
        }
        self.board_document(board_id)?;
        let mut stmt = self.connection.prepare("SELECT n.id, n.asset_id, n.location_id, n.x, n.y, n.width, n.height, n.rotation_degrees, s.relative_path_display, (n.asset_id IS NULL OR n.location_id IS NULL OR COALESCE(a.missing, 1) OR COALESCE(l.file_action_missing, 1) OR COALESCE(l.path_key_verified, 0) = 0 OR l.asset_id <> n.asset_id OR COALESCE(r.path_key_verified, 0) = 0) FROM board_nodes n LEFT JOIN board_node_sources s ON s.node_id = n.id LEFT JOIN assets a ON a.id = n.asset_id LEFT JOIN asset_locations l ON l.location_id = n.location_id LEFT JOIN roots r ON r.id = l.root_id WHERE n.board_id = ?1 AND n.present = 1 AND n.node_kind = 'asset' AND (?2 IS NULL OR n.id > ?2) ORDER BY n.id LIMIT ?3")?;
        let mut nodes = stmt
            .query_map(
                params![
                    board_id,
                    after.map(BoardNodeId::uuid),
                    i64::try_from(limit + 1).map_err(|_| CatalogError::InvalidBoardDocument)?
                ],
                |row| {
                    let relative: Option<String> = row.get(8)?;
                    let rotation_degrees: f64 = row.get(7)?;
                    if !rotation_degrees.is_finite() {
                        return Err(stored_error(7, CatalogError::InvalidBoardDocument));
                    }
                    Ok(BoardAssetNode {
                        id: BoardNodeId::new(row.get(0)?).map_err(|error| stored_error(0, error))?,
                        board_id,
                        asset_id: row.get(1)?,
                        location_key: row.get(2)?,
                        rect: CanvasRect::new(row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?)
                            .map_err(|error| stored_error(3, error))?,
                        rotation_degrees,
                        file_name: relative.and_then(|value| {
                            std::path::Path::new(&value)
                                .file_name()
                                .map(|leaf| leaf.to_string_lossy().into_owned())
                        }),
                        missing: row.get(9)?,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let has_more = nodes.len() > limit;
        nodes.truncate(limit);
        let next_after_id = if has_more {
            nodes.last().map(|row| row.id)
        } else {
            None
        };
        Ok(BoardAssetNodesPage { nodes, next_after_id })
    }
}

#[cfg(test)]
#[path = "board-documents-tests.rs"]
mod tests;
