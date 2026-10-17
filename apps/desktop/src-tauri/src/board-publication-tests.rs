use super::*;
use catalog_store::{BoardCamera, BoardCommand, CatalogStore};
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn listener_snapshot_prefers_active_context_over_a_delayed_other_board_notice() -> TestResult {
    let (old, receipt) = receipt()?;
    let state = BoardPublicationState::default();
    let departed = CameraPublication::new(old, 0, receipt, None)?;
    state.record(departed.clone())?;
    let current = crate::viewport_board_runtime::BoardContext {
        id: Uuid::new_v4(),
        revision: 9,
        scope_generation: 12,
    };
    let snapshot = state
        .snapshot(Some(current), Some((3_003, None)))?
        .ok_or("missing active snapshot")?;
    assert_eq!(snapshot.board_id, current.id);
    assert_eq!(snapshot.previous_revision, 9);
    assert_eq!(snapshot.revision, 9);
    assert_eq!(snapshot.selection.map(|s| s.selected_count), Some(3_003));
    assert_eq!(state.snapshot(None, None)?, Some(departed));
    Ok(())
}

#[test]
fn failed_delivery_keeps_the_committed_receipt_until_exact_retry_publishes_it() -> TestResult {
    use crate::board_write_registry::{BoardWriteRegistry, BoardWriteRequest, WriteOrigin};
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Fixture".into(),
        },
        1,
    )?;
    let registry = std::sync::Arc::new(BoardWriteRegistry::default());
    let state = BoardPublicationState::default();
    let request = BoardWriteRequest {
        board_id: board,
        expected_revision: 0,
        operation_id: Uuid::new_v4(),
        command: BoardCommand::SaveCamera {
            camera: BoardCamera::new(30.0, 40.0, 1.0)?,
        },
    };
    let origin = WriteOrigin::Camera { scope_generation: 1 };
    let mut operation = registry.admit(request.clone(), origin)?;
    let receipt = operation.apply_camera(&mut store, 2)?;
    let notice = state.record(CameraPublication::new(board, 0, receipt, None)?)?;
    assert!(finish_publication(operation, notice, |_| Err("delivery failed".into())).is_err());
    assert!(registry.contains(board, request.operation_id)?);
    let (retained, _) = registry.pending_camera(board)?.ok_or("missing original camera")?;
    assert_eq!(retained.operation_id, request.operation_id);
    assert_eq!(retained.expected_revision, 0);
    assert_eq!(state.latest()?.ok_or("missing recovery snapshot")?.revision, 1);
    let mut retry = registry.admit(retained, origin)?;
    assert_eq!(retry.apply_camera(&mut store, 3)?, receipt);
    let mut delivered = false;
    finish_publication(retry, state.latest()?, |_| {
        delivered = true;
        Ok(())
    })?;
    assert!(delivered);
    assert!(!registry.contains(board, request.operation_id)?);
    assert_eq!(store.board_document(board)?.revision, 1);
    Ok(())
}

pub(super) fn receipt() -> Result<(Uuid, CameraWriteReceipt), Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open_in_memory(false)?;
    let id = Uuid::new_v4();
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Fixture".into(),
        },
        1,
    )?;
    let receipt = store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::SaveCamera {
            camera: BoardCamera::new(100.0, 80.0, 2.0)?,
        },
        2,
    )?;
    Ok((
        id,
        CameraWriteReceipt {
            revision: receipt.current_revision,
            proof: receipt.camera_revision,
        },
    ))
}
#[test]
fn camera_publication_contains_only_the_verified_revision_and_selection_summary() -> TestResult {
    let (id, receipt) = receipt()?;
    let active = Uuid::new_v4();
    let notice = CameraPublication::new(id, 0, receipt, Some((100_000, Some(active))))?;
    assert_eq!(
        serde_json::to_value(&notice)?,
        serde_json::json!({
            "boardId":id,"previousRevision":0,"revision":1,
            "selection":{"boardId":id,"revision":1,"selectedCount":100_000,"activeNodeId":active}
        })
    );
    let unchanged = CameraPublication::new(
        id,
        1,
        CameraWriteReceipt {
            revision: 1,
            proof: None,
        },
        Some((0, Some(active))),
    )?;
    assert_eq!(unchanged.selection.and_then(|s| s.active_node_id), None);
    Ok(())
}
#[test]
fn camera_publication_rejects_unproven_or_foreign_steps_and_unsafe_wire_values() -> TestResult {
    let (id, receipt) = receipt()?;
    assert!(CameraPublication::new(Uuid::new_v4(), 0, receipt, None).is_err());
    assert!(
        CameraPublication::new(
            id,
            1,
            CameraWriteReceipt {
                revision: 0,
                proof: None
            },
            None
        )
        .is_err()
    );
    assert!(
        CameraPublication::new(
            id,
            0,
            CameraWriteReceipt {
                revision: 2,
                proof: None
            },
            None
        )
        .is_err()
    );
    assert!(
        CameraPublication::new(
            id,
            MAX_JS_INTEGER + 1,
            CameraWriteReceipt {
                revision: MAX_JS_INTEGER + 1,
                proof: None
            },
            None
        )
        .is_err()
    );
    assert!(CameraPublication::new(id, 0, receipt, Some((100_001, None))).is_err());
    assert!(CameraPublication::new(id, 0, receipt, Some((1, Some(Uuid::nil())))).is_err());
    Ok(())
}
#[test]
fn listener_snapshot_retains_the_newest_same_board_receipt_and_bounds_storage_to_one_notice() -> TestResult {
    let (id, receipt) = receipt()?;
    let state = BoardPublicationState::default();
    assert!(state.latest()?.is_none());
    let notice = CameraPublication::new(id, 0, receipt, None)?;
    state.record(notice.clone())?;
    let old = CameraPublication::new(
        id,
        0,
        CameraWriteReceipt {
            revision: 0,
            proof: None,
        },
        None,
    )?;
    assert!(state.record(old)?.is_none());
    assert_eq!(state.latest()?, Some(notice));
    let other = CameraPublication::new(
        Uuid::new_v4(),
        0,
        CameraWriteReceipt {
            revision: 0,
            proof: None,
        },
        None,
    )?;
    state.record(other.clone())?;
    assert_eq!(state.latest()?, Some(other));
    Ok(())
}
