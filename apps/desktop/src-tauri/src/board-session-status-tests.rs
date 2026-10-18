use super::*;
use crate::{
    board_session_tracking::CaptureStamp,
    board_write_registry::session::{Draft, ReservationKind},
    native_admission::WritePermit,
};
use catalog_store::{
    BoardCamera, BoardCommand, BoardSelectionToken, CatalogStore, ViewerSessionBoardCheckpoint,
    ViewerSessionCameraMode, ViewerSessionDestination,
};
use std::sync::Arc;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn fixture() -> Result<(Arc<BoardWriteRegistry>, CatalogStore, Draft, Current), Box<dyn std::error::Error>> {
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut store = CatalogStore::open_in_memory(false)?;
    let current = Current {
        board_id: Uuid::new_v4(),
        installation_id: Uuid::new_v4(),
        modified: true,
    };
    store.apply_board_operation(
        current.board_id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Status fixture".into(),
        },
        1,
    )?;
    let draft = Draft {
        destination: ViewerSessionDestination::Board {
            id: current.board_id,
            selection: BoardSelectionToken::default(),
            active: None,
        },
        board: Some(ViewerSessionBoardCheckpoint {
            camera_mode: ViewerSessionCameraMode::Document,
            expected_revision: 0,
            camera: BoardCamera::new(0.0, 0.0, 0.0)?,
        }),
        saved_at_ms: 2,
        activation_id: None,
        capture_stamp: Some(CaptureStamp {
            installation: current.installation_id,
            sequence: 42,
        }),
    };
    Ok((registry, store, draft, current))
}

fn permit(registry: &Arc<BoardWriteRegistry>) -> Result<WritePermit, String> {
    registry.admission.activity().map(WritePermit::Activity)
}

#[test]
fn no_owner_is_not_a_confirmation_and_later_changes_remain_modified() -> TestResult {
    let (registry, mut store, draft, current) = fixture()?;
    assert_eq!(registry.session_status(None)?.value.state, State::Idle);
    assert_eq!(
        registry.session_status(Some(current))?.value.state,
        State::Modified
    );
    let mut operation = registry.admit_session(draft, permit(&registry)?)?;
    operation.apply(&mut store)?;
    let acknowledged = Current {
        modified: false,
        ..current
    };
    // Host acknowledgement can precede the journal transition; this interval is still Saving.
    assert_eq!(
        registry.session_status(Some(acknowledged))?.value.state,
        State::Saving
    );
    operation.acknowledge(|_, _| Ok(()))?;
    assert_eq!(
        registry.session_status(Some(current))?.value.state,
        State::Modified
    );
    let saved = registry.session_status(Some(acknowledged))?;
    assert_eq!(saved.value.state, State::Saved);
    assert!(saved.value.action.is_none());
    assert_eq!(registry.session_status(Some(acknowledged))?, saved);
    Ok(())
}

#[test]
fn unconfirmed_dominates_clean_host_and_offers_exact_owner() -> TestResult {
    let (registry, _, draft, mut current) = fixture()?;
    let operation = registry.admit_session(draft, permit(&registry)?)?;
    let target = operation.action_capture()?.target;
    drop(operation);
    current.modified = false;
    let snapshot = registry.session_status(Some(current))?;
    assert_eq!(snapshot.value.state, State::Unconfirmed);
    assert_eq!(
        snapshot.value.action,
        Some(action::Request {
            kind: action::Kind::Retry,
            target
        })
    );
    assert_eq!(snapshot.value.attempt.target, Some(target));
    // Retry is the retained write's identity, even if the host has left that installation.
    assert_eq!(registry.session_status(None)?.value.action, snapshot.value.action);
    Ok(())
}

