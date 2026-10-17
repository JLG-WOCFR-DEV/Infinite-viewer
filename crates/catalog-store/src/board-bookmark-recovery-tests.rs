//! Real process termination at the existing bookmark transaction boundaries.
//! This proves catalogue durability, not native window close or automatic restoration.
use super::*;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CHILD_TEST: &str = "board_operations::tests::bookmark_recovery::bookmark_crash_child";

fn saved_camera() -> Result<BoardCamera, CatalogError> {
    BoardCamera::new(-900_000_000.125, 800_000_000.375, -7.25)
}

fn pending_camera() -> Result<BoardCamera, CatalogError> {
    BoardCamera::new(700_000_000.625, -600_000_000.875, 4.5)
}

/// Own only the child we spawned. Reap it even if an assertion or barrier read fails.
struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn stop_at_barrier(child: &mut OwnedChild, barrier: &Path) -> TestResult {
    let started = Instant::now();
    while !barrier.is_file() {
        if let Some(status) = child.0.try_wait()? {
            return Err(format!("bookmark child exited before its barrier: {status}").into());
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err("bookmark child barrier timeout".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.0.kill()?;
    let status = child.0.wait()?;
    assert!(!status.success());
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(9));
    }
    Ok(())
}

fn fixture(store: &mut CatalogStore) -> Result<Uuid, CatalogError> {
    let board = document(store)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let note = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        store,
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
                    text: "Texte conservé — été".into(),
                    transform: transform(10.0)?,
                },
            ],
        },
    )?;
    apply(
        store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::SetNote {
                id: note,
                text: "Texte rétabli — été".into(),
            }],
        },
    )?;
    apply(store, board, &BoardCommand::Undo)?;
    apply(
        store,
        board,
        &BoardCommand::SaveCamera {
            camera: saved_camera()?,
        },
    )?;
    Ok(board)
}

#[test]
#[ignore = "owned child process used only by bookmark recovery tests"]
fn bookmark_crash_child() -> TestResult {
    let path = std::env::var_os("INFINITE_VIEWER_BOOKMARK_DATABASE").ok_or("missing owned database")?;
    let barrier = std::env::var_os("INFINITE_VIEWER_BOOKMARK_BARRIER").ok_or("missing owned barrier")?;
    let board = Uuid::parse_str(&std::env::var("INFINITE_VIEWER_BOOKMARK_BOARD")?)?;
    let operation = Uuid::parse_str(&std::env::var("INFINITE_VIEWER_BOOKMARK_OPERATION")?)?;
    let target = match std::env::var("INFINITE_VIEWER_BOOKMARK_STAGE")?.as_str() {
        "mutation" => OperationStep::MutationAndHistory,
        "receipt" => OperationStep::ReceiptAndRevision,
        "committed" => OperationStep::Committed,
        _ => return Err("invalid bookmark crash stage".into()),
    };
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path.into()))?;
    store.apply_board_operation_with_hook(
        board,
        4,
        operation,
        &BoardCommand::SaveCamera {
            camera: pending_camera()?,
        },
        20,
        &mut |actual| {
            if std::mem::discriminant(&actual) == std::mem::discriminant(&target) {
                std::fs::write(&barrier, b"bookmark transaction reached").map_err(CatalogError::Io)?;
                loop {
                    std::thread::park_timeout(Duration::from_millis(100));
                }
            }
            Ok(())
        },
    )?;
    Err("bookmark child escaped its controlled barrier".into())
}

