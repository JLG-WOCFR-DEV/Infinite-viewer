use super::*;
use crate::{
    board_write_registry::{BoardWriteRegistry, BoardWriteRequest, WriteOrigin, session::ReservationKind},
    native_admission::WritePermit,
};
use catalog_store::{
    BoardCamera, BoardCommand, BoardSelectionToken, CatalogStore, ViewerSessionBoardCheckpoint,
    ViewerSessionCameraMode,
};
use std::{sync::Arc, time::Duration};

type TestResult = Result<(), Box<dyn std::error::Error>>;
fn permit(registry: &Arc<BoardWriteRegistry>) -> Result<WritePermit, String> {
    registry.admission.activity().map(WritePermit::Activity)
}
fn fixture() -> Result<(CatalogStore, Draft, Uuid), Box<dyn std::error::Error>> {
    let id = Uuid::new_v4();
    let mut store = CatalogStore::open_in_memory(false)?;
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Session outcome".into(),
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
                camera_mode: ViewerSessionCameraMode::View,
                expected_revision: 0,
                camera: BoardCamera::new(1.0, 2.0, 0.0)?,
            }),
            saved_at_ms: 2,
            activation_id: None,
            capture_stamp: Some(CaptureStamp {
                installation: Uuid::new_v4(),
                sequence: 9,
            }),
        },
        id,
    ))
}

#[test]
fn status_sequences_and_capture_sequences_cross_ipc_exactly() -> TestResult {
    let (_, draft, id) = fixture()?;
    let mut journal = Journal {
        sequence: 9_007_199_254_740_991,
        ..Journal::default()
    };
    let owner = Uuid::new_v4();
    journal.begin(owner)?;
    journal.bind(owner, &draft, false)?;
    let notice = journal.snapshot()?;
    assert_eq!(notice.sequence, "9007199254740993");
    assert_eq!(notice.board_id, Some(id));
    assert_eq!(notice.captured_sequence.as_deref(), Some("9"));
    let value = serde_json::to_value(notice)?;
    assert_eq!(value["sequence"], "9007199254740993");
    assert!(value.get("camera").is_none() && value.get("selection").is_none());
    let before = journal.snapshot()?;
    journal.transition(owner, Phase::Saving, None)?;
    assert_eq!(journal.snapshot()?, before);
    Ok(())
}

#[test]
fn preparation_failure_has_no_envelope_and_survives_content_and_abandoned_recovery() -> TestResult {
    let (mut store, mut draft, board) = fixture()?;
    let captured = draft.capture_stamp.ok_or("stamp")?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
    let owner = reservation.id();
    reservation.preparation_failed(
        board,
        Some(captured.installation),
        Some(captured),
        "captureUnavailable",
    )?;
    let failure = registry.session_outcome()?.preparation_failure.ok_or("failure")?;
    assert_eq!(failure.checkpoint_id, owner);
    assert!(
        registry
            .resume_session_owner(owner, permit(&registry)?)?
            .is_none()
    );
    assert_eq!(store.reserve_viewer_session_generation()?, 1);
    let mut content = registry.admit(
        BoardWriteRequest {
            board_id: board,
            expected_revision: 0,
            operation_id: Uuid::new_v4(),
            command: BoardCommand::Rename {
                name: "After preparation failure".into(),
            },
        },
        WriteOrigin::Document,
    )?;
    let receipt = content.apply(&mut store, 3, || Ok(()))?;
    content.finish()?;
    drop(registry.reserve_session(ReservationKind::Document, permit(&registry)?)?);
    assert_eq!(
        registry.session_outcome()?.preparation_failure.as_ref(),
        Some(&failure)
    );
    assert!(
        matches!(registry.reserve_session(ReservationKind::View, permit(&registry)?),
        Err(WriteFailure::CheckpointPreparationFailed(id)) if id == owner)
    );
    let checkpoint = draft.board.as_mut().ok_or("board")?;
    checkpoint.expected_revision = receipt.current_revision;
    checkpoint.camera_mode = ViewerSessionCameraMode::Document;
    let mut recovery = registry.admit_session(draft, permit(&registry)?)?;
    recovery.apply(&mut store)?;
    assert!(registry.session_outcome()?.preparation_failure.is_some());
    recovery.acknowledge(|_, _| Ok(()))?;
    assert_eq!(registry.session_outcome()?.phase, Phase::Confirmed);
    assert!(registry.session_outcome()?.preparation_failure.is_none());
    Ok(())
}

