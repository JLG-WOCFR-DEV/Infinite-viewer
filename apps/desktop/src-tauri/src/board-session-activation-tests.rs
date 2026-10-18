use super::*;
use crate::{
    native_admission::{Departure, DeparturePhase},
    viewport_board_runtime::{BoardContext, BoardWindow},
};
use catalog_store::{
    BoardCommand, BoardSelectionToken, ViewerSessionDestination, ViewerSessionRead,
    ViewerSessionRestoredDestination,
};
use std::time::Duration;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;
const LIMIT: Duration = Duration::from_secs(10);

fn fixture() -> Result<(CatalogStore, Draft, BoardContext), Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open_in_memory(false)?;
    let id = Uuid::new_v4();
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Activation".into(),
        },
        1,
    )?;
    let context = BoardContext {
        id,
        revision: 0,
        scope_generation: 1,
    };
    let mut draft = crate::viewport_session_checkpoint::Capture {
        context,
        camera: store.board_document(id)?.camera,
        selection: BoardSelectionToken::all(),
        active: None,
        // A previous installation of the same board must not supply the new identity.
        stamp: Some(crate::board_session_tracking::CaptureStamp {
            installation: Uuid::new_v4(),
            sequence: 17,
        }),
    }
    .into_draft(Some(Uuid::new_v4()))?;
    draft.saved_at_ms = 42;
    Ok((store, draft, context))
}
async fn departure(registry: &Arc<BoardWriteRegistry>) -> Result<(Departure, DeparturePhase), String> {
    let departure = registry.admission.depart()?;
    let phase = departure.drain(LIMIT).await?;
    Ok((departure, phase))
}
fn assert_board(store: &mut CatalogStore, context: BoardContext, generation: u64) -> TestResult {
    let ViewerSessionRead::Ready(session) = store.read_viewer_session()? else {
        return Err("missing durable session".into());
    };
    assert_eq!(session.generation, generation);
    let ViewerSessionRestoredDestination::Board(board) = session.destination else {
        return Err("missing durable board".into());
    };
    assert_eq!(board.document.id, context.id);
    Ok(())
}

#[tokio::test]
async fn abandoned_or_superseded_reservation_never_mutates_host_or_session() -> TestResult {
    for superseded in [false, true] {
        let (mut store, draft, _) = fixture()?;
        let registry = Arc::new(BoardWriteRegistry::default());
        let (first, phase) = departure(&registry).await?;
        let prepared = registry.prepare_activation(draft.clone(), WritePermit::Departure(phase.clone()))?;
        let newer = superseded.then(|| registry.admission.depart()).transpose()?;
        if superseded {
            let mut mutated = false;
            assert!(prepared.install(&first, || mutated = true).is_err());
            assert!(!mutated);
        } else {
            drop(prepared);
        }
        assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Legacy));
        assert_eq!(store.reserve_viewer_session_generation()?, 1);
        assert!(
            registry
                .resume_session(WritePermit::Departure(phase.clone()))?
                .is_none()
        );
        // Releasing Prepared also frees global admission, without abandoning a retained Guard.
        drop(registry.prepare_activation(draft, WritePermit::Departure(phase.clone()))?);
        drop(newer);
    }
    Ok(())
}