#[test]
fn retained_failure_survives_preparation_and_new_uncertain_owner_takes_retry_priority() -> TestResult {
    let (registry, mut store, mut draft, current) = fixture()?;
    draft.board.as_mut().ok_or("board")?.expected_revision = 12;
    let mut operation = registry.admit_session(draft.clone(), permit(&registry)?)?;
    let original = operation.action_capture()?.target;
    assert_eq!(
        operation.apply(&mut store),
        Err(WriteFailure::Rejected("revision"))
    );
    drop(operation);
    let failed = registry.session_status(Some(current))?;
    assert_eq!(failed.value.state, State::RecoveryRequired);
    assert_eq!(
        failed.value.action,
        Some(action::Request {
            kind: action::Kind::Recover,
            target: original
        })
    );
    let reservation = registry.reserve_session(ReservationKind::Document, permit(&registry)?)?;
    let preparing = registry.session_status(Some(current))?;
    assert_eq!(preparing.value.state, State::Saving);
    assert!(preparing.value.attempt.target.is_none());
    assert!(preparing.value.action.is_none());
    assert_eq!(preparing.value.failure, failed.value.failure);
    drop(reservation);
    assert_eq!(
        registry.session_status(Some(current))?.value.action,
        failed.value.action
    );
    draft.board.as_mut().ok_or("board")?.expected_revision = 0;
    let retry = registry.admit_session(draft, permit(&registry)?)?;
    let new_target = retry.action_capture()?.target;
    assert_ne!(original, new_target);
    assert_eq!(
        registry.session_status(Some(current))?.value.failure,
        failed.value.failure
    );
    drop(retry);
    let uncertain = registry.session_status(Some(current))?;
    assert_eq!(uncertain.value.state, State::Unconfirmed);
    assert_eq!(uncertain.value.failure, failed.value.failure);
    assert_eq!(
        uncertain.value.action,
        Some(action::Request {
            kind: action::Kind::Retry,
            target: new_target
        })
    );
    let action::Retry::Write(mut retry) = registry.retry_session(new_target, permit(&registry)?)? else {
        return Err("expected retained write".into());
    };
    retry.apply(&mut store)?;
    retry.acknowledge(|_, _| Ok(()))?;
    let confirmed = registry.session_status(Some(current))?;
    assert!(confirmed.value.failure.is_none());
    assert_eq!(confirmed.value.state, State::Modified);
    Ok(())
}

#[test]
fn recovery_requires_complete_original_identity_and_current_installation() -> TestResult {
    for known in [false, true] {
        let (registry, _, _, current) = fixture()?;
        registry
            .reserve_session(ReservationKind::View, permit(&registry)?)?
            .preparation_failed(
                current.board_id,
                known.then_some(current.installation_id),
                None,
                "captureUnavailable",
            )?;
        let failed = registry.session_status(Some(current))?;
        assert_eq!(failed.value.action.is_some(), known);
        assert_eq!(failed.value.state, State::RecoveryRequired);
        for replacement in [
            None,
            Some(Current {
                installation_id: Uuid::new_v4(),
                ..current
            }),
            Some(Current {
                board_id: Uuid::new_v4(),
                ..current
            }),
        ] {
            let status = registry.session_status(replacement)?;
            assert!(status.value.action.is_none());
            assert_eq!(status.value.failure, failed.value.failure);
            assert_eq!(status.value.state, State::RecoveryRequired);
        }
    }
    Ok(())
}

#[test]
fn wire_contains_no_capture_counter_and_sequence_is_exact_and_shared() -> TestResult {
    let (registry, _, _, current) = fixture()?;
    registry.state.lock().map_err(|_| "lock")?.session_status.sequence = 9_007_199_254_740_991;
    let read = registry.session_status(Some(current))?;
    assert_eq!(read.sequence, "9007199254740992");
    let observed = registry.session_status(Some(current))?;
    assert_eq!(read, observed);
    let value = serde_json::to_value(&read)?;
    assert_eq!(value["sequence"], "9007199254740992");
    assert_eq!(value["state"], "modified");
    assert!(value.get("capturedSequence").is_none());
    assert_eq!(value["current"].as_object().ok_or("current")?.len(), 3);
    let next = registry.session_status(Some(Current {
        modified: false,
        ..current
    }))?;
    assert_eq!(next.sequence, "9007199254740993");
    Ok(())
}

#[test]
fn sequence_exhaustion_is_permanent_and_cannot_return_a_previous_saved_status() -> TestResult {
    let (registry, _, _, current) = fixture()?;
    registry.session_status(Some(Current {
        modified: false,
        ..current
    }))?;
    registry.state.lock().map_err(|_| "lock")?.session_status.sequence = u64::MAX;
    assert_eq!(
        registry.session_status(Some(current)),
        Err(WriteFailure::Unavailable)
    );
    assert_eq!(
        registry.session_status(Some(Current {
            modified: false,
            ..current
        })),
        Err(WriteFailure::Unavailable)
    );
    Ok(())
}
