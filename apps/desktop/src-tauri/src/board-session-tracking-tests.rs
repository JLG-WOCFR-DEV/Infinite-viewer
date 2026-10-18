use super::*;

#[test]
fn normalization_predicts_stamp_without_mutation_and_refuses_exhaustion() -> Result<(), &'static str> {
    let mut tracking = Tracking::new(Uuid::new_v4());
    let initial = tracking.capture()?;
    tracking.acknowledge(initial)?;
    assert_eq!(tracking.capture_after_change(false)?, initial);
    let predicted = tracking.capture_after_change(true)?;
    assert_eq!(predicted.sequence, 1);
    assert_eq!(tracking.capture()?, initial);
    assert!(!tracking.dirty());
    tracking.changed();
    assert_eq!(tracking.capture()?, predicted);
    tracking.changed = u64::MAX;
    assert!(tracking.capture_after_change(true).is_err());
    assert_eq!(tracking.capture_after_change(false)?.sequence, u64::MAX);
    assert_eq!(tracking.capture()?.sequence, u64::MAX);
    Ok(())
}

#[test]
fn a_captured_acknowledgement_never_cleans_changes_during_the_write() -> Result<(), &'static str> {
    let mut tracking = Tracking::new(Uuid::new_v4());
    tracking.observe_camera([0.0, 0.0, 0.0]);
    let initial = tracking.capture()?;
    assert!(tracking.dirty());
    tracking.acknowledge(initial)?;
    assert!(!tracking.dirty());
    tracking.observe_camera([1.0, 2.0, 0.5]);
    let captured = tracking.capture()?;
    tracking.changed(); // Selection changes while SQLite owns the first capture.
    tracking.observe_camera([4.0, 5.0, 1.0]);
    tracking.acknowledge(captured)?;
    assert!(tracking.dirty());
    let latest = tracking.capture()?;
    assert_eq!(latest.sequence, 3);
    tracking.acknowledge(latest)?;
    tracking.acknowledge(captured)?; // A delayed duplicate cannot rewind the acknowledgement.
    assert!(!tracking.dirty());
    Ok(())
}

#[test]
fn read_and_unchanged_camera_observation_do_not_generate_work() -> Result<(), &'static str> {
    let mut tracking = Tracking::new(Uuid::new_v4());
    tracking.observe_camera([10.0, -20.0, 3.0]);
    let captured = tracking.capture()?;
    tracking.acknowledge(captured)?;
    for _ in 0..100_000 {
        tracking.observe_camera([10.0, -20.0, 3.0]);
        assert_eq!(tracking.capture()?, captured);
    }
    assert!(!tracking.dirty());
    Ok(())
}

#[test]
fn even_a_single_representable_camera_step_remains_dirty() -> Result<(), &'static str> {
    let mut tracking = Tracking::new(Uuid::new_v4());
    tracking.observe_camera([1.0, 2.0, 3.0]);
    tracking.acknowledge(tracking.capture()?)?;
    let next = f64::from_bits(1.0_f64.to_bits() + 1);
    tracking.observe_camera([next, 2.0, 3.0]);
    assert!(tracking.dirty());
    assert_eq!(tracking.capture()?.sequence, 1);
    Ok(())
}

#[test]
fn a_late_ack_from_the_first_a_cannot_clean_the_second_a() -> Result<(), &'static str> {
    let first_a = Tracking::new(Uuid::new_v4()).capture()?;
    let mut second_a = Tracking::new(Uuid::new_v4());
    assert!(!second_a.acknowledge(first_a)?);
    assert!(second_a.dirty());
    let mut future = second_a.capture()?;
    future.sequence = 1;
    assert!(second_a.acknowledge(future).is_err());
    assert!(second_a.dirty());
    Ok(())
}

#[test]
fn sequence_exhaustion_cannot_wrap_into_a_clean_state() -> Result<(), &'static str> {
    let mut tracking = Tracking::new(Uuid::new_v4());
    tracking.changed = u64::MAX;
    let captured = tracking.capture()?;
    tracking.acknowledge(captured)?;
    assert!(!tracking.dirty());
    tracking.changed();
    assert!(tracking.dirty());
    assert!(tracking.capture().is_err());
    assert!(tracking.acknowledge(captured).is_err());
    assert_eq!(tracking.changed, u64::MAX);
    Ok(())
}

#[test]
fn revision_and_scope_changes_preserve_the_resident_installation() -> Result<(), &'static str> {
    use crate::viewport_board_runtime::{BoardContext, BoardWindow};
    let context = BoardContext {
        id: Uuid::new_v4(),
        revision: 0,
        scope_generation: 1,
    };
    let mut window = BoardWindow::new(context);
    window.set_session_activation(Uuid::new_v4());
    let tracking = window.session_tracking.as_mut().ok_or("tracking")?;
    let first = tracking.capture()?;
    tracking.acknowledge(first)?;
    tracking.changed();
    window.set_revision(1, false);
    window.rescope(BoardContext {
        revision: 1,
        scope_generation: 2,
        ..context
    });
    window.resume_scope_after_failed_open(3);
    let tracking = window.session_tracking.as_mut().ok_or("tracking")?;
    assert_eq!(tracking.capture()?.installation, first.installation);
    assert_eq!(tracking.capture()?.sequence, 1);
    tracking.acknowledge(first)?;
    assert!(tracking.dirty());
    Ok(())
}

