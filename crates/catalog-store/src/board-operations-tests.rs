use super::*;
use crate::{BoardNodeId, BoardNodeMutation, BoardTransform, CanvasRect, CatalogStoreConfig};
#[path = "board-bookmark-recovery-tests.rs"]
mod bookmark_recovery;
#[path = "board-note-editor-tests.rs"]
mod note_editor;
#[path = "board-presence-history-tests.rs"]
mod presence;
#[path = "board-source-append-tests.rs"]
mod source_append;
#[path = "board-state-hash-tests.rs"]
mod state_hash;
type TestResult = Result<(), Box<dyn std::error::Error>>;
fn transform(x: f64) -> Result<BoardTransform, CatalogError> {
    Ok(BoardTransform {
        rect: CanvasRect::new(x, 20.0, 320.0, 160.0)?,
        rotation_degrees: 0.0,
        crop: None,
    })
}
fn apply(
    store: &mut CatalogStore,
    board: Uuid,
    command: &BoardCommand,
) -> Result<BoardOperationReceipt, CatalogError> {
    let revision = store.board_document(board)?.revision;
    store.apply_board_operation(board, revision, Uuid::new_v4(), command, 1)
}
fn document(store: &mut CatalogStore) -> Result<Uuid, CatalogError> {
    let board = Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument { name: "Board".into() },
        1,
    )?;
    Ok(board)
}
#[test]
fn camera_revision_proof_survives_exact_replay_but_not_a_later_content_commit() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = document(&mut store)?;
    let operation = Uuid::new_v4();
    let command = BoardCommand::SaveCamera {
        camera: BoardCamera::new(25.0, 40.0, 1.0)?,
    };
    let committed = store.apply_board_operation(board, 0, operation, &command, 2)?;
    let proof = committed.camera_revision.ok_or("missing camera proof")?;
    assert!(proof.matches(board, 0, 1));
    assert!(!proof.matches(Uuid::new_v4(), 0, 1));
    assert!(!proof.matches(board, 1, 2));
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    let replay = store.apply_board_operation(board, 0, operation, &command, 3)?;
    assert!(replay.replayed);
    assert_eq!(replay.camera_revision, Some(proof));
    assert!(
        store
            .apply_board_operation(board, 1, operation, &command, 3)
            .is_err()
    );
    let content = apply(
        &mut store,
        board,
        &BoardCommand::Rename {
            name: "Renamed".into(),
        },
    )?;
    assert!(content.camera_revision.is_none());
    let old = store.apply_board_operation(board, 0, operation, &command, 4)?;
    assert!(old.replayed && old.camera_revision.is_none());
    assert_eq!(old.current_revision, content.current_revision);
    store.quick_check()?;
    Ok(())
}
#[test]
fn operation_retry_is_idempotent_after_later_commands_undo_and_reopen() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = document(&mut store)?;
    let id = BoardNodeId::new(Uuid::new_v4())?;
    let operation = Uuid::new_v4();
    let command = BoardCommand::EditNodes {
        mutations: vec![BoardNodeMutation::AddNote {
            id,
            text: "Unicode — été\n中文".into(),
            parent: None,
            transform: transform(10.0)?,
        }],
    };
    let receipt = store.apply_board_operation(board, 0, operation, &command, 2)?;
    assert_eq!(receipt.committed_revision, 1);
    let replay = store.apply_board_operation(board, 0, operation, &command, 9)?;
    assert!(replay.replayed);
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes.len(), 1);
    apply(&mut store, board, &BoardCommand::Undo)?;
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    let replay = store.apply_board_operation(board, 0, operation, &command, 20)?;
    assert!(replay.replayed);
    assert_eq!(replay.committed_revision, 1);
    assert_eq!(replay.current_revision, 2);
    assert!(store.board_nodes_page(board, None, 256)?.nodes.is_empty());
    assert!(
        store
            .apply_board_operation(board, 1, operation, &command, 20)
            .is_err()
    );
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(
        store.board_nodes_page(board, None, 256)?.nodes[0].text.as_deref(),
        Some("Unicode — été\n中文")
    );
    store.quick_check()?;
    Ok(())
}
#[test]
fn grouped_transform_text_and_remove_undo_redo_are_atomic() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let note = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::AddGroup {
                    id: group,
                    parent: None,
                    transform: transform(0.0)?,
                },
                BoardNodeMutation::AddNote {
                    id: note,
                    parent: Some(group),
                    text: "First".into(),
                    transform: transform(10.0)?,
                },
            ],
        },
    )?;
    assert_eq!(store.board_history_status(board)?.undo_count, 1);
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::Transform {
                    id: note,
                    transform: transform(500.0)?,
                },
                BoardNodeMutation::SetNote {
                    id: note,
                    text: "Second".into(),
                },
            ],
        },
    )?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove { id: group }],
        },
    )?;
    assert!(store.board_nodes_page(board, None, 256)?.nodes.is_empty());
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes.len(), 2);
    apply(&mut store, board, &BoardCommand::Undo)?;
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    let child = nodes.iter().find(|n| n.id == note).ok_or("missing note")?;
    assert_eq!(child.transform, transform(10.0)?);
    assert_eq!(child.text.as_deref(), Some("First"));
    assert_eq!(child.parent, Some(group));
    apply(&mut store, board, &BoardCommand::Redo)?;
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert!(store.board_nodes_page(board, None, 256)?.nodes.is_empty());
    store.quick_check()?;
    Ok(())
}
#[test]
fn invalid_parent_cycle_foreign_node_and_late_failure_leave_state_and_history_unchanged() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let other = document(&mut store)?;
    let parent = BoardNodeId::new(Uuid::new_v4())?;
    let child = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::AddGroup {
                    id: parent,
                    parent: None,
                    transform: transform(0.0)?,
                },
                BoardNodeMutation::AddGroup {
                    id: child,
                    parent: Some(parent),
                    transform: transform(10.0)?,
                },
            ],
        },
    )?;
    let before = store.board_nodes_page(board, None, 256)?.nodes;
    let history = store.board_history_status(board)?;
    let revision = store.board_document(board)?.revision;
    for mutation in [
        BoardNodeMutation::SetParent {
            id: parent,
            parent: Some(child),
        },
        BoardNodeMutation::SetParent {
            id: child,
            parent: Some(BoardNodeId::new(Uuid::new_v4())?),
        },
        BoardNodeMutation::Transform {
            id: child,
            transform: BoardTransform {
                rect: CanvasRect {
                    x: f64::INFINITY,
                    ..transform(0.0)?.rect
                },
                ..transform(0.0)?
            },
        },
    ] {
        assert!(
            apply(
                &mut store,
                board,
                &BoardCommand::EditNodes {
                    mutations: vec![
                        BoardNodeMutation::Transform {
                            id: child,
                            transform: transform(200.0)?
                        },
                        mutation
                    ]
                }
            )
            .is_err()
        );
        assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, before);
        assert_eq!(store.board_history_status(board)?, history);
        assert_eq!(store.board_document(board)?.revision, revision);
    }
    assert!(
        apply(
            &mut store,
            other,
            &BoardCommand::EditNodes {
                mutations: vec![BoardNodeMutation::Transform {
                    id: child,
                    transform: transform(100.0)?
                }]
            }
        )
        .is_err()
    );
    for step in [
        OperationStep::MutationAndHistory,
        OperationStep::ReceiptAndRevision,
    ] {
        let mut hook = |actual| {
            if std::mem::discriminant(&actual) == std::mem::discriminant(&step) {
                Err(CatalogError::InvalidBoardOperation)
            } else {
                Ok(())
            }
        };
        assert!(
            store
                .apply_board_operation_with_hook(
                    board,
                    revision,
                    Uuid::new_v4(),
                    &BoardCommand::EditNodes {
                        mutations: vec![BoardNodeMutation::Transform {
                            id: child,
                            transform: transform(200.0)?
                        }]
                    },
                    1,
                    &mut hook
                )
                .is_err()
        );
        assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, before);
        assert_eq!(store.board_document(board)?.revision, revision);
        assert_eq!(store.board_history_status(board)?, history);
    }
    Ok(())
}
#[test]
fn camera_bookmark_does_not_clear_redo_or_get_reverted_by_node_undo() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let id = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddNote {
                id,
                text: "Note".into(),
                parent: None,
                transform: transform(10.0)?,
            }],
        },
    )?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    let camera = BoardCamera::new(100.0, 200.0, 2.0)?;
    apply(&mut store, board, &BoardCommand::SaveCamera { camera })?;
    assert_eq!(store.board_history_status(board)?.redo_count, 1);
    apply(&mut store, board, &BoardCommand::Redo)?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(store.board_document(board)?.camera, camera);
    Ok(())
}
#[test]
fn new_edit_discards_redo_but_receipt_retry_never_resurrects_the_old_branch() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let operation = Uuid::new_v4();
    let command = BoardCommand::Rename {
        name: "Original branch".into(),
    };
    store.apply_board_operation(board, 0, operation, &command, 1)?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    apply(
        &mut store,
        board,
        &BoardCommand::Rename {
            name: "New branch".into(),
        },
    )?;
    assert_eq!(store.board_history_status(board)?.redo_count, 0);
    assert!(apply(&mut store, board, &BoardCommand::Redo).is_err());
    assert!(
        store
            .apply_board_operation(board, 0, operation, &command, 5)?
            .replayed
    );
    assert_eq!(store.board_document(board)?.name, "New branch");
    Ok(())
}

