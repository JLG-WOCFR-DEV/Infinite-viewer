use super::*;
use crate::board_write_registry::{BoardWriteRequest, WriteOrigin};
use catalog_store::{
    BoardCamera, BoardCommand, BoardSelectionToken, ViewerSessionRead, ViewerSessionRestoredDestination,
};
use std::time::Duration;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[path = "board-session-ordering-tests.rs"]
mod ordering;

fn permit(registry: &Arc<BoardWriteRegistry>) -> Result<WritePermit, String> {
    registry.admission.activity().map(WritePermit::Activity)
}
fn fixture() -> Result<(CatalogStore, Draft), Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open_in_memory(false)?;
    let id = Uuid::new_v4();
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Checkpoint".into(),
        },
        1,
    )?;
    Ok((
        store,
        Draft {
            destination: ViewerSessionDestination::Board {
                id,
                selection: BoardSelectionToken::all(),
                active: None,
            },
            board: Some(ViewerSessionBoardCheckpoint {
                camera_mode: catalog_store::ViewerSessionCameraMode::Document,
                expected_revision: 0,
                camera: BoardCamera::new(100.5, -200.25, 3.0)?,
            }),
            activation_id: None,
            capture_stamp: None,
            saved_at_ms: 42,
        },
    ))
}
fn create() -> BoardWriteRequest {
    BoardWriteRequest {
        board_id: Uuid::new_v4(),
        expected_revision: 0,
        operation_id: Uuid::new_v4(),
        command: BoardCommand::CreateDocument { name: "Other".into() },
    }
}
fn board_id(draft: &Draft) -> Result<Uuid, &'static str> {
    if let ViewerSessionDestination::Board { id, .. } = draft.destination {
        Ok(id)
    } else {
        Err("missing board")
    }
}

#[test]
fn session_excludes_every_writer_and_destination_until_publication() -> TestResult {
    let (mut store, draft) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut first = registry.admit_session(draft.clone(), permit(&registry)?)?;
    for origin in [
        WriteOrigin::Document,
        WriteOrigin::Gesture,
        WriteOrigin::Camera { scope_generation: 8 },
    ] {
        assert!(matches!(
            registry.admit(create(), origin),
            Err(WriteFailure::Pending)
        ));
    }
    assert!(matches!(
        registry.resume_session(permit(&registry)?),
        Err(WriteFailure::Pending)
    ));
    first.apply(&mut store)?;
    assert!(first.acknowledge(|_, _| Err("lost publication".into())).is_err());
    for destination in [
        ViewerSessionDestination::None,
        ViewerSessionDestination::Sources,
        draft.destination.clone(),
    ] {
        let board = matches!(destination, ViewerSessionDestination::Board { .. })
            .then_some(draft.board)
            .flatten();
        assert!(matches!(
            registry.admit_session(
                Draft {
                    destination,
                    board,
                    ..draft.clone()
                },
                permit(&registry)?
            ),
            Err(WriteFailure::Pending)
        ));
    }
    let mut retry = registry
        .resume_session(permit(&registry)?)?
        .ok_or("missing checkpoint")?;
    assert!(retry.apply(&mut store)?.replayed);
    retry.acknowledge(|_, _| {
        // Publication must not run while the registry metadata is locked.
        assert!(matches!(
            registry.admit(create(), WriteOrigin::Document),
            Err(WriteFailure::Pending)
        ));
        Ok(())
    })?;
    registry.admit(create(), WriteOrigin::Document)?.finish()?;
    assert!(registry.resume_session(permit(&registry)?)?.is_none());
    Ok(())
}

#[test]
fn content_winner_and_retained_content_always_precede_global_checkpoint() -> TestResult {
    let (_store, draft) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create();
    let writer = registry.admit(request.clone(), WriteOrigin::Document)?;
    assert!(matches!(
        registry.admit_session(draft.clone(), permit(&registry)?),
        Err(WriteFailure::Pending)
    ));
    drop(writer);
    assert!(matches!(
        registry.admit_session(draft.clone(), permit(&registry)?),
        Err(WriteFailure::Pending)
    ));
    registry.admit(request, WriteOrigin::Document)?.finish()?;
    drop(registry.admit_session(draft, permit(&registry)?)?);
    Ok(())
}