#[tokio::test]
async fn different_installation_retires_preparation_failure_only_with_confirmed_owned_activation()
-> TestResult {
    let (mut store, mut draft, board) = fixture()?;
    let captured = draft.capture_stamp.ok_or("stamp")?;
    let registry = Arc::new(BoardWriteRegistry::default());
    registry
        .reserve_session(ReservationKind::View, permit(&registry)?)?
        .preparation_failed(
            board,
            Some(captured.installation),
            None,
            "changeSequenceUnavailable",
        )?;
    let failure = registry.session_outcome()?.preparation_failure.ok_or("failure")?;
    draft.board.as_mut().ok_or("board")?.camera_mode = ViewerSessionCameraMode::Document;
    draft.capture_stamp = Some(CaptureStamp::initial(Uuid::new_v4()));
    assert!(matches!(
        registry.admit_session(draft.clone(), permit(&registry)?),
        Err(WriteFailure::CheckpointPreparationFailed(_))
    ));
    let activation = draft.capture_stamp.ok_or("stamp")?.installation;
    draft.activation_id = Some(activation);
    let departure = registry.admission.depart()?;
    let phase = departure.drain(Duration::from_secs(10)).await?;
    let prepared = registry.prepare_activation(draft, WritePermit::Departure(phase))?;
    let (installed, ()) = prepared.install(&departure, || ())?;
    assert_eq!(
        registry.session_outcome()?.preparation_failure.as_ref(),
        Some(&failure)
    );
    installed.finish(&mut store, Ok(()), |_, _, _| Ok(()))?;
    let confirmed = registry.session_outcome()?;
    assert!(confirmed.preparation_failure.is_none());
    assert_eq!(confirmed.retired_preparation_failure.as_ref(), Some(&failure));
    assert!(confirmed.retired_rejection.is_none());
    Ok(())
}

#[test]
fn failed_recovery_preparation_does_not_erase_known_rejection() -> TestResult {
    let (_, draft, board) = fixture()?;
    let captured = draft.capture_stamp.ok_or("stamp")?;
    let mut journal = Journal::default();
    let rejected = Uuid::new_v4();
    journal.begin(rejected)?;
    journal.bind(rejected, &draft, false)?;
    journal.transition(rejected, Phase::Rejected, Some("revision"))?;
    let failure = journal.snapshot()?.rejected.ok_or("rejection")?;
    let recovering = Uuid::new_v4();
    journal.begin(recovering)?;
    journal.preparation_failed(
        recovering,
        board,
        Some(captured.installation),
        Some(captured),
        "captureUnavailable",
    )?;
    let snapshot = journal.snapshot()?;
    assert_eq!(snapshot.phase, Phase::PreparationFailed);
    assert_eq!(snapshot.rejected.as_ref(), Some(&failure));
    assert_eq!(
        journal.blocking_failure()?,
        Some(WriteFailure::CheckpointRejected(rejected))
    );
    Ok(())
}

#[test]
fn exhausted_preparation_status_releases_unbound_slot_but_keeps_registry_closed() -> TestResult {
    let (_, draft, board) = fixture()?;
    let captured = draft.capture_stamp.ok_or("stamp")?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
    registry
        .state
        .lock()
        .map_err(|_| "registry")?
        .session_outcome
        .sequence = u64::MAX;
    assert_eq!(
        reservation.preparation_failed(
            board,
            Some(captured.installation),
            Some(captured),
            "captureUnavailable"
        ),
        Err(WriteFailure::Unavailable)
    );
    assert!(registry.resume_session(permit(&registry)?)?.is_none());
    assert_eq!(registry.automatic_session_ready(), Err(WriteFailure::Unavailable));
    assert!(matches!(
        registry.reserve_session(ReservationKind::View, permit(&registry)?),
        Err(WriteFailure::Unavailable)
    ));
    Ok(())
}

#[test]
fn exhausted_status_counter_fails_closed_instead_of_reusing_a_saved_notice() -> TestResult {
    let mut journal = Journal::default();
    let owner = Uuid::new_v4();
    journal.begin(owner)?;
    journal.transition(owner, Phase::Confirmed, None)?;
    journal.sequence = u64::MAX;
    assert_eq!(journal.begin(Uuid::new_v4()), Err(WriteFailure::Unavailable));
    assert_eq!(journal.snapshot(), Err(WriteFailure::Unavailable));
    assert_eq!(journal.rejected_owner(), Err(WriteFailure::Unavailable));
    assert_eq!(journal.sequence, u64::MAX);
    Ok(())
}