pub(super) fn source(
    store: &CatalogStore,
    folder: &std::path::Path,
) -> Result<(Uuid, Uuid), Box<dyn std::error::Error>> {
    let root = Uuid::new_v4();
    let asset = Uuid::new_v4();
    store.upsert_root(&crate::RootRecord {
        id: root,
        path: folder.to_path_buf(),
        volume_id: None,
        created_at: 1,
    })?;
    store.upsert_asset(&crate::AssetRecord {
        id: asset,
        content_hash: None,
        media_type: "image/png".into(),
        width: Some(400),
        height: Some(200),
        captured_at: None,
        rating: 5,
        favorite: true,
        label: Some("yellow".into()),
        missing: false,
        geometry_revision: 0,
        created_at: 1,
        updated_at: 1,
    })?;
    store.upsert_asset_location(&crate::AssetLocationRecord {
        asset_id: asset,
        root_id: root,
        relative_path: "image.png".into(),
        file_id: None,
        byte_size: 100,
        modified_at: 1,
        last_seen_at: 1,
    })?;
    let location = store.connection.query_row(
        "SELECT location_id FROM asset_locations WHERE root_id=?1",
        [root],
        |r| r.get(0),
    )?;
    Ok((asset, location))
}
#[test]
fn duplicate_assets_keep_independent_transform_crop_and_undo_after_source_disappears() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let (asset, location) = source(&store, folder.path())?;
    let first = BoardNodeId::new(Uuid::new_v4())?;
    let second = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::AddAsset {
                    id: first,
                    asset_id: asset,
                    location_key: location,
                    parent: None,
                    transform: transform(10.0)?,
                },
                BoardNodeMutation::AddAsset {
                    id: second,
                    asset_id: asset,
                    location_key: location,
                    parent: None,
                    transform: transform(600.0)?,
                },
            ],
        },
    )?;
    let changed = BoardTransform {
        rect: CanvasRect::new(50.0, 60.0, 90.0, 110.0)?,
        rotation_degrees: 25.0,
        crop: Some([0.1, 0.2, 0.5, 0.4]),
    };
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Transform {
                id: first,
                transform: changed,
            }],
        },
    )?;
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    assert_eq!(
        nodes
            .iter()
            .find(|n| n.id == second)
            .ok_or("missing sibling")?
            .transform,
        transform(600.0)?
    );
    let geometry: i64 =
        store
            .connection
            .query_row("SELECT geometry_revision FROM assets WHERE id=?1", [asset], |r| {
                r.get(0)
            })?;
    assert_eq!(geometry, 0);
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove { id: first }],
        },
    )?;
    store
        .connection
        .execute("DELETE FROM asset_locations WHERE location_id=?1", [location])?;
    store
        .connection
        .execute("DELETE FROM assets WHERE id=?1", [asset])?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    assert_eq!(nodes.len(), 2);
    assert!(
        nodes
            .iter()
            .all(|n| n.asset_id.is_none() && n.location_key.is_none())
    );
    assert_eq!(
        nodes
            .iter()
            .find(|n| n.id == first)
            .ok_or("missing restored instance")?
            .transform,
        changed
    );
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(
        store
            .board_nodes_page(board, None, 256)?
            .nodes
            .iter()
            .find(|n| n.id == first)
            .ok_or("missing instance")?
            .transform,
        transform(10.0)?
    );
    let retained: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM board_node_sources WHERE original_location_id=?1",
        [location],
        |r| r.get(0),
    )?;
    assert_eq!(retained, 2);
    let payloads = store
        .connection
        .prepare("SELECT before_json,after_json FROM board_history WHERE board_id=?1")?
        .query_map([board], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    assert!(payloads.iter().all(|(a, b)| !a.contains("image.png")
        && !b.contains("image.png")
        && !a.contains("root_path_key")
        && !b.contains("root_path_key")));
    store.quick_check()?;
    Ok(())
}
#[test]
fn ungroup_preserves_geometry_and_undo_restores_membership() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let child = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::AddGroup {
                    id: group,
                    parent: None,
                    transform: transform(0.0)?,
                },
                BoardNodeMutation::AddNote {
                    id: child,
                    parent: Some(group),
                    text: "Text".into(),
                    transform: transform(250.0)?,
                },
            ],
        },
    )?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::SetParent {
                    id: child,
                    parent: None,
                },
                BoardNodeMutation::Remove { id: group },
            ],
        },
    )?;
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].parent, None);
    assert_eq!(nodes[0].transform, transform(250.0)?);
    apply(&mut store, board, &BoardCommand::Undo)?;
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    assert_eq!(nodes.len(), 2);
    assert_eq!(
        nodes
            .iter()
            .find(|n| n.id == child)
            .ok_or("missing child")?
            .parent,
        Some(group)
    );
    Ok(())
}
#[test]
fn retention_is_bounded_and_old_receipts_fail_closed_at_their_original_revision() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let operation = Uuid::new_v4();
    let original = BoardCommand::Rename { name: "First".into() };
    store.apply_board_operation(board, 0, operation, &original, 1)?;
    for index in 0..MAX_BOARD_OPERATION_RECEIPTS + 2 {
        apply(
            &mut store,
            board,
            &BoardCommand::Rename {
                name: format!("Title {index}"),
            },
        )?;
    }
    assert_eq!(
        store.board_history_status(board)?.undo_count,
        MAX_BOARD_HISTORY_ENTRIES
    );
    let count: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM board_operation_receipts WHERE board_id=?1",
        [board],
        |r| r.get(0),
    )?;
    assert_eq!(usize::try_from(count)?, MAX_BOARD_OPERATION_RECEIPTS);
    let before = store.board_document(board)?;
    assert!(matches!(
        store.apply_board_operation(board, 0, operation, &original, 20),
        Err(CatalogError::BoardRevisionConflict)
    ));
    assert_eq!(store.board_document(board)?, before);
    for _ in 0..MAX_BOARD_HISTORY_ENTRIES {
        apply(&mut store, board, &BoardCommand::Undo)?;
    }
    assert_eq!(store.board_history_status(board)?.undo_count, 0);
    assert_eq!(
        store.board_history_status(board)?.redo_count,
        MAX_BOARD_HISTORY_ENTRIES
    );
    assert!(matches!(
        apply(&mut store, board, &BoardCommand::Undo),
        Err(CatalogError::BoardHistoryUnavailable)
    ));
    Ok(())
}
#[test]
fn document_delete_is_recoverable_and_commands_are_fenced_while_deleted() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    apply(&mut store, board, &BoardCommand::SetDeleted { deleted: true })?;
    assert!(
        apply(
            &mut store,
            board,
            &BoardCommand::Rename {
                name: "Blocked".into()
            }
        )
        .is_err()
    );
    assert!(
        apply(
            &mut store,
            board,
            &BoardCommand::SaveCamera {
                camera: BoardCamera::new(0.0, 0.0, 1.0)?
            }
        )
        .is_err()
    );
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert!(store.board_document(board)?.deleted_at_ms.is_none());
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert!(store.board_document(board)?.deleted_at_ms.is_some());
    apply(&mut store, board, &BoardCommand::SetDeleted { deleted: false })?;
    assert!(store.board_document(board)?.deleted_at_ms.is_none());
    Ok(())
}
#[test]
fn concurrent_writers_reject_stale_revision_without_partial_history() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut first = CatalogStore::open(&config)?;
    let board = document(&mut first)?;
    let mut second = CatalogStore::open(&config)?;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let one = barrier.clone();
    let (left, right) = std::thread::scope(|scope| {
        let left = scope.spawn(move || {
            one.wait();
            first.apply_board_operation(
                board,
                0,
                Uuid::new_v4(),
                &BoardCommand::Rename { name: "First".into() },
                1,
            )
        });
        let right = scope.spawn(move || {
            barrier.wait();
            second.apply_board_operation(
                board,
                0,
                Uuid::new_v4(),
                &BoardCommand::Rename {
                    name: "Second".into(),
                },
                1,
            )
        });
        Ok::<_, Box<dyn std::error::Error>>((
            left.join().map_err(|_| "first writer panicked")?,
            right.join().map_err(|_| "second writer panicked")?,
        ))
    })?;
    assert_eq!(usize::from(left.is_ok()) + usize::from(right.is_ok()), 1);
    assert!(
        matches!(left, Err(CatalogError::BoardRevisionConflict))
            || matches!(right, Err(CatalogError::BoardRevisionConflict))
    );
    let store = CatalogStore::open(&config)?;
    assert_eq!(store.board_document(board)?.revision, 1);
    assert_eq!(store.board_history_status(board)?.undo_count, 1);
    Ok(())
}