#[test]
fn lost_commit_reply_reuses_every_field_and_preserves_history() -> TestResult {
    let (mut store, draft) = fixture()?;
    let id = board_id(&draft)?;
    let history = store.board_history_status(id)?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut first = registry.admit_session(draft, permit(&registry)?)?;
    assert_eq!(
        first.apply_with(&mut store, |store, checkpoint| {
            store.checkpoint_viewer_session(checkpoint)?;
            Err(CatalogError::Sqlite(rusqlite::Error::ExecuteReturnedResults))
        }),
        Err(WriteFailure::Unconfirmed)
    );
    let exact = serde_json::to_vec(first.checkpoint.as_ref().ok_or("missing envelope")?.as_ref())?;
    drop(first);
    let mut retry = registry
        .resume_session(permit(&registry)?)?
        .ok_or("missing retry")?;
    let receipt = retry.apply(&mut store)?;
    assert!(receipt.replayed);
    assert_eq!(receipt.generation, 1);
    assert_eq!(receipt.current_revision, Some(1));
    retry.acknowledge(|checkpoint, receipt| {
        assert_eq!(serde_json::to_vec(checkpoint).map_err(|e| e.to_string())?, exact);
        assert_eq!(checkpoint.saved_at_ms, 42);
        assert!(receipt.camera_revision.is_some());
        Ok(())
    })?;
    assert_eq!(store.board_document(id)?.revision, 1);
    let after = store.board_history_status(id)?;
    assert_eq!(
        (after.undo_count, after.redo_count),
        (history.undo_count, history.redo_count)
    );
    assert_eq!(store.reserve_viewer_session_generation()?, 2);
    Ok(())
}

#[test]
fn view_retry_retains_mode_and_keeps_the_original_content_envelope_applicable() -> TestResult {
    use crate::viewport_board_runtime::{BoardContext, BoardWindow};
    let (mut store, mut draft) = fixture()?;
    draft.board.as_mut().ok_or("board")?.camera_mode = catalog_store::ViewerSessionCameraMode::View;
    let id = board_id(&draft)?;
    let context = BoardContext {
        id,
        revision: 0,
        scope_generation: 7,
    };
    let mut window = BoardWindow::new(context);
    let request = BoardWriteRequest {
        board_id: id,
        expected_revision: context.revision,
        operation_id: Uuid::new_v4(),
        command: BoardCommand::Rename {
            name: "Prepared before autosave".into(),
        },
    };
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut first = registry.admit_session(draft, permit(&registry)?)?;
    assert_eq!(
        first.apply_with(&mut store, |store, checkpoint| {
            store.checkpoint_viewer_session(checkpoint)?;
            Err(CatalogError::Sqlite(rusqlite::Error::ExecuteReturnedResults))
        }),
        Err(WriteFailure::Unconfirmed)
    );
    let original = serde_json::to_vec(first.checkpoint.as_ref().ok_or("envelope")?.as_ref())?;
    drop(first);
    let mut retry = registry.resume_session(permit(&registry)?)?.ok_or("retry")?;
    let receipt = retry.apply(&mut store)?;
    assert!(receipt.replayed && receipt.camera_revision.is_none());
    assert_eq!(receipt.current_revision, Some(context.revision));
    assert!(
        retry
            .acknowledge(|checkpoint, receipt| {
                assert_eq!(
                    serde_json::to_vec(checkpoint).map_err(|e| e.to_string())?,
                    original
                );
                assert!(window.acknowledge_camera_revision(
                    context,
                    receipt.current_revision.ok_or("revision")?,
                    receipt.camera_revision
                ));
                Err("lost publication".into())
            })
            .is_err()
    );
    let mut retry = registry
        .resume_session(permit(&registry)?)?
        .ok_or("publication retry")?;
    assert!(retry.apply(&mut store)?.replayed);
    retry.acknowledge(|checkpoint, _| {
        assert_eq!(
            serde_json::to_vec(checkpoint).map_err(|e| e.to_string())?,
            original
        );
        Ok(())
    })?;
    assert_eq!(window.context, context);
    let document_write = registry.admit(request.clone(), WriteOrigin::Document)?;
    assert!(
        !store
            .apply_board_operation(
                request.board_id,
                request.expected_revision,
                request.operation_id,
                &request.command,
                43
            )?
            .replayed
    );
    document_write.finish()?;
    assert_eq!(store.board_document(id)?.revision, context.revision + 1);
    assert_eq!(store.reserve_viewer_session_generation()?, 2);
    Ok(())
}

