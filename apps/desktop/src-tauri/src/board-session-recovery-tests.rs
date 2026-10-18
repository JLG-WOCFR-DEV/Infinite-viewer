use super::*;
use crate::{
    board_session_tracking::CaptureStamp,
    board_write_registry::{
        BoardWriteRegistry, WriteFailure,
        session::{
            ReservationKind,
            action::{Retry, Target},
        },
    },
    native_admission::{DeparturePhase, WritePermit},
};
use catalog_store::{
    BoardCamera, BoardCommand, BoardSelectionToken, ViewerSessionBoardCheckpoint, ViewerSessionCameraMode,
    ViewerSessionDestination,
};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;
const LIMIT: Duration = Duration::from_secs(3);

fn fixture() -> Result<(Arc<BoardWriteRegistry>, CatalogStore, Draft, Target), Box<dyn std::error::Error>> {
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Recovery".into(),
        },
        1,
    )?;
    let mut draft = Draft {
        destination: ViewerSessionDestination::Board {
            id: board,
            selection: BoardSelectionToken::default(),
            active: None,
        },
        board: Some(ViewerSessionBoardCheckpoint {
            camera_mode: ViewerSessionCameraMode::Document,
            expected_revision: 4,
            camera: BoardCamera::new(1.0, 2.0, 3.0)?,
        }),
        saved_at_ms: 42,
        activation_id: None,
        capture_stamp: Some(CaptureStamp {
            installation: Uuid::new_v4(),
            sequence: 9_007_199_254_740_993,
        }),
    };
    let mut operation = registry.admit_session(draft.clone(), activity(&registry)?)?;
    let target = operation.action_capture()?.target;
    assert_eq!(
        operation.apply(&mut store),
        Err(WriteFailure::Rejected("revision"))
    );
    draft.board.as_mut().ok_or("board")?.expected_revision = 0;
    Ok((registry, store, draft, target))
}
fn activity(registry: &Arc<BoardWriteRegistry>) -> Result<WritePermit, String> {
    registry.admission.activity().map(WritePermit::Activity)
}
async fn departure(registry: &Arc<BoardWriteRegistry>) -> Result<(Departure, DeparturePhase), String> {
    let departure = registry.admission.depart()?;
    let phase = departure.drain(LIMIT).await?;
    Ok((departure, phase))
}

#[test]
fn exact_retry_rejects_absence_known_failure_and_every_stale_identity() -> TestResult {
    let (registry, mut store, draft, target) = fixture()?;
    assert!(matches!(
        registry.retry_session(target, activity(&registry)?),
        Err(Failure::RecoveryRequired)
    ));
    let absent = Target {
        checkpoint: Uuid::new_v4(),
        ..target
    };
    assert!(matches!(
        registry.retry_session(absent, activity(&registry)?),
        Err(Failure::Stale)
    ));
    let operation = registry.admit_session(draft, activity(&registry)?)?;
    let exact = operation.action_capture()?;
    assert!(matches!(
        registry.retry_session(exact.target, activity(&registry)?),
        Err(Failure::Busy)
    ));
    drop(operation);
    for stale in [
        Target {
            checkpoint: Uuid::new_v4(),
            ..exact.target
        },
        Target {
            board_id: Uuid::new_v4(),
            ..exact.target
        },
        Target {
            installation_id: Uuid::new_v4(),
            ..exact.target
        },
    ] {
        assert!(matches!(
            registry.retry_session(stale, activity(&registry)?),
            Err(Failure::Stale)
        ));
    }
    let Retry::Write(mut operation) = registry.retry_session(exact.target, activity(&registry)?)? else {
        return Err("lost envelope".into());
    };
    operation.apply(&mut store)?;
    assert!(
        operation
            .acknowledge(|_, _| Err("publication lost".into()))
            .is_err()
    );
    let Retry::Write(mut operation) = registry.retry_session(exact.target, activity(&registry)?)? else {
        return Err("false confirmation".into());
    };
    assert!(operation.apply(&mut store)?.replayed);
    operation.acknowledge(|_, _| Ok(()))?;
    let Retry::Confirmed(confirmation) = registry.retry_session(exact.target, activity(&registry)?)? else {
        return Err("confirmation missing".into());
    };
    assert_eq!(confirmation, exact);
    assert_eq!(confirmation.captured_sequence, "9007199254740993");
    drop(registry.reserve_session(ReservationKind::Document, activity(&registry)?)?);
    assert!(matches!(
        registry.retry_session(exact.target, activity(&registry)?),
        Err(Failure::Stale)
    ));
    Ok(())
}