#[test]
fn migration_23_rolls_back_then_preserves_schema_22_documents_nodes_and_source_evidence() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = crate::open_v22_fixture(&config)?;
    let (asset, location) = source(&store, folder.path())?;
    let board = Uuid::new_v4();
    let node = Uuid::new_v4();
    store.connection.execute("INSERT INTO boards(id,name,document_kind,revision,camera_x,camera_y,camera_log2_zoom,created_at,updated_at) VALUES (?1,'Existing','moodboard',7,12,24,1.5,1,2)",[board])?;
    store.connection.execute("INSERT INTO board_nodes(id,board_id,asset_id,location_id,node_kind,x,y,width,height,rotation_degrees,z_order,payload_json,updated_at) VALUES (?1,?2,?3,?4,'asset',10,20,320,160,15,4,'{\"kept\":true}',2)",params![node,board,asset,location])?;
    let tx = store.connection.transaction()?;
    crate::record_board_node_source(&tx, node, location)?;
    tx.commit()?;
    let before = store.board_document(board)?;
    let faulty = format!(
        "{}\nSELECT missing_column FROM boards;",
        include_str!("../migrations/0023_board_operations.sql")
    );
    assert!(crate::apply_migration(&mut store.connection, 23, &faulty).is_err());
    assert_eq!(store.schema_version()?, 22);
    let columns:i64=store.connection.query_row("SELECT COUNT(*) FROM pragma_table_info('board_nodes') WHERE name IN ('present','instance_crop_json')",[],|r|r.get(0))?;
    assert_eq!(columns, 0);
    assert_eq!(store.board_document(board)?, before);
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    assert_eq!(store.schema_version()?, crate::CURRENT_SCHEMA_VERSION);
    assert_eq!(store.board_document(board)?, before);
    assert_eq!(
        store.board_history_status(board)?,
        BoardHistoryStatus {
            revision: 7,
            undo_count: 0,
            redo_count: 0
        }
    );
    let rows = store.board_nodes_page(board, None, 256)?.nodes;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id.uuid(), node);
    assert_eq!(rows[0].transform.rotation_degrees.to_bits(), 15.0_f64.to_bits());
    assert_eq!(rows[0].z_order, 4);
    let evidence: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM board_node_sources WHERE node_id=?1 AND original_location_id=?2",
        params![node, location],
        |r| r.get(0),
    )?;
    assert_eq!(evidence, 1);
    store.quick_check()?;
    Ok(())
}