fn interrupted_bookmark(stage: &str) -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = fixture(&mut store)?;
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    let before = state_hash::digest(&store.connection)?;
    assert_eq!(store.board_document(board)?.revision, 4);
    assert_eq!(store.board_history_status(board)?.undo_count, 1);
    assert_eq!(store.board_history_status(board)?.redo_count, 1);
    drop(store);

    let operation = Uuid::new_v4();
    let barrier = folder.path().join("barrier");
    let mut child = OwnedChild(
        Command::new(std::env::current_exe()?)
            .args([CHILD_TEST, "--exact", "--ignored"])
            .env("INFINITE_VIEWER_BOOKMARK_DATABASE", &config.database_path)
            .env("INFINITE_VIEWER_BOOKMARK_BARRIER", &barrier)
            .env("INFINITE_VIEWER_BOOKMARK_BOARD", board.to_string())
            .env("INFINITE_VIEWER_BOOKMARK_OPERATION", operation.to_string())
            .env("INFINITE_VIEWER_BOOKMARK_STAGE", stage)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    stop_at_barrier(&mut child, &barrier)?;
    let mut store = CatalogStore::open(&config)?;
    let committed = stage == "committed";
    let recovered = store.board_document(board)?;
    assert_eq!(recovered.revision, if committed { 5 } else { 4 });
    assert_eq!(
        recovered.camera,
        if committed {
            pending_camera()?
        } else {
            saved_camera()?
        }
    );
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, nodes);
    assert_eq!(store.board_history_status(board)?.undo_count, 1);
    assert_eq!(store.board_history_status(board)?.redo_count, 1);
    let recovered_hash = state_hash::digest(&store.connection)?;
    if !committed {
        // Includes the receipt, history cursor, nodes, sources and spatial tables.
        assert_eq!(recovered_hash, before);
    }
    let command = BoardCommand::SaveCamera {
        camera: pending_camera()?,
    };
    let receipt = store.apply_board_operation(board, 4, operation, &command, 30)?;
    assert_eq!(receipt.replayed, committed);
    assert_eq!(receipt.committed_revision, 5);
    assert_eq!(receipt.current_revision, 5);
    if committed {
        assert_eq!(state_hash::digest(&store.connection)?, recovered_hash);
    }
    let accepted = state_hash::digest(&store.connection)?;
    assert!(
        store
            .apply_board_operation(board, 4, operation, &command, 40)?
            .replayed
    );
    assert_eq!(state_hash::digest(&store.connection)?, accepted);
    drop(store);

    // Restart again before exercising the durable redo branch.
    let mut store = CatalogStore::open(&config)?;
    apply(&mut store, board, &BoardCommand::Redo)?;
    let restored = store.board_nodes_page(board, None, 256)?.nodes;
    assert!(
        restored
            .iter()
            .any(|node| node.text.as_deref() == Some("Texte rétabli — été"))
    );
    assert_eq!(store.board_document(board)?.camera, pending_camera()?);
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, nodes);
    assert_eq!(store.board_document(board)?.camera, pending_camera()?);
    store.quick_check()?;
    let foreign_keys: i64 =
        store
            .connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?;
    assert_eq!(foreign_keys, 0);
    Ok(())
}

#[test]
fn camera_mutation_before_commit_is_rolled_back_after_process_stop() -> TestResult {
    interrupted_bookmark("mutation")
}
#[test]
fn camera_receipt_before_commit_is_rolled_back_after_process_stop() -> TestResult {
    interrupted_bookmark("receipt")
}
#[test]
fn camera_commit_survives_process_stop_without_ack_or_redo_loss() -> TestResult {
    interrupted_bookmark("committed")
}

#[test]
fn older_bookmark_receipt_cannot_replace_a_newer_camera_after_reopen() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = fixture(&mut store)?;
    let operation = Uuid::new_v4();
    let command = BoardCommand::SaveCamera {
        camera: pending_camera()?,
    };
    store.apply_board_operation(board, 4, operation, &command, 20)?;
    apply(
        &mut store,
        board,
        &BoardCommand::SaveCamera {
            camera: saved_camera()?,
        },
    )?;
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    let before = state_hash::digest(&store.connection)?;
    let receipt = store.apply_board_operation(board, 4, operation, &command, 30)?;
    assert!(receipt.replayed);
    assert_eq!(receipt.committed_revision, 5);
    assert_eq!(receipt.current_revision, 6);
    assert_eq!(state_hash::digest(&store.connection)?, before);
    assert!(matches!(
        store.apply_board_operation(board, 4, Uuid::new_v4(), &command, 30),
        Err(CatalogError::BoardRevisionConflict)
    ));
    assert_eq!(state_hash::digest(&store.connection)?, before);
    assert_eq!(store.board_document(board)?.camera, saved_camera()?);
    assert_eq!(store.board_history_status(board)?.redo_count, 1);
    store.quick_check()?;
    Ok(())
}
