use super::*;
use catalog_store::{BoardCamera, CatalogStoreConfig};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn create(board: Uuid) -> BoardWriteRequest {
    BoardWriteRequest {
        board_id: board,
        expected_revision: 0,
        operation_id: Uuid::new_v4(),
        command: BoardCommand::CreateDocument {
            name: "Fixture".into(),
        },
    }
}

fn fixture() -> Result<(tempfile::TempDir, CatalogStore), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let store = CatalogStore::open(&CatalogStoreConfig::local_default(
        directory.path().join("catalog.sqlite"),
    ))?;
    Ok((directory, store))
}

#[test]
fn unresolved_write_blocks_all_three_writers_but_not_another_document() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create(Uuid::new_v4());
    drop(registry.admit(request.clone(), WriteOrigin::Document)?);
    for origin in [
        WriteOrigin::Document,
        WriteOrigin::Gesture,
        WriteOrigin::Camera { scope_generation: 3 },
    ] {
        assert!(matches!(
            registry.admit(create(request.board_id), origin),
            Err(WriteFailure::Pending)
        ));
    }
    registry
        .admit(create(Uuid::new_v4()), WriteOrigin::Document)?
        .finish()?;
    assert!(registry.contains(request.board_id, request.operation_id)?);
    Ok(())
}

#[test]
fn retry_requires_original_identity_revision_content_and_origin() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create(Uuid::new_v4());
    drop(registry.admit(request.clone(), WriteOrigin::Document)?);
    let mut changed = request.clone();
    changed.expected_revision += 1;
    assert!(matches!(
        registry.admit(changed, WriteOrigin::Document),
        Err(WriteFailure::ChangedEnvelope)
    ));
    let mut changed = request.clone();
    changed.command = BoardCommand::Rename {
        name: "Different".into(),
    };
    assert!(matches!(
        registry.admit(changed, WriteOrigin::Document),
        Err(WriteFailure::ChangedEnvelope)
    ));
    let mut changed = request.clone();
    changed.board_id = Uuid::new_v4();
    assert!(matches!(
        registry.admit(changed, WriteOrigin::Document),
        Err(WriteFailure::ChangedEnvelope)
    ));
    assert!(matches!(
        registry.admit(request.clone(), WriteOrigin::Gesture),
        Err(WriteFailure::ChangedEnvelope)
    ));
    let retry = registry.admit(request.clone(), WriteOrigin::Document)?;
    assert!(retry.is_retry());
    assert_eq!(retry.request().operation_id, request.operation_id);
    retry.finish()?;
    Ok(())
}

#[test]
fn simultaneous_retry_cannot_run_twice() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create(Uuid::new_v4());
    let first = registry.admit(request.clone(), WriteOrigin::Document)?;
    let other_registry = Arc::clone(&registry);
    let other_request = request.clone();
    let result = std::thread::spawn(move || {
        matches!(
            other_registry.admit(other_request, WriteOrigin::Document),
            Err(WriteFailure::Pending)
        )
    })
    .join()
    .map_err(|_| "admission thread panicked")?;
    assert!(result);
    drop(first);
    registry.admit(request, WriteOrigin::Document)?.finish()?;
    Ok(())
}

#[test]
fn post_commit_failure_retains_receipt_until_native_acknowledgement() -> TestResult {
    let (_directory, mut store) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create(Uuid::new_v4());
    let mut first = registry.admit(request.clone(), WriteOrigin::Document)?;
    let receipt = first.apply(&mut store, 1, || Ok(()))?;
    drop(first); // status or host acknowledgement failed after the durable commit
    assert!(registry.contains(request.board_id, request.operation_id)?);
    let mut retry = registry.admit(request.clone(), WriteOrigin::Document)?;
    let replay = retry.apply(&mut store, 2, || Err(CatalogError::InvalidBoardOperation))?;
    assert!(replay.replayed);
    assert_eq!(replay.committed_revision, receipt.committed_revision);
    assert_eq!(
        store.board_document(request.board_id)?.revision,
        receipt.committed_revision
    );
    retry.finish()?;
    assert!(!registry.contains(request.board_id, request.operation_id)?);
    Ok(())
}