#[tokio::test]
async fn known_rejection_is_retained_before_content_wakes_and_successful_content_does_not_clear_it()
-> TestResult {
    let (mut store, mut draft, board) = fixture()?;
    draft.board.as_mut().ok_or("board")?.expected_revision = 99;
    let captured = draft.capture_stamp;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut session = registry.admit_session(draft, permit(&registry)?)?;
    let owner = registry.session_outcome()?.checkpoint_id.ok_or("owner")?;
    let request = BoardWriteRequest {
        board_id: board,
        expected_revision: 0,
        operation_id: Uuid::new_v4(),
        command: BoardCommand::Rename {
            name: "Retained content".into(),
        },
    };
    let queued = registry.queue(request.clone(), WriteOrigin::Document, false)?;
    let observing = Arc::clone(&registry);
    let task = queued.spawn(move |ready| async move {
        let operation = ready?;
        let before_content = observing.session_outcome()?;
        Ok::<_, WriteFailure>((operation, before_content))
    });
    assert_eq!(session.apply(&mut store), Err(WriteFailure::Rejected("revision")));
    let (mut content, snapshot) = tokio::time::timeout(Duration::from_secs(1), task).await???;
    assert_eq!(snapshot.phase, Phase::Rejected);
    assert_eq!(snapshot.checkpoint_id, Some(owner));
    assert_eq!(snapshot.installation_id, captured.map(|s| s.installation));
    assert_eq!(snapshot.rejected.as_ref().map(|r| r.checkpoint_id), Some(owner));
    assert_eq!(content.request().operation_id, request.operation_id);
    content.apply(&mut store, 3, || Ok(()))?;
    content.finish()?;
    assert_eq!(registry.session_outcome()?, snapshot);
    for _ in 0..10 {
        assert!(
            matches!(registry.reserve_session(ReservationKind::View, permit(&registry)?),
            Err(WriteFailure::CheckpointRejected(id)) if id == owner)
        );
    }
    assert_eq!(registry.session_outcome()?, snapshot);
    Ok(())
}

#[test]
fn abandoned_foreground_attempt_preserves_rejection_and_confirmed_same_installation_resolves_it() -> TestResult
{
    let (mut store, mut draft, _) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut rejected = draft.clone();
    rejected.board.as_mut().ok_or("board")?.expected_revision = 99;
    let mut session = registry.admit_session(rejected, permit(&registry)?)?;
    assert_eq!(session.apply(&mut store), Err(WriteFailure::Rejected("revision")));
    let rejection = registry.session_outcome()?.rejected.ok_or("rejection")?;
    drop(registry.reserve_session(ReservationKind::Document, permit(&registry)?)?);
    let abandoned = registry.session_outcome()?;
    assert_eq!(abandoned.phase, Phase::Abandoned);
    assert_eq!(abandoned.rejected.as_ref(), Some(&rejection));
    assert!(matches!(
        registry.reserve_session(ReservationKind::View, permit(&registry)?),
        Err(WriteFailure::CheckpointRejected(_))
    ));
    draft.board.as_mut().ok_or("board")?.camera_mode = ViewerSessionCameraMode::Document;
    let mut recovery = registry.admit_session(draft, permit(&registry)?)?;
    assert_eq!(registry.session_outcome()?.rejected.as_ref(), Some(&rejection));
    recovery.apply(&mut store)?;
    recovery.acknowledge(|_, _| Ok(()))?;
    let confirmed = registry.session_outcome()?;
    assert_eq!(confirmed.phase, Phase::Confirmed);
    assert!(confirmed.rejected.is_none());
    drop(registry.reserve_session(ReservationKind::View, permit(&registry)?)?);
    Ok(())
}