#[test]
fn prewrite_reservation_gap_does_not_allocate_a_new_envelope_on_retry() -> TestResult {
    let (mut store, draft) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut first = registry.admit_session(draft, permit(&registry)?)?;
    let reserved = first.prepare(&mut store)?;
    assert_eq!(
        store.reserve_viewer_session_generation()?,
        reserved.generation + 1
    );
    drop(first);
    let mut retry = registry
        .resume_session(permit(&registry)?)?
        .ok_or("missing retry")?;
    let receipt = retry.apply(&mut store)?;
    assert_eq!(receipt.generation, reserved.generation);
    assert!(!receipt.replayed);
    retry.acknowledge(|_, _| Ok(()))?;
    Ok(())
}

#[test]
fn definitive_first_rejection_releases_but_unknown_result_never_rebases() -> TestResult {
    let (mut store, mut draft) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    draft.board.as_mut().ok_or("missing camera")?.expected_revision = 9;
    let mut first = registry.admit_session(draft.clone(), permit(&registry)?)?;
    assert_eq!(first.apply(&mut store), Err(WriteFailure::Rejected("revision")));
    assert!(registry.resume_session(permit(&registry)?)?.is_none());
    let other = registry.admit(create(), WriteOrigin::Document)?;
    assert_eq!(first.apply(&mut store), Err(WriteFailure::Unavailable));
    drop(first);
    other.finish()?;
    draft.board.as_mut().ok_or("missing camera")?.expected_revision = 0;
    let mut first = registry.admit_session(draft.clone(), permit(&registry)?)?;
    assert_eq!(
        first.apply_with(&mut store, |_, _| Err(CatalogError::Sqlite(
            rusqlite::Error::ExecuteReturnedResults
        ))),
        Err(WriteFailure::Unconfirmed)
    );
    drop(first);
    store.apply_board_operation(
        board_id(&draft)?,
        0,
        Uuid::new_v4(),
        &BoardCommand::Rename {
            name: "External writer".into(),
        },
        3,
    )?;
    let mut retry = registry
        .resume_session(permit(&registry)?)?
        .ok_or("missing retry")?;
    assert_eq!(retry.apply(&mut store), Err(WriteFailure::Unconfirmed));
    drop(retry);
    assert!(matches!(
        registry.admit(create(), WriteOrigin::Document),
        Err(WriteFailure::Pending)
    ));
    Ok(())
}

#[test]
fn newer_durable_destination_cannot_be_overwritten_by_cached_receipt() -> TestResult {
    let (mut store, draft) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut first = registry.admit_session(draft, permit(&registry)?)?;
    first.apply(&mut store)?;
    drop(first);
    let newer = ViewerSessionCheckpoint {
        generation: store.reserve_viewer_session_generation()?,
        destination: ViewerSessionDestination::Sources,
        board: None,
        saved_at_ms: 100,
    };
    store.checkpoint_viewer_session(&newer)?;
    let mut retry = registry
        .resume_session(permit(&registry)?)?
        .ok_or("missing retry")?;
    assert_eq!(retry.apply(&mut store), Err(WriteFailure::Unconfirmed));
    let mut published = false;
    assert!(
        retry
            .acknowledge(|_, _| {
                published = true;
                Ok(())
            })
            .is_err()
    );
    assert!(!published);
    assert!(matches!(
        registry.admit(create(), WriteOrigin::Document),
        Err(WriteFailure::Pending)
    ));
    let ViewerSessionRead::Ready(saved) = store.read_viewer_session()? else {
        return Err("no session".into());
    };
    assert!(matches!(
        saved.destination,
        ViewerSessionRestoredDestination::Sources
    ));
    assert_eq!(saved.generation, newer.generation);
    Ok(())
}