#[test]
fn commit_with_lost_receipt_is_reconciled_before_a_changed_scope_fence() -> TestResult {
    let (_directory, mut store) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create(Uuid::new_v4());
    let first = registry.admit(request.clone(), WriteOrigin::Gesture)?;
    store.apply_board_operation(
        request.board_id,
        request.expected_revision,
        request.operation_id,
        &request.command,
        1,
    )?;
    drop(first); // simulate loss between SQLite commit and registry receipt publication
    let mut retry = registry.admit(request.clone(), WriteOrigin::Gesture)?;
    assert!(
        retry
            .apply(&mut store, 2, || Err(CatalogError::InvalidBoardOperation))?
            .replayed
    );
    retry.finish()?;
    assert_eq!(store.board_document(request.board_id)?.revision, 0);
    Ok(())
}

#[test]
fn rejection_releases_first_attempt_but_never_erases_an_unknown_outcome() -> TestResult {
    let (_directory, mut store) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut request = create(Uuid::new_v4());
    request.expected_revision = 9;
    let mut first = registry.admit(request.clone(), WriteOrigin::Document)?;
    assert_eq!(
        first.apply(&mut store, 1, || Ok(())),
        Err(WriteFailure::Rejected("revision"))
    );
    assert!(!registry.contains(request.board_id, request.operation_id)?);
    drop(first);
    drop(registry.admit(request.clone(), WriteOrigin::Document)?);
    let mut retry = registry.admit(request.clone(), WriteOrigin::Document)?;
    assert_eq!(
        retry.apply(&mut store, 2, || Ok(())),
        Err(WriteFailure::Unconfirmed)
    );
    drop(retry);
    assert!(registry.contains(request.board_id, request.operation_id)?);
    Ok(())
}

#[test]
fn expired_receipt_after_unknown_commit_stays_unconfirmed() -> TestResult {
    let (directory, mut store) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create(Uuid::new_v4());
    let first = registry.admit(request.clone(), WriteOrigin::Document)?;
    store.apply_board_operation(request.board_id, 0, request.operation_id, &request.command, 1)?;
    drop(first);
    // An external/older writer can ignore our owner protocol and prune the durable receipt.
    let connection = rusqlite::Connection::open(directory.path().join("catalog.sqlite"))?;
    connection.execute(
        "DELETE FROM board_operation_receipts WHERE operation_id=?1",
        [request.operation_id],
    )?;
    let mut retry = registry.admit(request.clone(), WriteOrigin::Document)?;
    assert_eq!(
        retry.apply(&mut store, 2, || Ok(())),
        Err(WriteFailure::Unconfirmed)
    );
    drop(retry);
    assert!(matches!(
        registry.admit(create(request.board_id), WriteOrigin::Document),
        Err(WriteFailure::Pending)
    ));
    assert_eq!(store.board_document(request.board_id)?.revision, 0);
    Ok(())
}

#[test]
fn camera_retry_uses_original_envelope_and_noop_does_not_advance_revision() -> TestResult {
    let (_directory, mut store) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create(Uuid::new_v4());
    store.apply_board_operation(request.board_id, 0, request.operation_id, &request.command, 1)?;
    let camera = BoardCamera::new(120.0, -90.0, 2.0)?;
    let save = BoardWriteRequest {
        board_id: request.board_id,
        expected_revision: 0,
        operation_id: Uuid::new_v4(),
        command: BoardCommand::SaveCamera { camera },
    };
    let origin = WriteOrigin::Camera { scope_generation: 7 };
    let mut first = registry.admit(save.clone(), origin)?;
    let committed = first.apply_camera(&mut store, 2)?;
    assert_eq!(committed.revision, 1);
    assert!(
        committed
            .proof
            .is_some_and(|proof| proof.matches(save.board_id, 0, 1))
    );
    drop(first);
    let (retained, generation) = registry
        .pending_camera(request.board_id)?
        .ok_or("missing camera")?;
    assert_eq!(retained.operation_id, save.operation_id);
    assert_eq!(generation, 7);
    let mut retry = registry.admit(retained, origin)?;
    assert_eq!(retry.apply_camera(&mut store, 3)?, committed);
    retry.finish()?;
    let mut next = save;
    next.operation_id = Uuid::new_v4();
    next.expected_revision = 1;
    let mut unchanged = registry.admit(next, origin)?;
    assert_eq!(
        unchanged.apply_camera(&mut store, 4)?,
        CameraWriteReceipt {
            revision: 1,
            proof: None
        }
    );
    unchanged.finish()?;
    assert_eq!(store.board_document(request.board_id)?.camera, camera);
    assert_eq!(store.board_document(request.board_id)?.revision, 1);
    Ok(())
}

