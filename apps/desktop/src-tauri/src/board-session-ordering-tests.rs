use super::*;
use crate::board_write_registry::{MAX_PENDING_BOARDS, MAX_PENDING_BYTES};
use catalog_store::{CatalogStoreConfig, ViewerSessionCameraMode};

fn view(draft: &mut Draft) -> Result<(), &'static str> {
    draft.board.as_mut().ok_or("board")?.camera_mode = ViewerSessionCameraMode::View;
    Ok(())
}

fn rename(draft: &Draft) -> Result<BoardWriteRequest, &'static str> {
    Ok(BoardWriteRequest {
        board_id: board_id(draft)?,
        expected_revision: 0,
        operation_id: Uuid::new_v4(),
        command: BoardCommand::Rename {
            name: "Queued name".into(),
        },
    })
}

#[tokio::test]
async fn reservation_precedes_capture_and_timeout_does_not_claim_execution() -> TestResult {
    let (mut store, _) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
    let id = reservation.id();
    assert!(matches!(
        registry.admit(create(), WriteOrigin::Document),
        Err(WriteFailure::Pending)
    ));
    assert!(matches!(
        registry.resume_session_owner(id, permit(&registry)?),
        Err(WriteFailure::Pending)
    ));
    let request = create();
    let queued = registry.queue(request.clone(), WriteOrigin::Document, false)?;
    assert!(
        matches!(queued.wait_for_test(Duration::ZERO).await, Err(WriteFailure::CheckpointBlocked(owner)) if owner == id)
    );
    drop(reservation);
    assert!(matches!(
        registry.reserve_session(ReservationKind::View, permit(&registry)?),
        Err(WriteFailure::Pending)
    ));
    let mut writer = registry
        .queue(request.clone(), WriteOrigin::Document, false)?
        .wait_for_test(Duration::ZERO)
        .await?;
    assert!(!writer.is_retry());
    assert_eq!(
        writer.reject::<()>("invalidRequest"),
        Err(WriteFailure::Rejected("invalidRequest"))
    );
    assert!(!registry.contains(request.board_id, request.operation_id)?);
    assert_eq!(store.reserve_viewer_session_generation()?, 1);
    Ok(())
}

#[tokio::test]
async fn invalid_capture_releases_reservation_and_wakes_the_original_command() -> TestResult {
    let (_store, draft) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
    let request = create();
    let queued = registry.queue(request.clone(), WriteOrigin::Document, false)?;
    let (send, receive) = tokio::sync::oneshot::channel();
    let waiter = queued.spawn(move |ready| async move {
        let result = ready.and_then(|guard| {
            let identity = guard.request().operation_id;
            guard.finish()?;
            Ok(identity)
        });
        let _ = send.send(result);
    });
    tokio::task::yield_now().await;
    // A Document draft cannot bind a View reservation. No generation was reserved.
    assert!(matches!(
        reservation.bind(draft),
        Err(WriteFailure::Rejected("invalidRequest"))
    ));
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), receive).await???,
        request.operation_id
    );
    waiter.await?;
    Ok(())
}

#[tokio::test]
async fn lost_ipc_waiter_keeps_owned_content_until_view_publication() -> TestResult {
    let (mut store, mut draft) = fixture()?;
    view(&mut draft)?;
    let request = rename(&draft)?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
    let queued = registry.queue(request.clone(), WriteOrigin::Document, false)?;
    let (send, receive) = tokio::sync::oneshot::channel();
    let waiter = queued.spawn(move |ready| async move {
        let _ = send.send(ready);
    });
    drop(waiter); // Drop only the transport waiter; the accepted producer remains alive.
    let mut session = reservation.bind(draft)?;
    let receipt = session.apply(&mut store)?;
    assert_eq!(receipt.current_revision, Some(0));
    assert!(matches!(registry.unresolved(), Err(WriteFailure::Pending)));
    session.acknowledge(|_, _| Ok(()))?;
    let mut operation = tokio::time::timeout(Duration::from_secs(1), receive).await???;
    assert_eq!(operation.request().operation_id, request.operation_id);
    assert_eq!(operation.request().expected_revision, 0);
    assert_eq!(
        serde_json::to_vec(&operation.request().command)?,
        serde_json::to_vec(&request.command)?
    );
    assert!(matches!(
        registry.reserve_session(ReservationKind::View, permit(&registry)?),
        Err(WriteFailure::Pending)
    ));
    assert_eq!(operation.apply(&mut store, 50, || Ok(()))?.current_revision, 1);
    operation.finish()?;
    assert_eq!(store.board_document(request.board_id)?.name, "Queued name");
    Ok(())
}