fn unavailable_active(
    store: &mut CatalogStore,
    id: Uuid,
    hidden: bool,
) -> Result<catalog_store::BoardNodeId, CatalogError> {
    use catalog_store::{BoardNodeId, BoardNodeMutation, BoardTransform, CanvasRect};
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let active = BoardNodeId::new(Uuid::new_v4())?;
    let transform = BoardTransform {
        rect: CanvasRect::new(0.0, 0.0, 20.0, 10.0)?,
        rotation_degrees: 0.0,
        crop: None,
    };
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::AddGroup {
                    id: group,
                    parent: None,
                    transform,
                },
                BoardNodeMutation::AddNote {
                    id: active,
                    parent: Some(group),
                    transform,
                    text: "Synthetic".into(),
                },
            ],
        },
        2,
    )?;
    let mutation = if hidden {
        BoardNodeMutation::SetFlags {
            id: group,
            locked: false,
            collapsed: true,
        }
    } else {
        BoardNodeMutation::Remove { id: active }
    };
    store.apply_board_operation(
        id,
        1,
        Uuid::new_v4(),
        &BoardCommand::EditNodes {
            mutations: vec![mutation],
        },
        3,
    )?;
    Ok(active)
}

#[test]
fn active_normalization_preserves_predicate_and_exact_retry_after_visibility_changes() -> TestResult {
    for hidden in [false, true] {
        let (mut store, mut draft) = fixture()?;
        let id = board_id(&draft)?;
        let active = unavailable_active(&mut store, id, hidden)?;
        let mut selection = BoardSelectionToken::default();
        selection.point(Some(active), true)?;
        draft.destination = ViewerSessionDestination::Board {
            id,
            selection: selection.clone(),
            active: Some(active),
        };
        draft.board.as_mut().ok_or("missing board")?.expected_revision = 2;
        let registry = Arc::new(BoardWriteRegistry::default());
        let mut first = registry.admit_session(draft, permit(&registry)?)?;
        assert_eq!(
            first.apply_with(&mut store, |store, checkpoint| {
                store.checkpoint_viewer_session(checkpoint)?;
                Err(CatalogError::Sqlite(rusqlite::Error::ExecuteReturnedResults))
            }),
            Err(WriteFailure::Unconfirmed)
        );
        let checkpoint = first.checkpoint.as_ref().ok_or("no envelope")?;
        assert_eq!(
            checkpoint.destination,
            ViewerSessionDestination::Board {
                id,
                selection: selection.clone(),
                active: None
            }
        );
        let exact = serde_json::to_vec(checkpoint.as_ref())?;
        drop(first);
        let ViewerSessionRead::Ready(saved) = store.read_viewer_session()? else {
            return Err("no saved session".into());
        };
        let ViewerSessionRestoredDestination::Board(saved) = saved.destination else {
            return Err("no board".into());
        };
        assert_eq!(saved.selection.token, selection);
        assert_eq!(saved.selection.snapshot.count, 0);
        assert!(saved.selection.active.is_none());
        store.apply_board_operation(id, 3, Uuid::new_v4(), &BoardCommand::Undo, 4)?;
        assert_eq!(
            store.board_selection_active(id, 4, &selection, Some(active))?,
            Some(active)
        );
        let mut retry = registry.resume_session(permit(&registry)?)?.ok_or("no retry")?;
        let receipt = retry.apply(&mut store)?;
        assert!(receipt.replayed);
        assert_eq!(receipt.current_revision, Some(4));
        assert_eq!(receipt.committed_revision, Some(3));
        retry.acknowledge(|checkpoint, _| {
            assert_eq!(serde_json::to_vec(checkpoint).map_err(|e| e.to_string())?, exact);
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn active_hint_cannot_weaken_strict_selection_validation() -> TestResult {
    use catalog_store::{BoardNodeId, BoardNodeMutation, BoardTransform, CanvasRect};
    let (mut store, mut draft) = fixture()?;
    let id = board_id(&draft)?;
    let active = BoardNodeId::new(Uuid::new_v4())?;
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddNote {
                id: active,
                parent: None,
                text: "Synthetic".into(),
                transform: BoardTransform {
                    rect: CanvasRect::new(0.0, 0.0, 20.0, 10.0)?,
                    rotation_degrees: 0.0,
                    crop: None,
                },
            }],
        },
        2,
    )?;
    draft.board.as_mut().ok_or("missing camera")?.expected_revision = 1;
    draft.destination = ViewerSessionDestination::Board {
        id,
        selection: BoardSelectionToken::default(),
        active: Some(active),
    };
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut first = registry.admit_session(draft.clone(), permit(&registry)?)?;
    first.apply(&mut store)?;
    first.acknowledge(|checkpoint, _| {
        assert!(matches!(
            checkpoint.destination,
            ViewerSessionDestination::Board { active: None, .. }
        ));
        Ok(())
    })?;
    let mut selection = BoardSelectionToken::all();
    let foreign = BoardNodeId::new(Uuid::new_v4())?;
    selection.point(Some(foreign), true)?;
    draft.destination = ViewerSessionDestination::Board {
        id,
        selection,
        active: Some(foreign),
    };
    draft.board.as_mut().ok_or("missing camera")?.expected_revision = 2;
    let mut invalid = registry.admit_session(draft, permit(&registry)?)?;
    assert!(matches!(
        invalid.apply(&mut store),
        Err(WriteFailure::Rejected("invalidRequest"))
    ));
    assert_eq!(store.board_document(id)?.revision, 2);
    assert!(registry.resume_session(permit(&registry)?)?.is_none());
    Ok(())
}

#[test]
fn same_camera_and_non_board_destinations_do_not_advance_document_revision() -> TestResult {
    let (mut store, mut draft) = fixture()?;
    let id = board_id(&draft)?;
    draft.board.as_mut().ok_or("missing camera")?.camera = store.board_document(id)?.camera;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut first = registry.admit_session(draft.clone(), permit(&registry)?)?;
    let receipt = first.apply(&mut store)?;
    assert_eq!(receipt.current_revision, Some(0));
    assert!(receipt.camera_revision.is_none());
    first.acknowledge(|_, _| Ok(()))?;
    for destination in [ViewerSessionDestination::Sources, ViewerSessionDestination::None] {
        let mut write = registry.admit_session(
            Draft {
                destination,
                board: None,
                activation_id: None,
                capture_stamp: None,
                saved_at_ms: 43,
            },
            permit(&registry)?,
        )?;
        assert!(write.apply(&mut store)?.current_revision.is_none());
        write.acknowledge(|_, _| Ok(()))?;
    }
    assert_eq!(store.board_document(id)?.revision, 0);
    Ok(())
}

#[tokio::test]
async fn cancelled_waiter_keeps_producer_and_close_barrier_until_acknowledged() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let draft = Draft {
        destination: ViewerSessionDestination::None,
        board: None,
        activation_id: None,
        capture_stamp: None,
        saved_at_ms: 1,
    };
    let operation = registry.admit_session(draft, permit(&registry)?)?;
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let waiter = tokio::spawn(async move {
        operation
            .spawn(move |mut operation| {
                let result = (|| -> Result<(), String> {
                    let mut store = CatalogStore::open_in_memory(false).map_err(|e| e.to_string())?;
                    operation.apply(&mut store).map_err(|e| e.to_string())?;
                    entered_tx.send(()).map_err(|()| "lost observer")?;
                    release_rx
                        .recv_timeout(Duration::from_secs(10))
                        .map_err(|e| e.to_string())?;
                    operation.acknowledge(|_, _| Ok(()))
                })();
                let _ = done_tx.send(result);
            })
            .await
    });
    tokio::time::timeout(Duration::from_secs(10), entered_rx).await??;
    waiter.abort();
    assert!(waiter.await.is_err_and(|e| e.is_cancelled()));
    let close = registry.admission.shutdown()?;
    assert!(close.drain(Duration::from_millis(10)).await.is_err());
    release_tx.send(())?;
    tokio::time::timeout(Duration::from_secs(10), done_rx).await???;
    let phase = close.drain(Duration::from_secs(1)).await?;
    assert!(registry.resume_session(WritePermit::Departure(phase))?.is_none());
    Ok(())
}

#[tokio::test]
async fn departure_reconciles_original_checkpoint_without_public_admission() -> TestResult {
    let (mut store, draft) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut first = registry.admit_session(draft, permit(&registry)?)?;
    first.apply(&mut store)?;
    drop(first);
    let departure = registry.admission.depart()?;
    let phase = departure.drain(Duration::from_secs(1)).await?;
    assert!(registry.admission.activity().is_err());
    let mut retry = registry
        .resume_session(WritePermit::Departure(phase))?
        .ok_or("missing retry")?;
    assert!(retry.apply(&mut store)?.replayed);
    retry.acknowledge(|_, _| Ok(()))?;
    Ok(())
}