#[tokio::test]
async fn cancelled_ipc_cannot_release_the_blocking_producer_or_skip_its_ack() -> TestResult {
    let (directory, _store) = fixture()?;
    let path = directory.path().join("catalog.sqlite");
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create(Uuid::new_v4());
    let operation = registry.admit(request.clone(), WriteOrigin::Document)?;
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let acknowledged = Arc::new(AtomicU64::new(u64::MAX));
    let native_ack = Arc::clone(&acknowledged);
    let ipc = tokio::spawn(async move {
        operation
            .spawn(move |mut operation| {
                let result = (|| -> Result<(), String> {
                    entered_tx.send(()).map_err(|()| "no admission observer")?;
                    release_rx
                        .recv_timeout(Duration::from_secs(10))
                        .map_err(|e| e.to_string())?;
                    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path))
                        .map_err(|e| e.to_string())?;
                    let receipt = operation
                        .apply(&mut store, 1, || Ok(()))
                        .map_err(|e| e.to_string())?;
                    native_ack.store(receipt.current_revision, Ordering::Release);
                    operation.finish().map_err(|e| e.to_string())
                })();
                let _ = done_tx.send(result);
            })
            .await
    });
    tokio::time::timeout(Duration::from_secs(10), entered_rx).await??;
    ipc.abort();
    assert!(ipc.await.is_err_and(|e| e.is_cancelled()));
    assert!(matches!(
        registry.admit(request.clone(), WriteOrigin::Document),
        Err(WriteFailure::Pending)
    ));
    release_tx.send(())?;
    tokio::time::timeout(Duration::from_secs(10), done_rx).await???;
    assert_eq!(acknowledged.load(Ordering::Acquire), 0);
    assert!(!registry.contains(request.board_id, request.operation_id)?);
    Ok(())
}

#[test]
fn capacity_is_bounded_without_evicting_unknown_operations() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let first = create(Uuid::new_v4());
    drop(registry.admit(first.clone(), WriteOrigin::Document)?);
    for _ in 1..MAX_PENDING_BOARDS {
        drop(registry.admit(create(Uuid::new_v4()), WriteOrigin::Document)?);
    }
    assert!(matches!(
        registry.admit(create(Uuid::new_v4()), WriteOrigin::Document),
        Err(WriteFailure::Capacity)
    ));
    assert!(registry.contains(first.board_id, first.operation_id)?);
    registry.admit(first, WriteOrigin::Document)?.finish()?;
    registry
        .admit(create(Uuid::new_v4()), WriteOrigin::Document)?
        .finish()?;
    Ok(())
}

#[test]
fn finished_guard_cannot_clear_or_write_over_a_new_owner() -> TestResult {
    let (_directory, mut store) = fixture()?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let request = create(Uuid::new_v4());
    let mut first = registry.admit(request.clone(), WriteOrigin::Document)?;
    assert_eq!(
        first.reject::<()>("invalidRequest"),
        Err(WriteFailure::Rejected("invalidRequest"))
    );
    let next = registry.admit(request.clone(), WriteOrigin::Document)?;
    assert_eq!(
        first.apply(&mut store, 1, || Ok(())),
        Err(WriteFailure::Unavailable)
    );
    first.finish()?;
    assert!(registry.contains(request.board_id, request.operation_id)?);
    next.finish()?;
    Ok(())
}

#[test]
fn byte_capacity_does_not_evict_a_retained_envelope() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut request = create(Uuid::new_v4());
    request.command = BoardCommand::Rename {
        name: "x".repeat(1024 * 1024),
    };
    drop(registry.admit(request.clone(), WriteOrigin::Document)?);
    for _ in 1..31 {
        let mut next = request.clone();
        next.board_id = Uuid::new_v4();
        next.operation_id = Uuid::new_v4();
        drop(registry.admit(next, WriteOrigin::Document)?);
    }
    let mut next = request.clone();
    next.board_id = Uuid::new_v4();
    next.operation_id = Uuid::new_v4();
    assert!(matches!(
        registry.admit(next, WriteOrigin::Document),
        Err(WriteFailure::Capacity)
    ));
    assert!(registry.contains(request.board_id, request.operation_id)?);
    registry.admit(request, WriteOrigin::Document)?.finish()?;
    Ok(())
}
