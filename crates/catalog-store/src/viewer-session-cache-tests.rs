use super::*;

#[test]
fn actual_commit_failure_rolls_back_and_retained_envelope_retries_exactly() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let original = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&original)?;
    let before = store.board_document(board)?;
    let bytes = stored_bytes(&store)?;
    let mut next = checkpoint(&mut store, board)?;
    next.board.as_mut().ok_or("board")?.camera = BoardCamera::new(-42.0, 12.0, 1.0)?;
    store.connection.execute_batch(
        "CREATE TABLE commit_guard(value INTEGER REFERENCES viewer_session_clock(singleton) DEFERRABLE INITIALLY DEFERRED);
         CREATE TRIGGER reject_session_commit AFTER UPDATE ON viewer_session BEGIN INSERT INTO commit_guard VALUES(2); END;",
    )?;
    let mut session_written = false;
    let mut committed = false;
    let result = store.checkpoint_viewer_session_with_hook(&next, &mut |step| {
        session_written |= step == CheckpointStep::SessionWritten;
        committed |= step == CheckpointStep::Committed;
        Ok(())
    });
    assert!(matches!(
        result,
        Err(CatalogError::Sqlite(rusqlite::Error::SqliteFailure(_, _)))
    ));
    assert!(
        session_written && !committed,
        "failure must originate from COMMIT itself"
    );
    assert_eq!(store.board_document(board)?, before);
    assert_eq!(stored_bytes(&store)?, bytes);
    assert!(matches!(
        store.read_viewer_session()?,
        ViewerSessionRead::Ready(ViewerSessionRestore { generation: 1, .. })
    ));
    store
        .connection
        .execute_batch("DROP TRIGGER reject_session_commit")?;
    let receipt = store.checkpoint_viewer_session(&next)?;
    assert!(!receipt.replayed);
    assert_eq!(receipt.generation, next.generation);
    assert_eq!(receipt.committed_revision, Some(before.revision + 1));
    let replay = store.checkpoint_viewer_session(&next)?;
    assert!(replay.replayed);
    assert_eq!(replay.committed_revision, receipt.committed_revision);
    assert_eq!(ready(&mut store)?.generation, next.generation);
    Ok(())
}

#[test]
fn cached_validation_checks_every_stored_field_and_never_repairs_corruption() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let request = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&request)?;
    let (destination, hash, sum) = stored_bytes(&store)?;
    store
        .connection
        .execute("UPDATE viewer_session_clock SET generation=2", [])?;
    for sql in [
        "UPDATE viewer_session SET format=2",
        "UPDATE viewer_session SET generation=2",
        "UPDATE viewer_session SET destination='{\"kind\":\"sources\"}'",
        "UPDATE viewer_session SET request_hash=zeroblob(32)",
        "UPDATE viewer_session SET committed_revision=2",
        "UPDATE viewer_session SET checksum=zeroblob(32)",
    ] {
        store.connection.execute("UPDATE viewer_session SET format=1,generation=1,destination=?1,request_hash=?2,committed_revision=1,checksum=?3", params![destination,hash,sum])?;
        assert!(matches!(
            store.read_viewer_session()?,
            ViewerSessionRead::Ready(_)
        ));
        store.connection.execute(sql, [])?;
        let changes = store.connection.total_changes();
        assert!(matches!(
            store.read_viewer_session()?,
            ViewerSessionRead::Corrupt | ViewerSessionRead::UnknownFormat(2)
        ));
        assert!(store.reserve_viewer_session_generation().is_err());
        assert!(store.checkpoint_viewer_session(&request).is_err());
        assert_eq!(store.connection.total_changes(), changes);
        assert!(store.viewer_session_cache.entry.is_none());
    }
    Ok(())
}

#[test]
fn cold_reads_validate_once_and_external_writes_invalidate_without_caching_document_state() -> TestResult {
    let dir = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(dir.path().join("cached.sqlite3"));
    let mut writer = CatalogStore::open(&config)?;
    let board = create(&mut writer)?;
    let request = checkpoint(&mut writer, board)?;
    writer.checkpoint_viewer_session(&request)?;
    let mut reader = CatalogStore::open(&config)?;
    let (_, work) = phase_probe::capture(|| reader.read_viewer_session())?;
    assert_eq!(
        work.decoded_sessions, 1,
        "a new connection must validate durable bytes"
    );
    note(&mut writer, board)?;
    let (read, work) = phase_probe::capture(|| reader.read_viewer_session())?;
    assert_eq!(work.decoded_sessions, 0);
    let ViewerSessionRead::Ready(ViewerSessionRestore {
        destination: ViewerSessionRestoredDestination::Board(restored),
        ..
    }) = read
    else {
        return Err("missing board".into());
    };
    assert_eq!(restored.document.revision, 2);
    assert_eq!(
        restored.selection.snapshot.count, 1,
        "visibility and membership remain live"
    );
    let next = ViewerSessionCheckpoint {
        generation: writer.reserve_viewer_session_generation()?,
        destination: ViewerSessionDestination::Sources,
        board: None,
        saved_at_ms: 20,
    };
    writer.checkpoint_viewer_session(&next)?;
    let (read, work) = phase_probe::capture(|| reader.read_viewer_session())?;
    assert_eq!(work.decoded_sessions, 1);
    assert!(matches!(
        read,
        ViewerSessionRead::Ready(ViewerSessionRestore {
            destination: ViewerSessionRestoredDestination::Sources,
            ..
        })
    ));
    let (_, work) = phase_probe::capture(|| reader.read_viewer_session())?;
    assert_eq!(work.decoded_sessions, 0);
    writer.connection.execute("DELETE FROM viewer_session", [])?;
    assert!(matches!(reader.read_viewer_session()?, ViewerSessionRead::Legacy));
    assert!(reader.viewer_session_cache.entry.is_none());
    Ok(())
}

#[test]
fn rollback_and_lost_reply_keep_cache_equal_to_durable_bytes() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let original = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&original)?;
    let next = ViewerSessionCheckpoint {
        generation: store.reserve_viewer_session_generation()?,
        destination: ViewerSessionDestination::Sources,
        board: None,
        saved_at_ms: 20,
    };
    for boundary in [
        CheckpointStep::BeforeMutation,
        CheckpointStep::CameraWritten,
        CheckpointStep::SessionWritten,
    ] {
        assert!(
            store
                .checkpoint_viewer_session_with_hook(&next, &mut |step| {
                    if step == boundary {
                        Err(CatalogError::InvalidViewerSession)
                    } else {
                        Ok(())
                    }
                })
                .is_err()
        );
        assert!(matches!(
            store.read_viewer_session()?,
            ViewerSessionRead::Ready(ViewerSessionRestore { generation: 1, .. })
        ));
    }
    assert!(
        store
            .checkpoint_viewer_session_with_hook(&next, &mut |step| {
                if step == CheckpointStep::Committed {
                    Err(CatalogError::InvalidViewerSession)
                } else {
                    Ok(())
                }
            })
            .is_err()
    );
    let (receipt, work) = phase_probe::capture(|| store.checkpoint_viewer_session(&next))?;
    assert!(receipt.replayed);
    assert_eq!(work.decoded_sessions, 0);
    assert!(matches!(
        store.read_viewer_session()?,
        ViewerSessionRead::Ready(ViewerSessionRestore {
            generation: 2,
            destination: ViewerSessionRestoredDestination::Sources
        })
    ));
    store.connection.execute("DELETE FROM viewer_session_clock", [])?;
    assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Corrupt));
    assert!(store.viewer_session_cache.entry.is_none());
    Ok(())
}