#[tokio::test]
async fn recovery_requires_exact_failure_exclusive_permit_and_compatible_capture() -> TestResult {
    let (registry, _store, draft, target) = fixture()?;
    assert!(matches!(
        registry.reserve_recovery(target, activity(&registry)?),
        Err(Failure::Invalid)
    ));
    let (_departure, phase) = departure(&registry).await?;
    let permit = WritePermit::Departure(phase);
    for stale in [
        Target {
            checkpoint: Uuid::new_v4(),
            ..target
        },
        Target {
            board_id: Uuid::new_v4(),
            ..target
        },
        Target {
            installation_id: Uuid::new_v4(),
            ..target
        },
    ] {
        assert!(matches!(
            registry.reserve_recovery(stale, permit.clone()),
            Err(Failure::Stale)
        ));
    }
    let mut earlier = draft.clone();
    earlier.capture_stamp.as_mut().ok_or("stamp")?.sequence -= 1;
    assert!(matches!(
        registry
            .reserve_recovery(target, permit.clone())?
            .prepare(earlier),
        Err(Failure::Stale)
    ));
    let mut activation = draft.clone();
    activation.activation_id = Some(target.installation_id);
    activation.capture_stamp = Some(CaptureStamp::initial(target.installation_id));
    assert!(
        registry
            .reserve_recovery(target, permit.clone())?
            .prepare(activation)
            .is_err()
    );
    assert_eq!(
        registry
            .session_outcome()?
            .rejected
            .ok_or("failure")?
            .checkpoint_id,
        target.checkpoint
    );
    let prepared = registry.reserve_recovery(target, permit)?.prepare(draft)?;
    assert_eq!(registry.check_session_recovery(target), Err(Failure::Busy));
    drop(prepared);
    registry.check_session_recovery(target)?;
    Ok(())
}

#[tokio::test]
async fn supersession_before_engagement_abandons_only_attempt_and_allocates_no_generation() -> TestResult {
    let (registry, mut store, draft, target) = fixture()?;
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry
        .reserve_recovery(target, WritePermit::Departure(phase))?
        .prepare(draft)?;
    let _newer = registry.admission.depart()?;
    let installed = std::cell::Cell::new(false);
    assert!(matches!(
        prepared.install(&departure, || installed.set(true)),
        Err(Failure::Stale)
    ));
    assert!(!installed.get());
    registry.check_session_recovery(target)?;
    assert_eq!(
        registry
            .session_outcome()?
            .rejected
            .ok_or("failure")?
            .checkpoint_id,
        target.checkpoint
    );
    assert_eq!(store.reserve_viewer_session_generation()?, 1);
    Ok(())
}

#[tokio::test]
async fn stale_or_valid_recovery_cannot_cancel_a_navigation_already_requested() -> TestResult {
    let (registry, _store, _draft, target) = fixture()?;
    let accepted = registry.admission.activity()?;
    let navigation = registry.admission.depart()?;
    let stale = Target {
        checkpoint: Uuid::new_v4(),
        ..target
    };
    assert_eq!(registry.check_session_recovery(stale), Err(Failure::Stale));
    navigation.current()?;
    registry.check_session_recovery(target)?;
    assert!(registry.admission.recover().is_err());
    navigation.current()?;
    drop(accepted);
    let _phase = navigation.drain(LIMIT).await?;
    navigation.current()?;
    Ok(())
}

#[tokio::test]
async fn recovery_publication_loss_keeps_generation_stamp_and_original_failure_until_exact_retry()
-> TestResult {
    let (registry, mut store, draft, target) = fixture()?;
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry
        .reserve_recovery(target, WritePermit::Departure(phase.clone()))?
        .prepare(draft)?;
    let (installed, ()) = prepared.install(&departure, || ())?;
    let mut envelope = None;
    let mut captured = None;
    assert_eq!(
        installed.finish(&mut store, |checkpoint, _, stamp| {
            envelope = Some(serde_json::to_vec(checkpoint).map_err(|error| error.to_string())?);
            captured = Some(stamp);
            Err("injected publication loss".into())
        }),
        Err(Failure::Unconfirmed)
    );
    let snapshot = registry.session_outcome()?;
    assert_eq!(
        snapshot.rejected.ok_or("original failure")?.checkpoint_id,
        target.checkpoint
    );
    let retry_target = Target {
        checkpoint: snapshot.checkpoint_id.ok_or("owner")?,
        ..target
    };
    let Retry::Write(mut operation) = registry.retry_session(retry_target, WritePermit::Departure(phase))?
    else {
        return Err("false confirmation".into());
    };
    assert_eq!(operation.capture_stamp(), captured);
    assert!(operation.apply(&mut store)?.replayed);
    operation.acknowledge(|checkpoint, _| {
        assert_eq!(
            Some(serde_json::to_vec(checkpoint).map_err(|error| error.to_string())?),
            envelope
        );
        Ok(())
    })?;
    assert!(registry.session_outcome()?.rejected.is_none());
    assert_eq!(store.reserve_viewer_session_generation()?, 2);
    Ok(())
}

