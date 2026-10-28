//! Read-only recovery projection, fenced by the exact native installation and captured state.
use crate::{
    board_session_producer::View,
    board_session_tracking::CaptureStamp,
    board_write_registry::session::{action::Failure, status::Snapshot},
    viewport_board_runtime::BoardContext,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Identity {
    pub board_id: Uuid,
    pub installation_id: Uuid,
}

impl Identity {
    pub fn capture(self, view: Option<View>) -> Result<Fence, Failure> {
        if self.board_id.is_nil() || self.installation_id.is_nil() {
            return Err(Failure::Invalid);
        }
        let view = view.ok_or(Failure::Stale)?;
        if view.context.id != self.board_id || view.installation != self.installation_id {
            return Err(Failure::Stale);
        }
        let stamp = view.stamp.ok_or(Failure::Unavailable)?;
        if stamp.installation != self.installation_id {
            return Err(Failure::Unavailable);
        }
        Ok(Fence {
            identity: self,
            context: view.context,
            stamp,
        })
    }
}

pub struct Fence {
    identity: Identity,
    context: BoardContext,
    stamp: CaptureStamp,
}

impl Fence {
    pub fn validate(&self, current: Option<View>, document: &Document) -> Result<(), Failure> {
        let next = self.identity.capture(current)?;
        if self.context != next.context
            || self.stamp != next.stamp
            || document.board_id != self.identity.board_id
            || document.revision != self.context.revision
            || document.deleted
        {
            return Err(Failure::Stale);
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub board_id: Uuid,
    pub name: String,
    pub revision: u64,
    pub deleted: bool,
    pub undo_count: usize,
    pub redo_count: usize,
    pub node_count: usize,
}

impl Document {
    pub fn read(store: &catalog_store::CatalogStore, id: Uuid) -> Result<Self, Failure> {
        let (document, history, node_count) = store
            .board_document_status(id)
            .map_err(|_| Failure::Unavailable)?;
        if document.revision > 9_007_199_254_740_991 || node_count > 100_000 {
            return Err(Failure::Unavailable);
        }
        Ok(Self {
            board_id: document.id,
            name: document.name,
            revision: document.revision,
            deleted: document.deleted_at_ms.is_some(),
            undo_count: history.undo_count,
            redo_count: history.redo_count,
            node_count,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub board_id: Uuid,
    pub revision: u64,
    pub selected_count: usize,
    pub active_node_id: Option<Uuid>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Refresh {
    pub identity: Identity,
    pub status: Snapshot,
    pub document: Document,
    pub selection: Selection,
}

#[cfg(test)]
mod tests {
    use super::*;
    type TestResult = Result<(), Box<dyn std::error::Error>>;
    #[test]
    fn catalogue_projection_reads_current_metadata_and_history_without_mutating_them() -> TestResult {
        use catalog_store::{BoardCommand, CatalogStore};
        let mut store = CatalogStore::open_in_memory(false)?;
        let id = Uuid::new_v4();
        store.apply_board_operation(
            id,
            0,
            Uuid::new_v4(),
            &BoardCommand::CreateDocument {
                name: "Original".into(),
            },
            1,
        )?;
        store.apply_board_operation(
            id,
            0,
            Uuid::new_v4(),
            &BoardCommand::Rename {
                name: "Updated".into(),
            },
            2,
        )?;
        let first = Document::read(&store, id)?;
        assert_eq!(
            (
                first.name.as_str(),
                first.revision,
                first.undo_count,
                first.redo_count,
                first.node_count
            ),
            ("Updated", 1, 1, 0, 0)
        );
        let second = Document::read(&store, id)?;
        assert_eq!(serde_json::to_value(first)?, serde_json::to_value(second)?);
        store.apply_board_operation(id, 1, Uuid::new_v4(), &BoardCommand::Undo, 3)?;
        let undone = Document::read(&store, id)?;
        assert_eq!(
            (
                undone.name.as_str(),
                undone.revision,
                undone.undo_count,
                undone.redo_count
            ),
            ("Original", 2, 0, 1)
        );
        assert!(matches!(
            Document::read(&store, Uuid::new_v4()),
            Err(Failure::Unavailable)
        ));
        Ok(())
    }
    fn fixture() -> (Identity, View, Document) {
        let identity = Identity {
            board_id: Uuid::new_v4(),
            installation_id: Uuid::new_v4(),
        };
        let view = View {
            context: BoardContext {
                id: identity.board_id,
                revision: 7,
                scope_generation: 1,
            },
            installation: identity.installation_id,
            stamp: Some(CaptureStamp::initial(identity.installation_id)),
            dirty: false,
            moving: false,
            stream_input: None,
        };
        let doc = Document {
            board_id: identity.board_id,
            name: "Fixture".into(),
            revision: 7,
            deleted: false,
            undo_count: 0,
            redo_count: 0,
            node_count: 0,
        };
        (identity, view, doc)
    }
    #[test]
    fn unchanged_revision_allows_refresh_but_reinstallation_or_change_does_not() -> TestResult {
        let (identity, view, document) = fixture();
        let fence = identity.capture(Some(view))?;
        fence.validate(Some(view), &document)?;
        for changed in [
            View {
                installation: Uuid::new_v4(),
                ..view
            },
            View {
                stamp: Some(CaptureStamp {
                    sequence: 1,
                    ..view.stamp.ok_or("stamp")?
                }),
                ..view
            },
            View {
                context: BoardContext {
                    scope_generation: 2,
                    ..view.context
                },
                ..view
            },
            View {
                context: BoardContext {
                    revision: 8,
                    ..view.context
                },
                ..view
            },
        ] {
            assert_eq!(fence.validate(Some(changed), &document), Err(Failure::Stale));
        }
        assert_eq!(fence.validate(None, &document), Err(Failure::Stale));
        Ok(())
    }
    #[test]
    fn missing_identity_counter_or_divergent_catalogue_never_refreshes() -> TestResult {
        let (identity, view, mut document) = fixture();
        assert!(matches!(
            Identity {
                installation_id: Uuid::nil(),
                ..identity
            }
            .capture(Some(view)),
            Err(Failure::Invalid)
        ));
        assert!(matches!(
            identity.capture(Some(View { stamp: None, ..view })),
            Err(Failure::Unavailable)
        ));
        let fence = identity.capture(Some(view))?;
        document.revision += 1;
        assert_eq!(fence.validate(Some(view), &document), Err(Failure::Stale));
        document.revision = view.context.revision;
        document.deleted = true;
        assert_eq!(fence.validate(Some(view), &document), Err(Failure::Stale));
        Ok(())
    }
}