#[test]
fn publication_failure_and_exact_retry_keep_the_stamp_and_never_claim_slot_absence_is_saved() -> TestResult {
    let (mut store, draft, _) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    assert_eq!(registry.session_outcome()?.phase, Phase::Idle);
    let mut first = registry.admit_session(draft, permit(&registry)?)?;
    let original = registry.session_outcome()?;
    first.apply(&mut store)?;
    assert!(first.acknowledge(|_, _| Err("emit failed".into())).is_err());
    let failed = registry.session_outcome()?;
    assert_eq!(failed.phase, Phase::Unconfirmed);
    assert_eq!(failed.checkpoint_id, original.checkpoint_id);
    assert_eq!(failed.captured_sequence, original.captured_sequence);
    let mut retry = registry
        .resume_session_owner(original.checkpoint_id.ok_or("owner")?, permit(&registry)?)?
        .ok_or("retry")?;
    assert!(retry.apply(&mut store)?.replayed);
    retry.acknowledge(|_, _| Ok(()))?;
    let saved = registry.session_outcome()?;
    assert_eq!(saved.phase, Phase::Confirmed);
    assert_eq!(saved.checkpoint_id, original.checkpoint_id);
    drop(registry.reserve_session(ReservationKind::View, permit(&registry)?)?);
    assert_eq!(registry.session_outcome()?.phase, Phase::Abandoned);
    Ok(())
}

#[test]
fn another_installation_cannot_bind_or_erase_the_rejected_capture() -> TestResult {
    let (_, draft, _) = fixture()?;
    let mut journal = Journal::default();
    let first = Uuid::new_v4();
    journal.begin(first)?;
    journal.bind(first, &draft, false)?;
    journal.transition(first, Phase::Rejected, Some("revision"))?;
    let second = Uuid::new_v4();
    let mut other = draft;
    other.capture_stamp = Some(CaptureStamp::initial(Uuid::new_v4()));
    journal.begin(second)?;
    assert_eq!(
        journal.bind(second, &other, false),
        Err(WriteFailure::CheckpointRejected(first))
    );
    journal.transition(second, Phase::Abandoned, None)?;
    assert_eq!(journal.rejected_owner()?, Some(first));
    assert!(journal.transition(first, Phase::Confirmed, None).is_err());
    Ok(())
}

#[test]
fn failed_status_transition_cannot_arm_a_retry_or_deadlock_guard_drop() -> TestResult {
    let (_, draft, _) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    drop(registry.admit_session(draft, permit(&registry)?)?);
    registry
        .state
        .lock()
        .map_err(|_| "registry")?
        .session_outcome
        .sequence = u64::MAX;
    let retry_registry = Arc::clone(&registry);
    let (send, receive) = std::sync::mpsc::channel();
    let retry = std::thread::spawn(move || {
        let result = permit(&retry_registry).map(|permit| {
            matches!(
                retry_registry.resume_session(permit),
                Err(WriteFailure::Unavailable)
            )
        });
        let _ = send.send(result);
    });
    assert!(receive.recv_timeout(Duration::from_secs(10))??);
    retry.join().map_err(|_| "retry panicked")?;
    let state = registry.state.lock().map_err(|_| "registry")?;
    assert!(!state.session.as_ref().ok_or("retained owner")?.running());
    assert_eq!(state.session_outcome.snapshot(), Err(WriteFailure::Unavailable));
    drop(state);
    Ok(())
}

#[test]
fn an_older_capture_cannot_clear_the_known_rejection_of_a_newer_view() -> TestResult {
    let (_, mut draft, _) = fixture()?;
    let mut journal = Journal::default();
    let failed = Uuid::new_v4();
    journal.begin(failed)?;
    journal.bind(failed, &draft, false)?;
    journal.transition(failed, Phase::Rejected, Some("revision"))?;
    for sequence in [8, 10] {
        let owner = Uuid::new_v4();
        draft.capture_stamp.as_mut().ok_or("stamp")?.sequence = sequence;
        journal.begin(owner)?;
        if sequence == 8 {
            assert_eq!(
                journal.bind(owner, &draft, false),
                Err(WriteFailure::CheckpointRejected(failed))
            );
            journal.transition(owner, Phase::Abandoned, None)?;
        } else {
            journal.bind(owner, &draft, false)?;
            journal.transition(owner, Phase::Confirmed, None)?;
        }
        assert_eq!(journal.rejected_owner()?, (sequence == 8).then_some(failed));
    }
    Ok(())
}