#[test]
fn publication_retry_keeps_the_original_capture_stamp() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        board_write_registry::{BoardWriteRegistry, session::Draft},
        native_admission::WritePermit,
    };
    use catalog_store::{
        BoardCamera, BoardCommand, BoardSelectionToken, CatalogStore, ViewerSessionBoardCheckpoint,
        ViewerSessionCameraMode, ViewerSessionDestination,
    };
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Tracking fixture".into(),
        },
        1,
    )?;
    let mut tracking = Tracking::new(Uuid::new_v4());
    let captured = tracking.capture()?;
    let registry = std::sync::Arc::new(BoardWriteRegistry::default());
    let mut operation = registry.admit_session(
        Draft {
            destination: ViewerSessionDestination::Board {
                id: board,
                selection: BoardSelectionToken::default(),
                active: None,
            },
            board: Some(ViewerSessionBoardCheckpoint {
                camera_mode: ViewerSessionCameraMode::View,
                expected_revision: 0,
                camera: BoardCamera::new(2.0, 3.0, 0.0)?,
            }),
            saved_at_ms: 2,
            activation_id: None,
            capture_stamp: Some(captured),
        },
        WritePermit::Activity(registry.admission.activity()?),
    )?;
    tracking.changed();
    operation.apply(&mut store)?;
    assert!(
        operation
            .acknowledge(|_, _| Err("publication failed".into()))
            .is_err()
    );
    let mut retry = registry
        .resume_session(WritePermit::Activity(registry.admission.activity()?))?
        .ok_or("retained capture")?;
    assert_eq!(retry.capture_stamp(), Some(captured));
    assert!(retry.apply(&mut store)?.replayed);
    let same_capture = retry.capture_stamp().ok_or("capture stamp")?;
    retry.acknowledge(|_, _| {
        tracking
            .acknowledge(same_capture)
            .map(|_| ())
            .map_err(str::to_owned)
    })?;
    assert!(tracking.dirty());
    assert_eq!(tracking.capture()?.sequence, captured.sequence + 1);
    Ok(())
}

#[tokio::test]
async fn document_and_departure_publications_acknowledge_only_the_captured_native_view()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        board_write_registry::BoardWriteRegistry,
        native_admission::WritePermit,
        viewport_board_runtime::{BoardContext, BoardWindow},
        viewport_session_checkpoint::Capture,
    };
    use catalog_store::{BoardCamera, BoardCommand, BoardSelectionToken, CatalogStore};
    let mut store = CatalogStore::open_in_memory(false)?;
    let id = Uuid::new_v4();
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Departure tracking".into(),
        },
        1,
    )?;
    let mut window = BoardWindow::new(BoardContext {
        id,
        revision: 0,
        scope_generation: 1,
    });
    window.set_session_activation(Uuid::new_v4());
    let mut controller = viewport_engine::ViewportController::default();
    window.observe_session_camera(controller.camera);
    let registry = std::sync::Arc::new(BoardWriteRegistry::default());
    let mut departing = None;
    for final_capture in [false, true] {
        let camera = controller.camera;
        let captured = window.session_tracking.as_ref().ok_or("tracking")?.capture()?;
        let draft = Capture {
            context: window.context,
            camera: BoardCamera::new(camera.world_center.x, camera.world_center.y, camera.log2_zoom)?,
            selection: BoardSelectionToken::all(),
            active: None,
            stamp: Some(captured),
        }
        .into_draft(None)?;
        let permit = if final_capture {
            let departure = registry.admission.depart()?;
            let phase = departure.drain(std::time::Duration::from_secs(1)).await?;
            departing = Some(departure);
            WritePermit::Departure(phase)
        } else {
            WritePermit::Activity(registry.admission.activity()?)
        };
        let mut operation = registry.admit_session(draft, permit)?;
        assert_eq!(operation.capture_stamp(), Some(captured));
        let receipt = operation.apply(&mut store)?;
        if !final_capture {
            // Native camera input survives a failed presentation. The publication boundary must
            // observe it itself even when no subsequent successful frame was rendered.
            controller.apply(viewport_engine::ViewportInputEvent::ScrollPan {
                delta_x: 40.0,
                delta_y: 20.0,
            });
            window.session_tracking.as_mut().ok_or("tracking")?.changed();
        }
        operation.acknowledge(|_, _| {
            window.set_revision(receipt.current_revision.ok_or("revision")?, false);
            assert!(window.acknowledge_session_capture(captured, controller.camera)?);
            Ok(())
        })?;
        assert_eq!(
            window.session_tracking.as_ref().ok_or("tracking")?.dirty(),
            !final_capture
        );
    }
    drop(departing);
    Ok(())
}

#[tokio::test]
async fn a_deferred_reservation_wakes_when_the_last_content_owner_is_removed()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        board_write_registry::{
            BoardWriteRegistry, BoardWriteRequest, WriteFailure, WriteOrigin, session::ReservationKind,
        },
        native_admission::WritePermit,
    };
    for reject in [false, true] {
        let registry = std::sync::Arc::new(BoardWriteRegistry::default());
        let mut operation = registry.admit(
            BoardWriteRequest {
                board_id: Uuid::new_v4(),
                expected_revision: 0,
                operation_id: Uuid::new_v4(),
                command: catalog_store::BoardCommand::CreateDocument {
                    name: "Notification fixture".into(),
                },
            },
            WriteOrigin::Document,
        )?;
        let changed = registry.changes().notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        assert!(matches!(
            registry.reserve_session(
                ReservationKind::View,
                WritePermit::Activity(registry.admission.activity()?)
            ),
            Err(WriteFailure::Pending)
        ));
        if reject {
            assert!(matches!(
                operation.reject::<()>("revision"),
                Err(WriteFailure::Rejected("revision"))
            ));
        } else {
            operation.finish()?;
        }
        tokio::time::timeout(std::time::Duration::from_secs(1), changed).await?;
        drop(registry.reserve_session(
            ReservationKind::View,
            WritePermit::Activity(registry.admission.activity()?),
        )?);
    }
    Ok(())
}