#[test]
fn command_limits_crop_flags_order_and_parent_kind_are_checked_atomically() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let note = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddNote {
                id: note,
                parent: None,
                text: "text".into(),
                transform: transform(10.0)?,
            }],
        },
    )?;
    let before = store.board_document(board)?;
    let invalid = [
        BoardCommand::EditNodes { mutations: vec![] },
        BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove { id: note }; crate::MAX_BOARD_MUTATION_NODES + 1],
        },
        BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::SetNote {
                id: note,
                text: "x".repeat(8193),
            }],
        },
        BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Transform {
                id: note,
                transform: BoardTransform {
                    crop: Some([0.0, 0.0, 2.0, 1.0]),
                    ..transform(10.0)?
                },
            }],
        },
        BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::SetParent {
                id: note,
                parent: Some(note),
            }],
        },
    ];
    for command in invalid {
        assert!(apply(&mut store, board, &command).is_err());
        assert_eq!(store.board_document(board)?, before);
    }
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::SetOrder {
                    id: note,
                    z_order: 99,
                },
                BoardNodeMutation::SetFlags {
                    id: note,
                    locked: true,
                    collapsed: true,
                },
            ],
        },
    )?;
    let rows = store.board_nodes_page(board, None, 256)?.nodes;
    assert!(rows[0].locked && rows[0].collapsed);
    assert_eq!(rows[0].z_order, 99);
    apply(&mut store, board, &BoardCommand::Undo)?;
    let rows = store.board_nodes_page(board, None, 256)?.nodes;
    assert!(!rows[0].locked && !rows[0].collapsed);
    assert_eq!(rows[0].z_order, 0);
    Ok(())
}
#[test]
fn oversized_group_removal_leaves_the_entire_subtree_visible() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddGroup {
                id: group,
                parent: None,
                transform: transform(0.0)?,
            }],
        },
    )?;
    let members = (0..crate::MAX_BOARD_MUTATION_NODES)
        .map(|_| {
            Ok(BoardNodeMutation::AddNote {
                id: BoardNodeId::new(Uuid::new_v4())?,
                parent: Some(group),
                text: "Member".into(),
                transform: transform(0.0)?,
            })
        })
        .collect::<Result<Vec<_>, CatalogError>>()?;
    apply(&mut store, board, &BoardCommand::EditNodes { mutations: members })?;
    let before = store.board_document(board)?;
    let history = store.board_history_status(board)?;
    assert!(matches!(
        apply(
            &mut store,
            board,
            &BoardCommand::EditNodes {
                mutations: vec![BoardNodeMutation::Remove { id: group }]
            }
        ),
        Err(CatalogError::BoardOperationLimit)
    ));
    assert_eq!(store.board_document(board)?, before);
    assert_eq!(store.board_history_status(board)?, history);
    let count: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM board_nodes WHERE board_id=?1 AND present=1",
        [board],
        |r| r.get(0),
    )?;
    assert_eq!(usize::try_from(count)?, crate::MAX_BOARD_MUTATION_NODES + 1);
    Ok(())
}
#[test]
#[ignore = "owned subprocess used only by the operation crash regression"]
fn operation_crash_child() -> TestResult {
    let path =
        std::env::var_os("INFINITE_VIEWER_BOARD_OPERATION_DATABASE").ok_or("missing owned database")?;
    let barrier =
        std::env::var_os("INFINITE_VIEWER_BOARD_OPERATION_BARRIER").ok_or("missing owned barrier")?;
    let board = Uuid::parse_str(&std::env::var("INFINITE_VIEWER_BOARD_OPERATION_BOARD")?)?;
    let node = BoardNodeId::new(Uuid::parse_str(&std::env::var(
        "INFINITE_VIEWER_BOARD_OPERATION_NODE",
    )?)?)?;
    let operation = Uuid::parse_str(&std::env::var("INFINITE_VIEWER_BOARD_OPERATION_ID")?)?;
    let stage = std::env::var("INFINITE_VIEWER_BOARD_OPERATION_STAGE")?;
    let target = match stage.as_str() {
        "mutation" => OperationStep::MutationAndHistory,
        "receipt" => OperationStep::ReceiptAndRevision,
        "committed" => OperationStep::Committed,
        _ => return Err("invalid crash stage".into()),
    };
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path.into()))?;
    let mut hook = |actual| {
        if std::mem::discriminant(&actual) == std::mem::discriminant(&target) {
            std::fs::write(&barrier, b"owned operation barrier").map_err(CatalogError::Io)?;
            loop {
                std::thread::park_timeout(std::time::Duration::from_millis(100));
            }
        }
        Ok(())
    };
    store.apply_board_operation_with_hook(
        board,
        1,
        operation,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Transform {
                id: node,
                transform: transform(700.0)?,
            }],
        },
        2,
        &mut hook,
    )?;
    Err("child escaped crash barrier".into())
}
#[test]
fn real_process_stop_preserves_atomic_operation_and_idempotent_ack_recovery() -> TestResult {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    for stage in ["mutation", "receipt", "committed"] {
        let folder = tempfile::tempdir()?;
        let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
        let mut store = CatalogStore::open(&config)?;
        let board = document(&mut store)?;
        let node = BoardNodeId::new(Uuid::new_v4())?;
        apply(
            &mut store,
            board,
            &BoardCommand::EditNodes {
                mutations: vec![BoardNodeMutation::AddNote {
                    id: node,
                    parent: None,
                    text: "Retained".into(),
                    transform: transform(10.0)?,
                }],
            },
        )?;
        drop(store);
        let operation = Uuid::new_v4();
        let barrier = folder.path().join("barrier");
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                "board_operations::tests::operation_crash_child",
                "--exact",
                "--ignored",
            ])
            .env("INFINITE_VIEWER_BOARD_OPERATION_DATABASE", &config.database_path)
            .env("INFINITE_VIEWER_BOARD_OPERATION_BARRIER", &barrier)
            .env("INFINITE_VIEWER_BOARD_OPERATION_BOARD", board.to_string())
            .env("INFINITE_VIEWER_BOARD_OPERATION_NODE", node.uuid().to_string())
            .env("INFINITE_VIEWER_BOARD_OPERATION_ID", operation.to_string())
            .env("INFINITE_VIEWER_BOARD_OPERATION_STAGE", stage)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let started = Instant::now();
        while !barrier.is_file() {
            if let Some(status) = child.try_wait()? {
                return Err(format!("operation child exited before barrier: {status}").into());
            }
            if started.elapsed() > Duration::from_secs(10) {
                child.kill()?;
                child.wait()?;
                return Err("operation child barrier timeout".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        child.kill()?;
        let status = child.wait()?;
        assert!(!status.success());
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(status.signal(), Some(9));
        }
        let mut store = CatalogStore::open(&config)?;
        let committed = stage == "committed";
        assert_eq!(
            store.board_document(board)?.revision,
            if committed { 2 } else { 1 }
        );
        assert_eq!(
            store.board_nodes_page(board, None, 256)?.nodes[0].transform,
            transform(if committed { 700.0 } else { 10.0 })?
        );
        assert_eq!(
            store.board_history_status(board)?.undo_count,
            if committed { 2 } else { 1 }
        );
        let revision = if committed { 2 } else { 1 };
        let bounds = store
            .board_spatial_extent(board, revision)?
            .bounds
            .ok_or("missing recovered extent")?;
        assert_eq!(
            bounds.min_x.to_bits(),
            (if committed { 700.0_f64 } else { 10.0_f64 }).to_bits()
        );
        assert_eq!(
            bounds.max_x.to_bits(),
            (if committed { 1020.0_f64 } else { 330.0_f64 }).to_bits()
        );
        assert_eq!(
            store
                .connection
                .query_row("SELECT rtreecheck('board_spatial_index')", [], |r| r
                    .get::<_, String>(0))?,
            "ok"
        );
        let receipt = store.apply_board_operation(
            board,
            1,
            operation,
            &BoardCommand::EditNodes {
                mutations: vec![BoardNodeMutation::Transform {
                    id: node,
                    transform: transform(700.0)?,
                }],
            },
            3,
        )?;
        assert_eq!(receipt.replayed, committed);
        assert_eq!(receipt.committed_revision, 2);
        assert_eq!(store.board_document(board)?.revision, 2);
        store.quick_check()?;
    }
    Ok(())
}