#[tokio::test]
async fn engaged_installation_survives_supersession_and_cancelled_ipc_waiter() -> TestResult {
    let (mut store, draft, context) = fixture()?;
    let activation = draft.activation_id.ok_or("missing activation")?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let (first, phase) = departure(&registry).await?;
    let prepared = registry.prepare_activation(draft, WritePermit::Departure(phase))?;
    let (engaged_tx, engaged_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let (installed_tx, installed_rx) = tokio::sync::oneshot::channel();
    let (publish_tx, publish_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let waiter = tokio::spawn(async move {
        tokio::task::spawn_blocking(move || {
            let result = (|| -> Result<CatalogStore, String> {
                let (installed, window) = prepared.install(&first, || -> Result<BoardWindow, String> {
                    // Precisely after engagement and BEFORE touching the resident native window.
                    engaged_tx.send(()).map_err(|()| "observer missing")?;
                    release_rx.recv_timeout(LIMIT).map_err(|e| e.to_string())?;
                    let mut window = BoardWindow::new(context);
                    window.set_session_activation(activation);
                    Ok(window)
                })?;
                let mut window = window?;
                installed_tx.send(()).map_err(|()| "observer lost")?;
                publish_rx.recv_timeout(LIMIT).map_err(|e| e.to_string())?;
                installed.finish(&mut store, Ok(()), |checkpoint, receipt, identity| {
                    assert_eq!(identity, activation);
                    assert_eq!(checkpoint.saved_at_ms, 42);
                    assert_eq!(receipt.generation, 1);
                    window.acknowledge_session_activation(identity)
                })?;
                assert!(!window.needs_session_activation(context.id)?);
                Ok(store)
            })();
            let _ = done_tx.send(result);
        })
        .await
    });
    tokio::time::timeout(LIMIT, engaged_rx).await??;
    let newer = registry.admission.depart()?;
    waiter.abort();
    assert!(waiter.await.is_err());
    assert!(
        tokio::time::timeout(Duration::from_millis(20), newer.drain(LIMIT))
            .await
            .is_err()
    );
    release_tx.send(())?;
    tokio::time::timeout(LIMIT, installed_rx).await??;
    assert!(
        tokio::time::timeout(Duration::from_millis(20), newer.drain(LIMIT))
            .await
            .is_err()
    );
    publish_tx.send(())?;
    let mut store = tokio::time::timeout(LIMIT, done_rx).await???;
    let phase = newer.drain(LIMIT).await?;
    assert!(registry.resume_session(WritePermit::Departure(phase))?.is_none());
    // C can now try to load, but its failure cannot undo B's destination.
    assert!(store.board_viewport_document(Uuid::new_v4(), 0).is_err());
    assert_board(&mut store, context, 1)?;
    Ok(())
}

#[tokio::test]
async fn post_installation_error_is_returned_only_after_durable_acknowledgement() -> TestResult {
    let (mut store, draft, context) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry.prepare_activation(draft, WritePermit::Departure(phase.clone()))?;
    let (installed, ()) = prepared.install(&departure, || ())?;
    let mut published = false;
    let result = installed.finish(
        &mut store,
        Err::<(), _>("revision transaction completion failed".into()),
        |_, _, _| {
            published = true;
            Ok(())
        },
    );
    assert_eq!(result, Err("revision transaction completion failed".into()));
    assert!(published);
    assert_board(&mut store, context, 1)?;
    assert!(registry.resume_session(WritePermit::Departure(phase))?.is_none());
    Ok(())
}

#[tokio::test]
async fn dropped_installed_owner_retains_original_activation_before_any_sqlite_write() -> TestResult {
    let (mut store, draft, context) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry.prepare_activation(draft.clone(), WritePermit::Departure(phase.clone()))?;
    let (installed, ()) = prepared.install(&departure, || ())?;
    drop(installed);
    assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Legacy));
    let mut retry = registry
        .resume_session(WritePermit::Departure(phase))?
        .ok_or("lost owner")?;
    assert_eq!(retry.activation_id(), draft.activation_id);
    assert_eq!(retry.apply(&mut store)?.generation, 1);
    retry.acknowledge(|checkpoint, _| {
        assert_eq!(checkpoint.saved_at_ms, draft.saved_at_ms);
        assert_eq!(checkpoint.destination, draft.destination);
        Ok(())
    })?;
    assert_board(&mut store, context, 1)
}

