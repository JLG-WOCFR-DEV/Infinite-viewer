use super::*;
use crate::tests::request;
use std::{sync::mpsc, time::Duration};

fn tile(request: &TextTileRequest) -> TextTile {
    TextTile {
        key: request.key,
        size_px: [1, 1],
        rgba: vec![0; 4],
        missing_glyphs: 0,
        layout_lines: 0,
    }
}

#[test]
fn stale_inflight_work_is_dropped_and_replacement_runs_on_the_background_thread()
-> Result<(), Box<dyn std::error::Error>> {
    let caller = thread::current().id();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel();
    let worker = TextWorker::start(
        move || {
            let _ = ready_tx.send(());
        },
        move |request, cancelled| {
            assert_ne!(thread::current().id(), caller);
            if request.key == 1 {
                let _ = entered_tx.send(());
                release_rx
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(|_| TextError::WorkerUnavailable)?;
                assert!(cancelled());
            }
            Ok(tile(request))
        },
    )?;
    worker.replace(vec![request(1, "old"), request(2, "never run")])?;
    entered_rx.recv_timeout(Duration::from_secs(5))?;
    let generation = worker.replace(vec![request(3, "new")])?;
    release_tx.send(())?;
    ready_rx.recv_timeout(Duration::from_secs(5))?;
    let result = worker.try_next()?.ok_or("completion missing")?;
    assert_eq!((result.generation, result.key), (generation, 3));
    assert!(result.result.is_ok());
    assert!(worker.try_next()?.is_none());
    assert!(ready_rx.try_recv().is_err());
    Ok(())
}

#[test]
fn invalid_batches_preserve_work_capacity_and_empty_replacement_discards_ready_results()
-> Result<(), Box<dyn std::error::Error>> {
    let (tx, rx) = mpsc::channel();
    let worker = TextWorker::start(
        move || {
            let _ = tx.send(());
        },
        |request, _| Ok(tile(request)),
    )?;
    let generation = worker.replace(
        (0..MAX_BATCH_TILES)
            .map(|i| request(i as u128, "valid"))
            .collect(),
    )?;
    assert_eq!(
        worker.replace(vec![request(1, "duplicate"); 2]),
        Err(TextError::InvalidRequest)
    );
    assert_eq!(
        worker.replace(vec![request(1, "too many"); MAX_BATCH_TILES + 1]),
        Err(TextError::Capacity)
    );
    for _ in 0..MAX_BATCH_TILES {
        rx.recv_timeout(Duration::from_secs(5))?;
    }
    assert_eq!(worker.shared.state.lock().ready.len(), MAX_BATCH_TILES);
    assert_eq!(worker.shared.state.lock().generation, generation);
    worker.replace(Vec::new())?;
    assert!(worker.try_next()?.is_none());
    Ok(())
}

#[test]
fn drop_cancels_without_joining_blocked_work_and_worker_exits_after_release()
-> Result<(), Box<dyn std::error::Error>> {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (exit_tx, exit_rx) = mpsc::channel();
    let worker = TextWorker::start(
        || {},
        move |request, cancelled| {
            let _ = entered_tx.send(());
            release_rx
                .recv_timeout(Duration::from_secs(5))
                .map_err(|_| TextError::WorkerUnavailable)?;
            assert!(cancelled());
            let _ = exit_tx.send(());
            Ok(tile(request))
        },
    )?;
    worker.replace(vec![request(1, "drop")])?;
    entered_rx.recv_timeout(Duration::from_secs(5))?;
    let shared = Arc::clone(&worker.shared);
    drop(worker);
    assert!(shared.state.lock().stopped);
    release_tx.send(())?;
    exit_rx.recv_timeout(Duration::from_secs(5))?;
    assert!(shared.state.lock().ready.is_empty());
    Ok(())
}