#[test]
fn nil_deserialized_node_capability_and_excessive_depth_are_rejected() -> TestResult {
    assert!(serde_json::from_str::<BoardNodeId>(&format!("\"{}\"", Uuid::nil())).is_err());
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let mut parent = None;
    let mut mutations = Vec::new();
    for _ in 0..64 {
        let id = BoardNodeId::new(Uuid::new_v4())?;
        mutations.push(BoardNodeMutation::AddGroup {
            id,
            parent,
            transform: transform(0.0)?,
        });
        parent = Some(id);
    }
    apply(&mut store, board, &BoardCommand::EditNodes { mutations })?;
    let before = store.board_document(board)?;
    assert!(matches!(
        apply(
            &mut store,
            board,
            &BoardCommand::EditNodes {
                mutations: vec![BoardNodeMutation::AddNote {
                    id: BoardNodeId::new(Uuid::new_v4())?,
                    parent,
                    text: "Too deep".into(),
                    transform: transform(0.0)?
                }]
            }
        ),
        Err(CatalogError::BoardOperationLimit)
    ));
    assert_eq!(store.board_document(board)?, before);
    Ok(())
}
#[test]
fn malformed_history_payload_never_partially_restores_a_document() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let node = BoardNodeId::new(Uuid::new_v4())?;
    let operation = Uuid::new_v4();
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddNote {
                id: node,
                parent: None,
                text: "Kept".into(),
                transform: transform(10.0)?,
            }],
        },
    )?;
    store.connection.execute("UPDATE board_history SET before_json='{\"header\":{\"name\":\"Incorrect partial name\",\"deleted_at\":null},\"nodes\":[{\"id\":\"00000000-0000-0000-0000-000000000000\",\"state\":null}]}' WHERE board_id=?1",[board])?;
    let before = store.board_document(board)?;
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    let history = store.board_history_status(board)?;
    assert!(
        store
            .apply_board_operation(board, before.revision, operation, &BoardCommand::Undo, 1)
            .is_err()
    );
    assert_eq!(store.board_document(board)?, before);
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, nodes);
    assert_eq!(store.board_history_status(board)?, history);
    let receipt: bool = store.connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM board_operation_receipts WHERE operation_id=?1)",
        [operation],
        |r| r.get(0),
    )?;
    assert!(!receipt);
    Ok(())
}
#[test]
fn composition_removal_and_document_delete_do_not_modify_an_original_file() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("image.png");
    let original = b"owned synthetic original file";
    std::fs::write(&path, original)?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let (asset, location) = source(&store, folder.path())?;
    let node = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddAsset {
                id: node,
                asset_id: asset,
                location_key: location,
                parent: None,
                transform: transform(10.0)?,
            }],
        },
    )?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove { id: node }],
        },
    )?;
    apply(&mut store, board, &BoardCommand::SetDeleted { deleted: true })?;
    assert_eq!(std::fs::read(&path)?, original);
    apply(&mut store, board, &BoardCommand::Undo)?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(std::fs::read(&path)?, original);
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes.len(), 1);
    Ok(())
}