#[test]
fn incompatible_or_older_foreground_capture_releases_reservation_without_losing_rejection() -> TestResult {
    let (mut store, mut draft, _) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    draft.board.as_mut().ok_or("board")?.expected_revision = 99;
    let mut failed = registry.admit_session(draft.clone(), permit(&registry)?)?;
    assert_eq!(failed.apply(&mut store), Err(WriteFailure::Rejected("revision")));
    let rejection = registry.session_outcome()?.rejected.ok_or("rejection")?;
    for mode in 0..4 {
        let mut other = draft.clone();
        other.board.as_mut().ok_or("board")?.camera_mode = ViewerSessionCameraMode::Document;
        match mode {
            0 => other.capture_stamp.as_mut().ok_or("stamp")?.sequence = 8,
            1 => other.capture_stamp = Some(CaptureStamp::initial(Uuid::new_v4())),
            2 => {
                other.destination = ViewerSessionDestination::Board {
                    id: Uuid::new_v4(),
                    selection: BoardSelectionToken::all(),
                    active: None,
                }
            }
            _ => {
                let activation = Uuid::new_v4();
                other.activation_id = Some(activation);
                other.capture_stamp = Some(CaptureStamp::initial(activation));
            }
        }
        assert!(matches!(registry.admit_session(other, permit(&registry)?),
            Err(WriteFailure::CheckpointRejected(id)) if id == rejection.checkpoint_id));
        assert!(registry.resume_session(permit(&registry)?)?.is_none());
        let snapshot = registry.session_outcome()?;
        assert_eq!(snapshot.phase, Phase::Abandoned);
        assert_eq!(snapshot.rejected.as_ref(), Some(&rejection));
        assert!(snapshot.retired_rejection.is_none());
    }
    assert_eq!(store.reserve_viewer_session_generation()?, 1);
    Ok(())
}

#[tokio::test]
async fn replacement_retires_deleted_installation_only_after_durable_destination_publication() -> TestResult {
    let (mut store, mut draft, board) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    draft.board.as_mut().ok_or("board")?.expected_revision = 99;
    let mut failed = registry.admit_session(draft, permit(&registry)?)?;
    assert_eq!(failed.apply(&mut store), Err(WriteFailure::Rejected("revision")));
    drop(failed);
    // Deletion is a successful content operation, not confirmation of the rejected view.
    let mut delete = registry.admit_with_permit(
        BoardWriteRequest {
            board_id: board,
            expected_revision: 0,
            operation_id: Uuid::new_v4(),
            command: BoardCommand::SetDeleted { deleted: true },
        },
        WriteOrigin::Document,
        permit(&registry)?,
    )?;
    delete.apply(&mut store, 3, || Ok(()))?;
    delete.finish()?;
    let rejection = registry.session_outcome()?.rejected.ok_or("rejection")?;
    let next = Uuid::new_v4();
    store.apply_board_operation(
        next,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Replacement".into(),
        },
        4,
    )?;
    let activation = Uuid::new_v4();
    let replacement = Draft {
        destination: ViewerSessionDestination::Board {
            id: next,
            selection: BoardSelectionToken::all(),
            active: None,
        },
        board: Some(ViewerSessionBoardCheckpoint {
            camera_mode: ViewerSessionCameraMode::Document,
            expected_revision: 0,
            camera: BoardCamera::new(1.0, 2.0, 0.0)?,
        }),
        saved_at_ms: 5,
        activation_id: Some(activation),
        capture_stamp: Some(CaptureStamp::initial(activation)),
    };
    let departure = registry.admission.depart()?;
    let phase = departure.drain(Duration::from_secs(10)).await?;
    let mut unstamped = replacement.clone();
    unstamped.capture_stamp = None;
    assert!(matches!(
        registry.prepare_activation(unstamped, WritePermit::Departure(phase.clone())),
        Err(WriteFailure::CheckpointRejected(_))
    ));
    drop(registry.prepare_activation(replacement.clone(), WritePermit::Departure(phase.clone()))?);
    assert_eq!(registry.session_outcome()?.rejected.as_ref(), Some(&rejection));
    assert!(registry.session_outcome()?.retired_rejection.is_none());
    assert_eq!(store.reserve_viewer_session_generation()?, 1);
    let prepared = registry.prepare_activation(replacement.clone(), WritePermit::Departure(phase.clone()))?;
    let original = registry.session_outcome()?;
    let (installed, ()) = prepared.install(&departure, || ())?;
    assert!(
        installed
            .finish(&mut store, Ok(()), |_, _, _| Err("emit failed".into()))
            .is_err()
    );
    let uncertain = registry.session_outcome()?;
    assert_eq!(uncertain.phase, Phase::Unconfirmed);
    assert_eq!(uncertain.rejected.as_ref(), Some(&rejection));
    assert!(uncertain.retired_rejection.is_none());
    drop(phase);
    drop(departure);
    let mut retry = registry
        .resume_session_owner(original.checkpoint_id.ok_or("owner")?, permit(&registry)?)?
        .ok_or("retry")?;
    assert!(retry.apply(&mut store)?.replayed);
    retry.acknowledge(|checkpoint, _| {
        assert_eq!(checkpoint.destination, replacement.destination);
        assert_eq!(checkpoint.generation, 2);
        Ok(())
    })?;
    let confirmed = registry.session_outcome()?;
    assert_eq!(confirmed.phase, Phase::Confirmed);
    assert_eq!(confirmed.board_id, Some(next));
    assert_eq!(confirmed.checkpoint_id, original.checkpoint_id);
    assert!(confirmed.rejected.is_none());
    assert_eq!(confirmed.retired_rejection.as_ref(), Some(&rejection));
    drop(registry.reserve_session(ReservationKind::View, permit(&registry)?)?);
    Ok(())
}