#[tokio::test]
async fn failed_publication_retains_both_envelopes_and_only_exact_owner_can_resume() -> TestResult {
    let (mut store, mut draft) = fixture()?;
    view(&mut draft)?;
    let request = rename(&draft)?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
    let id = reservation.id();
    let mut first = reservation.bind(draft)?;
    let queued = registry.queue(request.clone(), WriteOrigin::Document, false)?;
    first.apply(&mut store)?;
    assert!(first.acknowledge(|_, _| Err("lost publication".into())).is_err());
    assert!(
        matches!(queued.wait_for_test(Duration::from_secs(1)).await, Err(WriteFailure::CheckpointBlocked(owner)) if owner == id)
    );
    assert!(matches!(
        registry.resume_session_owner(Uuid::new_v4(), permit(&registry)?),
        Err(WriteFailure::ChangedEnvelope)
    ));
    let mut retry = registry
        .resume_session_owner(id, permit(&registry)?)?
        .ok_or("retry")?;
    assert!(retry.apply(&mut store)?.replayed);
    retry.acknowledge(|_, _| Ok(()))?;
    let mut operation = registry
        .queue(request, WriteOrigin::Document, false)?
        .wait_for_test(Duration::ZERO)
        .await?;
    assert!(!operation.is_retry());
    assert_eq!(operation.apply(&mut store, 50, || Ok(()))?.current_revision, 1);
    operation.finish()?;
    assert_eq!(store.reserve_viewer_session_generation()?, 2);
    Ok(())
}

#[tokio::test]
async fn cancelled_wait_is_not_execution_but_never_clears_prior_uncertainty() -> TestResult {
    for prior in [false, true] {
        let registry = Arc::new(BoardWriteRegistry::default());
        let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
        let request = create();
        drop(registry.queue(request.clone(), WriteOrigin::Document, prior)?);
        drop(reservation);
        let mut operation = registry
            .queue(request.clone(), WriteOrigin::Document, false)?
            .wait_for_test(Duration::ZERO)
            .await?;
        assert_eq!(operation.is_retry(), prior);
        assert_eq!(
            operation.reject::<()>("revision"),
            Err(if prior {
                WriteFailure::Unconfirmed
            } else {
                WriteFailure::Rejected("revision")
            })
        );
        assert_eq!(registry.contains(request.board_id, request.operation_id)?, prior);
    }
    Ok(())
}

#[tokio::test]
async fn concurrent_retry_updates_uncertainty_before_and_after_promotion() -> TestResult {
    for after_promotion in [false, true] {
        let registry = Arc::new(BoardWriteRegistry::default());
        let request = create();
        let queued = registry.queue(request.clone(), WriteOrigin::Document, false)?;
        if !after_promotion {
            assert!(matches!(
                registry.queue(request.clone(), WriteOrigin::Document, true),
                Err(WriteFailure::Pending)
            ));
        }
        let mut operation = queued.wait_for_test(Duration::ZERO).await?;
        assert_eq!(operation.is_retry(), !after_promotion);
        if after_promotion {
            assert!(matches!(
                registry.queue(request.clone(), WriteOrigin::Document, true),
                Err(WriteFailure::Pending)
            ));
        }
        assert_eq!(operation.reject::<()>("revision"), Err(WriteFailure::Unconfirmed));
        assert!(registry.contains(request.board_id, request.operation_id)?);
    }
    Ok(())
}

#[tokio::test]
async fn completed_commit_with_lost_reply_and_expired_receipt_is_never_rejected() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("catalog.sqlite");
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create();
    let mut first = registry.admit(request.clone(), WriteOrigin::Document)?;
    first.apply(&mut store, 1, || Ok(()))?;
    first.finish()?; // Lost IPC reply after native finish: registry no longer knows the UUID.
    rusqlite::Connection::open(path)?.execute(
        "DELETE FROM board_operation_receipts WHERE operation_id=?1",
        [request.operation_id],
    )?;
    let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
    let queued = registry.queue(request.clone(), WriteOrigin::Document, true)?;
    drop(reservation);
    let mut retry = queued.wait_for_test(Duration::ZERO).await?;
    assert_eq!(
        retry.apply(&mut store, 2, || Ok(())),
        Err(WriteFailure::Unconfirmed)
    );
    assert!(registry.contains(request.board_id, request.operation_id)?);
    Ok(())
}

#[test]
fn queued_entries_share_capacity_envelope_and_permit_checks() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
    let request = create();
    let foreign = Arc::new(BoardWriteRegistry::default());
    assert!(matches!(
        registry.queue_with_permit(request.clone(), WriteOrigin::Document, false, permit(&foreign)?),
        Err(WriteFailure::Unavailable)
    ));
    drop(registry.queue(request.clone(), WriteOrigin::Document, false)?);
    let mut changed = request.clone();
    changed.expected_revision = 1;
    assert!(matches!(
        registry.queue(changed, WriteOrigin::Document, true),
        Err(WriteFailure::ChangedEnvelope)
    ));
    let mut changed = request.clone();
    changed.board_id = Uuid::new_v4();
    assert!(matches!(
        registry.queue(changed, WriteOrigin::Document, false),
        Err(WriteFailure::ChangedEnvelope)
    ));
    assert!(matches!(
        registry.queue(request, WriteOrigin::Gesture, false),
        Err(WriteFailure::ChangedEnvelope)
    ));
    for _ in 1..MAX_PENDING_BOARDS {
        drop(registry.queue(create(), WriteOrigin::Document, false)?);
    }
    assert!(matches!(
        registry.queue(create(), WriteOrigin::Document, false),
        Err(WriteFailure::Capacity)
    ));
    assert_eq!(registry.unresolved()?.len(), MAX_PENDING_BOARDS);
    drop(reservation);
    Ok(())
}