#[test]
fn encoded_history_byte_budget_prunes_old_entries_without_losing_current_notes() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let ids = (0..96)
        .map(|_| BoardNodeId::new(Uuid::new_v4()))
        .collect::<Result<Vec<_>, _>>()?;
    let mutations = ids
        .iter()
        .map(|id| {
            Ok(BoardNodeMutation::AddNote {
                id: *id,
                parent: None,
                text: "a".repeat(8192),
                transform: transform(0.0)?,
            })
        })
        .collect::<Result<Vec<_>, CatalogError>>()?;
    apply(&mut store, board, &BoardCommand::EditNodes { mutations })?;
    for index in 0..24 {
        let text = if index % 2 == 0 {
            "b".repeat(8192)
        } else {
            "a".repeat(8192)
        };
        apply(
            &mut store,
            board,
            &BoardCommand::EditNodes {
                mutations: ids
                    .iter()
                    .map(|id| BoardNodeMutation::SetNote {
                        id: *id,
                        text: text.clone(),
                    })
                    .collect(),
            },
        )?;
    }
    let bytes: i64 = store.connection.query_row(
        "SELECT SUM(byte_count) FROM board_history WHERE board_id=?1",
        [board],
        |row| row.get(0),
    )?;
    assert!(bytes <= MAX_HISTORY_BYTES);
    assert!(store.board_history_status(board)?.undo_count < 25);
    let page = store.board_nodes_page(board, None, 256)?;
    assert_eq!(page.nodes.len(), 96);
    assert!(
        page.nodes
            .iter()
            .all(|node| node.text.as_deref() == Some(&"a".repeat(8192)))
    );
    Ok(())
}