#[tokio::test]
async fn post_engagement_supersession_waits_for_write_and_publication() -> TestResult {
    let (registry, mut store, draft, target) = fixture()?;
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry
        .reserve_recovery(target, WritePermit::Departure(phase.clone()))?
        .prepare(draft)?;
    let (installed, newer) = prepared.install(&departure, || registry.admission.depart())?;
    let newer = newer?;
    drop(phase);
    drop(departure);
    assert!(
        tokio::time::timeout(Duration::from_millis(10), newer.drain(LIMIT))
            .await
            .is_err()
    );
    let confirmation = installed.finish(&mut store, |_, _, _| Ok(()))?;
    assert_ne!(confirmation.target.checkpoint, target.checkpoint);
    assert_eq!(confirmation.target.installation_id, target.installation_id);
    let _phase = newer.drain(LIMIT).await?;
    assert!(registry.session_outcome()?.rejected.is_none());
    Ok(())
}

#[tokio::test]
async fn external_revision_after_install_retains_new_owner_and_original_failure() -> TestResult {
    let (registry, mut store, draft, target) = fixture()?;
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry
        .reserve_recovery(target, WritePermit::Departure(phase.clone()))?
        .prepare(draft)?;
    let (installed, ()) = prepared.install(&departure, || ())?;
    store.apply_board_operation(
        target.board_id,
        0,
        Uuid::new_v4(),
        &BoardCommand::Rename {
            name: "External".into(),
        },
        43,
    )?;
    assert_eq!(
        installed.finish(&mut store, |_, _, _| Err("must not publish".into())),
        Err(Failure::Unconfirmed)
    );
    let snapshot = registry.session_outcome()?;
    assert_eq!(snapshot.phase, Phase::Unconfirmed);
    assert_eq!(
        snapshot.rejected.ok_or("original failure")?.checkpoint_id,
        target.checkpoint
    );
    let retry_target = Target {
        checkpoint: snapshot.checkpoint_id.ok_or("new owner")?,
        ..target
    };
    assert_ne!(retry_target.checkpoint, target.checkpoint);
    let Retry::Write(mut retry) = registry.retry_session(retry_target, WritePermit::Departure(phase))? else {
        return Err("lost obligation".into());
    };
    assert!(retry.activation_id().is_none());
    assert_eq!(retry.apply(&mut store), Err(WriteFailure::Unconfirmed));
    assert_eq!(store.reserve_viewer_session_generation()?, 1);
    Ok(())
}

#[tokio::test]
async fn panic_after_engagement_retains_owner_before_any_store_write() -> TestResult {
    let (registry, mut store, draft, target) = fixture()?;
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry
        .reserve_recovery(target, WritePermit::Departure(phase.clone()))?
        .prepare(draft)?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        prepared.install(&departure, || {
            std::panic::resume_unwind(Box::new("injected host loss"))
        })
    }));
    assert!(result.is_err());
    let snapshot = registry.session_outcome()?;
    assert_eq!(snapshot.phase, Phase::Unconfirmed);
    assert_eq!(
        snapshot.rejected.ok_or("original")?.checkpoint_id,
        target.checkpoint
    );
    let mut operation = registry
        .resume_session(WritePermit::Departure(phase))?
        .ok_or("owner")?;
    assert_eq!(operation.apply(&mut store)?.generation, 1);
    operation.acknowledge(|_, _| Ok(()))?;
    assert!(registry.session_outcome()?.rejected.is_none());
    Ok(())
}

#[tokio::test]
async fn preparation_failure_without_stamp_recovers_only_its_own_installation() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let (_, mut store, draft, other) = fixture()?;
    let reservation = registry.reserve_session(ReservationKind::View, activity(&registry)?)?;
    let target = Target {
        checkpoint: reservation.id(),
        ..other
    };
    reservation.preparation_failed(
        target.board_id,
        Some(target.installation_id),
        None,
        "captureUnavailable",
    )?;
    assert!(matches!(
        registry.retry_session(target, activity(&registry)?),
        Err(Failure::RecoveryRequired)
    ));
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry
        .reserve_recovery(target, WritePermit::Departure(phase))?
        .prepare(draft)?;
    let (installed, ()) = prepared.install(&departure, || ())?;
    installed.finish(&mut store, |_, _, _| Ok(()))?;
    assert!(registry.session_outcome()?.preparation_failure.is_none());
    Ok(())
}