#[test]
fn queued_entries_enforce_shared_byte_limit_and_document_exclusion() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let (_store, draft) = fixture()?;
    let session = registry.admit_session(draft, permit(&registry)?)?;
    assert!(matches!(
        registry.queue(create(), WriteOrigin::Document, false),
        Err(WriteFailure::Pending)
    ));
    drop(session);
    let registry = Arc::new(BoardWriteRegistry::default());
    let reservation = registry.reserve_session(ReservationKind::View, permit(&registry)?)?;
    let mut accepted = 0;
    loop {
        let mut request = create();
        request.command = BoardCommand::Rename {
            name: "x".repeat(1024 * 1024),
        };
        match registry.queue(request, WriteOrigin::Document, false) {
            Ok(queued) => {
                accepted += 1;
                drop(queued);
            }
            Err(WriteFailure::Capacity) => break,
            Err(error) => return Err(error.into()),
        }
        assert!(accepted < MAX_PENDING_BOARDS);
    }
    assert_eq!(accepted, MAX_PENDING_BYTES / (1024 * 1024) - 1);
    drop(reservation);
    Ok(())
}

#[tokio::test]
async fn departure_drains_then_reconciles_session_before_retained_gesture_and_size() -> TestResult {
    for scale in [false, true] {
        let (mut store, mut draft) = fixture()?;
        view(&mut draft)?;
        let id = board_id(&draft)?;
        let registry = Arc::new(BoardWriteRegistry::default());
        let mut session = registry.admit_session(draft, permit(&registry)?)?;
        let request = BoardWriteRequest {
            board_id: id,
            expected_revision: 0,
            operation_id: Uuid::new_v4(),
            command: if scale {
                BoardCommand::ScaleSelection {
                    selection: BoardSelectionToken::all(),
                    anchor: [0.0, 0.0],
                    factor: 2.0,
                }
            } else {
                BoardCommand::TranslateSelection {
                    selection: BoardSelectionToken::all(),
                    delta: [1.0, 2.0],
                }
            },
        };
        let queued = registry.queue(request.clone(), WriteOrigin::Gesture, false)?;
        let departure = registry.admission.depart()?;
        assert!(departure.drain(Duration::ZERO).await.is_err());
        session.apply(&mut store)?;
        assert!(
            session
                .acknowledge(|_, _| Err("publication lost".into()))
                .is_err()
        );
        assert!(matches!(
            queued.wait_for_test(Duration::ZERO).await,
            Err(WriteFailure::CheckpointBlocked(_))
        ));
        let phase = departure.drain(Duration::from_secs(1)).await?;
        let permit = WritePermit::Departure(phase);
        assert!(matches!(
            registry.admit_with_permit(request.clone(), WriteOrigin::Gesture, permit.clone()),
            Err(WriteFailure::Pending)
        ));
        let mut retry = registry.resume_session(permit.clone())?.ok_or("session")?;
        assert!(retry.apply(&mut store)?.replayed);
        retry.acknowledge(|_, _| Ok(()))?;
        let mut operation = registry
            .queue_with_permit(request.clone(), WriteOrigin::Gesture, false, permit)?
            .wait_for_test(Duration::ZERO)
            .await?;
        assert_eq!(
            serde_json::to_vec(&operation.request().command)?,
            serde_json::to_vec(&request.command)?
        );
        // The empty selection is a definitive refusal, not an earlier unknown mutation.
        assert_eq!(
            operation.reject::<()>("invalidRequest"),
            Err(WriteFailure::Rejected("invalidRequest"))
        );
        drop(operation);
        assert!(!registry.contains(id, request.operation_id)?);
        departure.current()?;
    }
    Ok(())
}

#[tokio::test]
async fn concurrent_promotion_and_retry_have_only_one_producer() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create();
    let queued = registry.queue(request.clone(), WriteOrigin::Document, false)?;
    let race_registry = Arc::clone(&registry);
    let retry_request = request.clone();
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let retry_barrier = Arc::clone(&barrier);
    let retry = std::thread::spawn(move || {
        retry_barrier.wait();
        matches!(
            race_registry.queue(retry_request, WriteOrigin::Document, true),
            Err(WriteFailure::Pending)
        )
    });
    barrier.wait();
    let mut operation = queued.wait_for_test(Duration::ZERO).await?;
    assert!(retry.join().map_err(|_| "retry thread panicked")?);
    assert_eq!(operation.reject::<()>("revision"), Err(WriteFailure::Unconfirmed));
    assert!(registry.contains(request.board_id, request.operation_id)?);
    Ok(())
}
