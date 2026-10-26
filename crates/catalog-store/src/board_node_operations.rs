//! Bounded composition mutations. Parent links organize world-space rectangles;
//! a native group gesture supplies all changed member transforms in one command.
use super::{BoardNodeId, CanvasRect, CatalogError, CatalogStore, NormalizedRect};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

pub const MAX_BOARD_MUTATION_NODES: usize = 256;
pub const MAX_BOARD_NODE_RECORDS: i64 = 100_000;
const MAX_PARENT_DEPTH: usize = 64;
const MAX_NOTE_BYTES: usize = 8_192;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardTransform {
    pub rect: CanvasRect,
    pub rotation_degrees: f64,
    pub crop: Option<[f64; 4]>,
}
impl BoardTransform {
    /// Validates an instance transform independently of photo edits.
    /// # Errors
    /// Rejects unsafe rectangles, rotations and normalized crops.
    pub fn validate(self) -> Result<(), CatalogError> {
        CanvasRect::new(self.rect.x, self.rect.y, self.rect.width, self.rect.height)?;
        if !self.rotation_degrees.is_finite() || self.rotation_degrees.abs() > 360_000.0 {
            return Err(CatalogError::InvalidBoardOperation);
        }
        if let Some([x, y, w, h]) = self.crop {
            NormalizedRect::new(x, y, w, h).map_err(|_| CatalogError::InvalidBoardOperation)?;
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum BoardNodeKind {
    Asset,
    Group,
    Note,
}
impl BoardNodeKind {
    const fn storage(self) -> &'static str {
        match self {
            Self::Asset => "asset",
            Self::Group => "group",
            Self::Note => "note",
        }
    }
    fn read(value: &str) -> Result<Self, CatalogError> {
        match value {
            "asset" => Ok(Self::Asset),
            "group" => Ok(Self::Group),
            "note" => Ok(Self::Note),
            _ => Err(CatalogError::InvalidBoardOperation),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum BoardNodeMutation {
    AddAsset {
        id: BoardNodeId,
        asset_id: Uuid,
        location_key: Uuid,
        parent: Option<BoardNodeId>,
        transform: BoardTransform,
    },
    AddNote {
        id: BoardNodeId,
        text: String,
        parent: Option<BoardNodeId>,
        transform: BoardTransform,
    },
    AddGroup {
        id: BoardNodeId,
        parent: Option<BoardNodeId>,
        transform: BoardTransform,
    },
    Transform {
        id: BoardNodeId,
        transform: BoardTransform,
    },
    SetParent {
        id: BoardNodeId,
        parent: Option<BoardNodeId>,
    },
    SetNote {
        id: BoardNodeId,
        text: String,
    },
    SetFlags {
        id: BoardNodeId,
        locked: bool,
        collapsed: bool,
    },
    SetOrder {
        id: BoardNodeId,
        z_order: i64,
    },
    Remove {
        id: BoardNodeId,
    },
}
impl BoardNodeMutation {
    #[must_use]
    pub const fn id(&self) -> BoardNodeId {
        match self {
            Self::AddAsset { id, .. }
            | Self::AddNote { id, .. }
            | Self::AddGroup { id, .. }
            | Self::Transform { id, .. }
            | Self::SetParent { id, .. }
            | Self::SetNote { id, .. }
            | Self::SetFlags { id, .. }
            | Self::SetOrder { id, .. }
            | Self::Remove { id } => *id,
        }
    }
    /// Validates a bounded node command before opening a write transaction.
    /// # Errors
    /// Rejects malformed identities, transforms, parent IDs and text.
    pub fn validate(&self) -> Result<(), CatalogError> {
        BoardNodeId::new(self.id().uuid())?;
        match self {
            Self::AddAsset {
                asset_id,
                location_key,
                parent,
                transform,
                ..
            } => {
                if asset_id.is_nil() || location_key.is_nil() {
                    return Err(CatalogError::InvalidBoardOperation);
                }
                validate_parent(*parent)?;
                transform.validate()
            }
            Self::AddNote {
                text,
                parent,
                transform,
                ..
            } => {
                validate_parent(*parent)?;
                validate_note(text)?;
                validate_non_asset_transform(*transform)
            }
            Self::AddGroup {
                parent, transform, ..
            } => {
                validate_parent(*parent)?;
                validate_non_asset_transform(*transform)
            }
            Self::Transform { transform, .. } => transform.validate(),
            Self::SetParent { parent, .. } => validate_parent(*parent),
            Self::SetNote { text, .. } => validate_note(text),
            _ => Ok(()),
        }
    }
}
fn validate_parent(parent: Option<BoardNodeId>) -> Result<(), CatalogError> {
    if let Some(parent) = parent {
        BoardNodeId::new(parent.uuid())?;
    }
    Ok(())
}
fn validate_note(text: &str) -> Result<(), CatalogError> {
    if text.len() > MAX_NOTE_BYTES
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(CatalogError::BoardOperationLimit);
    }
    Ok(())
}
fn validate_non_asset_transform(transform: BoardTransform) -> Result<(), CatalogError> {
    transform.validate()?;
    if transform.crop.is_some() {
        return Err(CatalogError::InvalidBoardOperation);
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq)]
pub struct BoardNode {
    pub id: BoardNodeId,
    pub parent: Option<BoardNodeId>,
    pub kind: BoardNodeKind,
    pub transform: BoardTransform,
    pub z_order: i64,
    pub locked: bool,
    pub collapsed: bool,
    pub text: Option<String>,
    pub asset_id: Option<Uuid>,
    pub location_key: Option<Uuid>,
}
pub struct BoardNodesPage {
    pub revision: u64,
    pub nodes: Vec<BoardNode>,
    pub next_after_id: Option<BoardNodeId>,
}

// These history records deliberately contain no source paths, fingerprint blobs or image bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeState {
    pub id: Uuid,
    pub parent: Option<Uuid>,
    pub kind: BoardNodeKind,
    pub transform: BoardTransform,
    pub z_order: i64,
    pub locked: bool,
    pub collapsed: bool,
    pub payload: Option<String>,
    pub present: bool,
}
impl NodeState {
    fn validate(&self) -> Result<(), CatalogError> {
        BoardNodeId::new(self.id)?;
        self.transform.validate()?;
        if let Some(parent) = self.parent {
            BoardNodeId::new(parent)?;
        }
        if self.kind != BoardNodeKind::Asset && self.transform.crop.is_some() {
            return Err(CatalogError::InvalidBoardOperation);
        }
        if let Some(payload) = &self.payload
            && (payload.len() > MAX_NOTE_BYTES * 2 + 32
                || serde_json::from_str::<serde_json::Value>(payload).is_err())
        {
            return Err(CatalogError::InvalidBoardOperation);
        }

        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeSnapshot {
    pub id: Uuid,
    pub state: Option<NodeState>,
}
const NODE_COLUMNS: &str = "id, parent_id, node_kind, x, y, width, height, rotation_degrees, z_order, locked, collapsed, payload_json, present, instance_crop_json";
pub fn load_node(tx: &Transaction<'_>, board: Uuid, id: Uuid) -> Result<Option<NodeState>, CatalogError> {
    let row = tx
        .query_row(
            &format!("SELECT {NODE_COLUMNS} FROM board_nodes WHERE board_id=?1 AND id=?2"),
            params![board, id],
            |row| {
                Ok((
                    row.get::<_, Uuid>(0)?,
                    row.get::<_, Option<Uuid>>(1)?,
                    row.get::<_, String>(2)?,
                    CanvasRect {
                        x: row.get(3)?,
                        y: row.get(4)?,
                        width: row.get(5)?,
                        height: row.get(6)?,
                    },
                    row.get::<_, f64>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, bool>(9)?,
                    row.get::<_, bool>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, bool>(12)?,
                    row.get::<_, Option<String>>(13)?,
                ))
            },
        )
        .optional()?;
    let Some((id, parent, kind, rect, rotation_degrees, z_order, locked, collapsed, payload, present, crop)) =
        row
    else {
        return Ok(None);
    };
    let node = NodeState {
        id,
        parent,
        kind: BoardNodeKind::read(&kind)?,
        transform: BoardTransform {
            rect,
            rotation_degrees,
            crop: crop
                .map(|s| serde_json::from_str(&s))
                .transpose()
                .map_err(|_| CatalogError::InvalidBoardOperation)?,
        },
        z_order,
        locked,
        collapsed,
        payload,
        present,
    };
    node.validate()?;
    Ok(Some(node))
}
fn active_node(tx: &Transaction<'_>, board: Uuid, id: Uuid) -> Result<NodeState, CatalogError> {
    load_node(tx, board, id)?
        .filter(|node| node.present)
        .ok_or(CatalogError::InvalidBoardOperation)
}
pub fn write_state(
    tx: &Transaction<'_>,
    board: Uuid,
    node: &NodeState,
    now: i64,
) -> Result<(), CatalogError> {
    node.validate()?;
    let crop = node
        .transform
        .crop
        .map(|crop| serde_json::to_string(&crop))
        .transpose()
        .map_err(|_| CatalogError::InvalidBoardOperation)?;
    let rect = node.transform.rect;
    let changed=tx.execute("UPDATE board_nodes SET parent_id=?3,node_kind=?4,x=?5,y=?6,width=?7,height=?8,rotation_degrees=?9,z_order=?10,locked=?11,collapsed=?12,payload_json=?13,present=?14,instance_crop_json=?15,updated_at=MAX(updated_at,?16) WHERE board_id=?1 AND id=?2",params![board,node.id,node.parent,node.kind.storage(),rect.x,rect.y,rect.width,rect.height,node.transform.rotation_degrees,node.z_order,node.locked,node.collapsed,node.payload,node.present,crop,now])?;
    if changed != 1 {
        return Err(CatalogError::InvalidBoardOperation);
    }
    Ok(())
}
fn remember(
    tx: &Transaction<'_>,
    board: Uuid,
    id: Uuid,
    before: &mut BTreeMap<Uuid, Option<NodeState>>,
) -> Result<(), CatalogError> {
    if !before.contains_key(&id) {
        if before.len() >= MAX_BOARD_MUTATION_NODES {
            return Err(CatalogError::BoardOperationLimit);
        }
        before.insert(id, load_node(tx, board, id)?);
    }
    Ok(())
}
fn insert_node(
    tx: &Transaction<'_>,
    board: Uuid,
    node: &NodeState,
    source: Option<(Uuid, Uuid)>,
    now: i64,
) -> Result<(), CatalogError> {
    let count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM board_nodes WHERE board_id=?1",
        [board],
        |r| r.get(0),
    )?;
    if count >= MAX_BOARD_NODE_RECORDS {
        return Err(CatalogError::BoardOperationLimit);
    }
    if let Some((asset, location)) = source {
        let valid:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM asset_locations l JOIN roots r ON r.id=l.root_id WHERE l.location_id=?1 AND l.asset_id=?2 AND l.path_key_verified=1 AND r.path_key_verified=1)",params![location,asset],|r|r.get(0))?;
        if !valid {
            return Err(CatalogError::AssetLocationNotFound);
        }
    }
    let rect = node.transform.rect;
    tx.execute("INSERT INTO board_nodes(id,board_id,asset_id,location_id,node_kind,x,y,width,height,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",params![node.id,board,source.map(|s|s.0),source.map(|s|s.1),node.kind.storage(),rect.x,rect.y,rect.width,rect.height,now])?;
    write_state(tx, board, node, now)?;
    if let Some((_, location)) = source {
        super::schema::record_board_node_source(tx, node.id, location)?;
    }
    Ok(())
}
fn descendants(tx: &Transaction<'_>, board: Uuid, id: Uuid) -> Result<Vec<Uuid>, CatalogError> {
    let mut stmt=tx.prepare("WITH RECURSIVE members(id) AS (SELECT id FROM board_nodes WHERE board_id=?1 AND id=?2 AND present=1 UNION SELECT n.id FROM board_nodes n JOIN members p ON n.parent_id=p.id WHERE n.board_id=?1 AND n.present=1) SELECT id FROM members LIMIT ?3")?;
    let ids = stmt
        .query_map(
            params![
                board,
                id,
                i64::try_from(MAX_BOARD_MUTATION_NODES + 1).map_err(|_| CatalogError::BoardOperationLimit)?
            ],
            |r| r.get(0),
        )?
        .collect::<Result<Vec<Uuid>, _>>()?;
    if ids.is_empty() {
        return Err(CatalogError::InvalidBoardOperation);
    }
    if ids.len() > MAX_BOARD_MUTATION_NODES {
        return Err(CatalogError::BoardOperationLimit);
    }
    Ok(ids)
}
pub fn validate_hierarchy(
    tx: &Transaction<'_>,
    board: Uuid,
    ids: impl IntoIterator<Item = Uuid>,
) -> Result<(), CatalogError> {
    for id in ids {
        let node = load_node(tx, board, id)?.ok_or(CatalogError::InvalidBoardOperation)?;
        if !node.present {
            continue;
        }
        let mut parent = node.parent;
        let mut seen = HashSet::from([id]);
        while let Some(current) = parent {
            if !seen.insert(current) {
                return Err(CatalogError::InvalidBoardOperation);
            }
            if seen.len() > MAX_PARENT_DEPTH {
                return Err(CatalogError::BoardOperationLimit);
            }
            let ancestor = active_node(tx, board, current)?;
            if ancestor.kind != BoardNodeKind::Group {
                return Err(CatalogError::InvalidBoardOperation);
            }
            parent = ancestor.parent;
        }
    }
    Ok(())
}
pub fn mutate(
    tx: &Transaction<'_>,
    board: Uuid,
    mutations: &[BoardNodeMutation],
    now: i64,
) -> Result<(Vec<NodeSnapshot>, Vec<NodeSnapshot>), CatalogError> {
    if mutations.is_empty() || mutations.len() > MAX_BOARD_MUTATION_NODES {
        return Err(CatalogError::BoardOperationLimit);
    }
    let mut before = BTreeMap::new();
    for mutation in mutations {
        mutation.validate()?;
        let id = mutation.id().uuid();
        if matches!(mutation, BoardNodeMutation::Remove { .. }) {
            for member in descendants(tx, board, id)? {
                remember(tx, board, member, &mut before)?;
                let mut node = active_node(tx, board, member)?;
                node.present = false;
                write_state(tx, board, &node, now)?;
            }
            continue;
        }
        remember(tx, board, id, &mut before)?;
        let insert = match mutation {
            BoardNodeMutation::AddAsset {
                parent, transform, ..
            } => Some((BoardNodeKind::Asset, *parent, *transform, None)),
            BoardNodeMutation::AddNote {
                parent,
                transform,
                text,
                ..
            } => Some((
                BoardNodeKind::Note,
                *parent,
                *transform,
                Some(serde_json::json!({"text":text}).to_string()),
            )),
            BoardNodeMutation::AddGroup {
                parent, transform, ..
            } => Some((BoardNodeKind::Group, *parent, *transform, None)),
            _ => None,
        };
        if let Some((kind, parent, transform, payload)) = insert {
            let next_order: i64 = tx.query_row(
                "SELECT COALESCE(MAX(z_order),-1) FROM board_nodes WHERE board_id=?1 AND present=1",
                [board],
                |r| r.get(0),
            )?;
            let node = NodeState {
                id,
                parent: parent.map(BoardNodeId::uuid),
                kind,
                transform,
                z_order: next_order
                    .checked_add(1)
                    .ok_or(CatalogError::BoardOperationLimit)?,
                locked: false,
                collapsed: false,
                payload,
                present: true,
            };
            let source = if let BoardNodeMutation::AddAsset {
                asset_id,
                location_key,
                ..
            } = mutation
            {
                Some((*asset_id, *location_key))
            } else {
                None
            };
            insert_node(tx, board, &node, source, now)?;
            continue;
        }
        let mut node = active_node(tx, board, id)?;
        match mutation {
            BoardNodeMutation::Transform { transform, .. } => node.transform = *transform,
            BoardNodeMutation::SetParent { parent, .. } => node.parent = parent.map(BoardNodeId::uuid),
            BoardNodeMutation::SetNote { text, .. } => {
                if node.kind != BoardNodeKind::Note {
                    return Err(CatalogError::InvalidBoardOperation);
                }
                node.payload = Some(serde_json::json!({"text":text}).to_string());
            }
            BoardNodeMutation::SetFlags {
                locked, collapsed, ..
            } => {
                node.locked = *locked;
                node.collapsed = *collapsed;
            }
            BoardNodeMutation::SetOrder { z_order, .. } => node.z_order = *z_order,
            _ => return Err(CatalogError::InvalidBoardOperation),
        }
        write_state(tx, board, &node, now)?;
    }
    validate_hierarchy(tx, board, before.keys().copied())?;
    let mut after = Vec::with_capacity(before.len());
    for id in before.keys() {
        after.push(NodeSnapshot {
            id: *id,
            state: load_node(tx, board, *id)?,
        });
    }
    Ok((
        before
            .into_iter()
            .map(|(id, state)| NodeSnapshot { id, state })
            .collect(),
        after,
    ))
}
pub fn replay(
    tx: &Transaction<'_>,
    board: Uuid,
    snapshots: &[NodeSnapshot],
    now: i64,
) -> Result<(), CatalogError> {
    if snapshots.len() > MAX_BOARD_MUTATION_NODES {
        return Err(CatalogError::BoardOperationLimit);
    }
    let mut seen = HashSet::new();
    for snapshot in snapshots {
        if !seen.insert(snapshot.id) {
            return Err(CatalogError::InvalidBoardOperation);
        }
        if let Some(node) = &snapshot.state {
            if node.id != snapshot.id {
                return Err(CatalogError::InvalidBoardOperation);
            }
            write_state(tx, board, node, now)?;
        } else {
            let mut node = active_node(tx, board, snapshot.id)?;
            node.present = false;
            write_state(tx, board, &node, now)?;
        }
    }
    validate_hierarchy(tx, board, snapshots.iter().map(|node| node.id))
}
pub fn public_node(tx: &Transaction<'_>, board: Uuid, id: Uuid) -> Result<BoardNode, CatalogError> {
    let state = active_node(tx, board, id)?;
    let (asset_id, location_key) = tx.query_row(
        "SELECT asset_id,location_id FROM board_nodes WHERE board_id=?1 AND id=?2",
        params![board, id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let text = state
        .payload
        .as_ref()
        .map(|s| serde_json::from_str::<serde_json::Value>(s))
        .transpose()
        .map_err(|_| CatalogError::InvalidBoardOperation)?
        .and_then(|v| {
            v.get("text")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
    Ok(BoardNode {
        id: BoardNodeId::new(id)?,
        parent: state.parent.map(BoardNodeId::new).transpose()?,
        kind: state.kind,
        transform: state.transform,
        z_order: state.z_order,
        locked: state.locked,
        collapsed: state.collapsed,
        text,
        asset_id,
        location_key,
    })
}

impl CatalogStore {
    /// Reads one visible note at the revision captured by its editor.
    /// Returns `None` for a group/asset or a note hidden by its ancestors.
    /// # Errors
    /// Rejects stale/deleted documents, foreign/removed nodes and malformed stored text.
    pub fn board_note_text(
        &mut self,
        board: Uuid,
        revision: u64,
        id: BoardNodeId,
    ) -> Result<Option<String>, CatalogError> {
        let tx = self.connection.transaction()?;
        crate::board_documents::check_revision(&tx, board, revision, false)?;
        let node = public_node(&tx, board, id.uuid())?;
        let hidden = crate::board_visible_extent::BoardVisibility::default().hidden(
            &tx,
            board,
            node.parent.map(BoardNodeId::uuid),
        )?;
        let text = if node.kind == BoardNodeKind::Note && !hidden {
            let text = node.text.ok_or(CatalogError::InvalidBoardOperation)?;
            validate_note(&text)?;
            Some(text)
        } else {
            None
        };
        tx.commit()?;
        Ok(text)
    }

    /// Reads a bounded path-free page of visible composition nodes.
    /// # Errors
    /// Invalid limit, document, geometry or stored hierarchy metadata.
    pub fn board_nodes_page(
        &mut self,
        board: Uuid,
        after: Option<BoardNodeId>,
        limit: usize,
    ) -> Result<BoardNodesPage, CatalogError> {
        if let Some(after) = after {
            BoardNodeId::new(after.uuid())?;
        }
        if !(1..=MAX_BOARD_MUTATION_NODES).contains(&limit) {
            return Err(CatalogError::BoardOperationLimit);
        }
        let tx = self.connection.transaction()?;
        let raw_revision: i64 = tx
            .query_row(
                "SELECT revision FROM boards WHERE id=?1 AND document_kind='moodboard'",
                [board],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(CatalogError::BoardDocumentNotFound(board))?;
        let revision = u64::try_from(raw_revision).map_err(|_| CatalogError::InvalidBoardOperation)?;

        let ids=tx.prepare("SELECT id FROM board_nodes WHERE board_id=?1 AND present=1 AND (?2 IS NULL OR id>?2) ORDER BY id LIMIT ?3")?.query_map(params![board,after.map(BoardNodeId::uuid),i64::try_from(limit+1).map_err(|_|CatalogError::BoardOperationLimit)?],|r|r.get(0))?.collect::<Result<Vec<Uuid>,_>>()?;
        let has_more = ids.len() > limit;
        let mut nodes = Vec::with_capacity(limit);
        for id in ids.into_iter().take(limit) {
            nodes.push(public_node(&tx, board, id)?);
        }
        let next_after_id = if has_more {
            nodes.last().map(|node| node.id)
        } else {
            None
        };
        Ok(BoardNodesPage {
            revision,
            nodes,
            next_after_id,
        })
    }
}