#[test]
fn exhausted_status_after_commit_retains_owner_and_does_not_claim_confirmation() -> TestResult {
    let (mut store, draft, _) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut operation = registry.admit_session(draft, permit(&registry)?)?;
    let owner = registry.session_outcome()?.checkpoint_id.ok_or("owner")?;
    operation.apply(&mut store)?;
    registry
        .state
        .lock()
        .map_err(|_| "registry")?
        .session_outcome
        .sequence = u64::MAX;
    let mut published = false;
    assert!(
        operation
            .acknowledge(|_, _| {
                published = true;
                Ok(())
            })
            .is_err()
    );
    assert!(published);
    let state = registry.state.lock().map_err(|_| "registry")?;
    let slot = state.session.as_ref().ok_or("retained owner")?;
    assert_eq!(slot.id(), owner);
    assert!(!slot.running());
    assert!(slot.entry.as_ref().ok_or("bound")?.receipt.is_some());
    assert_eq!(state.session_outcome.snapshot(), Err(WriteFailure::Unavailable));
    drop(state);
    Ok(())
}

#[tokio::test]
async fn superseded_replacement_preserves_rejection_until_an_engaged_destination_is_confirmed() -> TestResult
{
    for before_engagement in [true, false] {
        let (mut store, mut draft, _) = fixture()?;
        let registry = Arc::new(BoardWriteRegistry::default());
        let mut invalid = draft.clone();
        invalid.board.as_mut().ok_or("board")?.expected_revision = 99;
        let mut failed = registry.admit_session(invalid, permit(&registry)?)?;
        assert_eq!(failed.apply(&mut store), Err(WriteFailure::Rejected("revision")));
        drop(failed);
        let rejection = registry.session_outcome()?.rejected.ok_or("rejection")?;
        let activation = Uuid::new_v4();
        draft.activation_id = Some(activation);
        draft.capture_stamp = Some(CaptureStamp::initial(activation));
        draft.board.as_mut().ok_or("board")?.camera_mode = ViewerSessionCameraMode::Document;
        let departure = registry.admission.depart()?;
        let phase = departure.drain(Duration::from_secs(10)).await?;
        let prepared = registry.prepare_activation(draft, WritePermit::Departure(phase.clone()))?;
        if before_engagement {
            let _newer = registry.admission.depart()?;
            let mut installed = false;
            assert!(prepared.install(&departure, || installed = true).is_err());
            assert!(!installed);
            assert_eq!(registry.session_outcome()?.phase, Phase::Abandoned);
            assert_eq!(registry.session_outcome()?.rejected.as_ref(), Some(&rejection));
            assert!(registry.session_outcome()?.retired_rejection.is_none());
            assert_eq!(store.reserve_viewer_session_generation()?, 1);
        } else {
            let (installed, ()) = prepared.install(&departure, || ())?;
            let newer = registry.admission.depart()?;
            assert!(
                tokio::time::timeout(Duration::from_millis(20), newer.drain(Duration::from_secs(10)))
                    .await
                    .is_err()
            );
            assert_eq!(registry.session_outcome()?.rejected.as_ref(), Some(&rejection));
            installed.finish(&mut store, Ok(()), |_, _, _| Ok(()))?;
            let snapshot = registry.session_outcome()?;
            assert_eq!(snapshot.phase, Phase::Confirmed);
            assert!(snapshot.rejected.is_none());
            assert_eq!(snapshot.retired_rejection.as_ref(), Some(&rejection));
            drop(phase);
            let _next_phase = newer.drain(Duration::from_secs(10)).await?;
        }
    }
    Ok(())
}