#[tokio::test]
async fn failed_publication_reuses_generation_and_activation_until_marker_is_acknowledged() -> TestResult {
    let (mut store, draft, context) = fixture()?;
    let activation = draft.activation_id.ok_or("missing identity")?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry.prepare_activation(draft.clone(), WritePermit::Departure(phase.clone()))?;
    let (installed, mut window) = prepared.install(&departure, || {
        let mut window = BoardWindow::new(context);
        window.set_session_activation(activation);
        window
    })?;
    let captured = installed.capture_stamp().ok_or("missing installation stamp")?;
    assert_eq!(captured.installation, activation);
    assert_eq!(captured.sequence, 0);
    let tracking = window.session_tracking.as_mut().ok_or("tracking")?;
    tracking.observe_camera([0.0, 0.0, 0.0]);
    tracking.observe_camera([10.0, 20.0, 1.0]);
    assert!(
        installed
            .finish(&mut store, Ok(()), |_, _, _| Err("emit failed".into()))
            .is_err()
    );
    assert!(window.needs_session_activation(context.id).is_err());
    assert!(matches!(
        registry.prepare_activation(draft, WritePermit::Departure(phase.clone())),
        Err(WriteFailure::Pending)
    ));
    let mut retry = registry
        .resume_session(WritePermit::Departure(phase.clone()))?
        .ok_or("lost owner")?;
    assert_eq!(retry.activation_id(), Some(activation));
    assert_eq!(retry.capture_stamp(), Some(captured));
    let receipt = retry.apply(&mut store)?;
    assert!(receipt.replayed);
    assert_eq!(receipt.generation, 1);
    retry.acknowledge(|checkpoint, _| {
        assert_eq!(checkpoint.saved_at_ms, 42);
        window.acknowledge_session_activation(activation)?;
        window
            .session_tracking
            .as_mut()
            .ok_or("tracking")?
            .acknowledge(captured)?;
        Ok(())
    })?;
    assert!(window.session_tracking.as_ref().ok_or("tracking")?.dirty());
    // The same runtime decision used by host capture prevents a new checkpoint on resync.
    window.rescope(BoardContext {
        scope_generation: 2,
        ..context
    });
    assert!(!window.needs_session_activation(context.id)?);
    assert_board(&mut store, context, 1)?;
    assert_eq!(store.reserve_viewer_session_generation()?, 2);
    assert!(registry.resume_session(WritePermit::Departure(phase))?.is_none());
    Ok(())
}

#[tokio::test]
async fn definitive_first_rejection_after_install_keeps_obligation_and_blocks_next_writer() -> TestResult {
    let (mut store, mut draft, _) = fixture()?;
    draft.board.as_mut().ok_or("missing camera")?.expected_revision = 99;
    let registry = Arc::new(BoardWriteRegistry::default());
    let (departure, phase) = departure(&registry).await?;
    let prepared = registry.prepare_activation(draft.clone(), WritePermit::Departure(phase.clone()))?;
    let (installed, ()) = prepared.install(&departure, || ())?;
    assert!(
        installed
            .finish(&mut store, Ok(()), |_, _, _| Err(
                "invalid checkpoint must not publish".into()
            ))
            .is_err()
    );
    assert!(matches!(
        registry.prepare_activation(draft.clone(), WritePermit::Departure(phase.clone())),
        Err(WriteFailure::Pending)
    ));
    let mut retry = registry
        .resume_session(WritePermit::Departure(phase))?
        .ok_or("lost obligation")?;
    assert_eq!(retry.activation_id(), draft.activation_id);
    assert_eq!(retry.apply(&mut store), Err(WriteFailure::Unconfirmed));
    Ok(())
}

#[tokio::test]
async fn invalid_activation_shapes_are_rejected_before_reservation() -> TestResult {
    let (mut store, draft, _) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let (_departure, phase) = departure(&registry).await?;
    for activation_id in [None, Some(Uuid::nil())] {
        assert!(matches!(
            registry.prepare_activation(
                Draft {
                    activation_id,
                    ..draft.clone()
                },
                WritePermit::Departure(phase.clone())
            ),
            Err(WriteFailure::Rejected("invalidRequest"))
        ));
    }
    assert!(matches!(
        registry.prepare_activation(
            Draft {
                destination: ViewerSessionDestination::Sources,
                board: None,
                ..draft
            },
            WritePermit::Departure(phase.clone())
        ),
        Err(WriteFailure::Rejected("invalidRequest"))
    ));
    assert!(registry.resume_session(WritePermit::Departure(phase))?.is_none());
    assert_eq!(store.reserve_viewer_session_generation()?, 1);
    Ok(())
}