#[test]
fn semantic_append_is_atomic_nonoverlapping_multi_source_and_replayable() -> TestResult {
    let first_source = tempfile::tempdir()?;
    let second_source = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let (a, l) = source(&store, first_source.path())?;
    let (b, m) = source(&store, second_source.path())?;
    let asset = |asset_id, location_key| -> Result<super::super::BoardAppendAsset, CatalogError> {
        Ok(super::super::BoardAppendAsset {
            id: BoardNodeId::new(Uuid::new_v4())?,
            asset_id,
            location_key,
        })
    };
    let command = BoardCommand::AppendAssets {
        assets: vec![asset(a, l)?, asset(b, m)?],
    };
    let op = Uuid::new_v4();
    store.apply_board_operation(board, 0, op, &command, 2)?;
    assert!(store.apply_board_operation(board, 0, op, &command, 3)?.replayed);
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    assert_eq!(nodes.len(), 2);
    assert!(
        nodes[0].transform.rect.x + nodes[0].transform.rect.width <= nodes[1].transform.rect.x
            || nodes[1].transform.rect.x + nodes[1].transform.rect.width <= nodes[0].transform.rect.x
    );
    let bottom = nodes
        .iter()
        .map(|n| n.transform.rect.y + n.transform.rect.height)
        .fold(0.0, f64::max);
    apply(
        &mut store,
        board,
        &BoardCommand::AppendAssets {
            assets: vec![asset(a, l)?],
        },
    )?;
    assert!(
        store
            .board_nodes_page(board, None, 256)?
            .nodes
            .iter()
            .any(|n| n.transform.rect.y > bottom)
    );
    apply(&mut store, board, &BoardCommand::Undo)?;
    let (doc, history, count) = store.board_document_status(board)?;
    assert_eq!(doc.revision, history.revision);
    assert_eq!(count, 2);
    assert_eq!(history.redo_count, 1);
    apply(&mut store, board, &BoardCommand::Redo)?;
    let revision = store.board_document(board)?.revision;
    assert!(
        apply(
            &mut store,
            board,
            &BoardCommand::AppendAssets {
                assets: vec![asset(a, l)?, asset(b, l)?]
            }
        )
        .is_err()
    );
    assert_eq!(store.board_document(board)?.revision, revision);
    assert_eq!(store.board_document_status(board)?.2, 3);
    store.quick_check()?;
    Ok(())
}
