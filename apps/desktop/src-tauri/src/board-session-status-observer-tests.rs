use super::*;
use crate::{
    board_session_producer::{Signal, View},
    board_session_tracking::CaptureStamp,
    board_write_registry::session::status::{Current, State},
    viewport_board_runtime::BoardContext,
};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use tokio::{
    sync::mpsc,
    time::{Duration, timeout},
};
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;
const LIMIT: Duration = Duration::from_secs(3);

#[path = "board-session-status-bench.rs"]
mod bench;

#[tokio::test]
async fn status_signal_ignores_frames_but_broadcasts_dirty_and_installation_edges() -> TestResult {
    let status = Arc::new(Notify::new());
    let automatic = Arc::new(Notify::new());
    let mut signal = Signal::default();
    signal.attach_status(Arc::clone(&status));
    assert!(signal.attached());
    let installation = Uuid::new_v4();
    let mut view = View {
        context: BoardContext {
            id: Uuid::new_v4(),
            revision: 0,
            scope_generation: 1,
        },
        installation,
        stamp: Some(CaptureStamp::initial(installation)),
        dirty: true,
        moving: false,
        stream_input: None,
    };
    signal.observe(Some(view));
    let status_one = status.notified();
    let status_two = status.notified();
    tokio::pin!(status_one, status_two);
    status_one.as_mut().enable();
    status_two.as_mut().enable();
    // Thousands of dirty frames do not wake either status observer, with automatic policy detached.
    for sequence in 1..4096 {
        view.stamp.as_mut().ok_or("stamp")?.sequence = sequence;
        view.context.revision += 1;
        view.moving = !view.moving;
        view.stream_input = Some(tokio::time::Instant::now());
        signal.observe(Some(view));
    }
    assert!(!status_one.as_mut().enable());
    assert!(!status_two.as_mut().enable());
    signal.attach(Arc::clone(&automatic));
    let automatic_changed = automatic.notified();
    tokio::pin!(automatic_changed);
    automatic_changed.as_mut().enable();
    view.dirty = false;
    signal.observe(Some(view));
    timeout(LIMIT, async {
        tokio::join!(status_one, status_two, automatic_changed);
    })
    .await?;
    let next = status.notified();
    tokio::pin!(next);
    next.as_mut().enable();
    view.installation = Uuid::new_v4();
    signal.observe(Some(view));
    timeout(LIMIT, next).await?;
    Ok(())
}

struct Mock {
    registry: Arc<BoardWriteRegistry>,
    current: Mutex<Option<Current>>,
    changed: Arc<Notify>,
    reads: mpsc::UnboundedSender<Snapshot>,
    emitted: mpsc::UnboundedSender<Option<Snapshot>>,
    change_during_read: AtomicBool,
    fail: AtomicBool,
    fail_emit: AtomicBool,
}

impl Backend for Arc<Mock> {
    async fn snapshot(&self) -> Result<Snapshot, String> {
        if self.fail.load(Ordering::Acquire) {
            return Err("injected read failure".into());
        }
        let mut current = self.current.lock().map_err(|_| "current")?;
        let snapshot = self
            .registry
            .session_status(*current)
            .map_err(|error| error.to_string())?;
        if self.change_during_read.swap(false, Ordering::AcqRel) {
            current.as_mut().ok_or("view")?.modified = false;
            self.changed.notify_waiters();
        }
        drop(current);
        self.reads.send(snapshot.clone()).map_err(|_| "reads")?;
        Ok(snapshot)
    }
    fn emit(&self, snapshot: Option<Snapshot>) -> Result<(), String> {
        if snapshot.is_some() && self.fail_emit.swap(false, Ordering::AcqRel) {
            return Err("injected delivery failure".into());
        }
        self.emitted.send(snapshot).map_err(|_| "emitted".into())
    }
}

#[tokio::test]
async fn reader_does_not_consume_event_and_notification_during_observation_is_not_lost() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let changed = Arc::new(Notify::new());
    let current = Current {
        board_id: Uuid::new_v4(),
        installation_id: Uuid::new_v4(),
        modified: true,
    };
    let initial_read = registry.session_status(Some(current))?;
    let (reads, mut read_events) = mpsc::unbounded_channel();
    let (emitted, mut events) = mpsc::unbounded_channel();
    let mock = Arc::new(Mock {
        registry: Arc::clone(&registry),
        current: Mutex::new(Some(current)),
        changed: Arc::clone(&changed),
        reads,
        emitted,
        change_during_read: AtomicBool::new(true),
        fail: AtomicBool::new(false),
        fail_emit: AtomicBool::new(false),
    });
    let task = tokio::spawn(run(
        Arc::clone(&mock),
        Arc::clone(&registry),
        Arc::clone(&changed),
    ));
    let first = timeout(LIMIT, events.recv())
        .await?
        .ok_or("event")?
        .ok_or("status")?;
    assert_eq!(first, initial_read);
    let second = timeout(LIMIT, events.recv())
        .await?
        .ok_or("event")?
        .ok_or("status")?;
    assert_eq!(second.value.state, State::Saved);
    assert_ne!(first.sequence, second.sequence);
    timeout(LIMIT, read_events.recv()).await?.ok_or("read")?;
    timeout(LIMIT, read_events.recv()).await?.ok_or("read")?;
    // A registry wake unrelated to semantic status is read but not re-emitted.
    registry.changes().notify_waiters();
    let unchanged = timeout(LIMIT, read_events.recv()).await?.ok_or("read")?;
    assert_eq!(unchanged, second);
    assert!(events.try_recv().is_err());
    mock.fail.store(true, Ordering::Release);
    changed.notify_waiters();
    assert!(
        timeout(LIMIT, events.recv())
            .await?
            .ok_or("invalidation")?
            .is_none()
    );
    assert_eq!(timeout(LIMIT, task).await??, Err("injected read failure".into()));
    assert_eq!(
        registry.session_status(Some(current)),
        Err(crate::board_write_registry::WriteFailure::Unavailable)
    );
    Ok(())
}

#[tokio::test]
async fn delivery_failure_is_terminal_for_future_reads_even_when_host_is_clean() -> TestResult {
    let registry = Arc::new(BoardWriteRegistry::default());
    let changed = Arc::new(Notify::new());
    let current = Current {
        board_id: Uuid::new_v4(),
        installation_id: Uuid::new_v4(),
        modified: false,
    };
    let before = registry.session_status(Some(current))?;
    assert_eq!(before.value.state, State::Saved);
    let (reads, _read_events) = mpsc::unbounded_channel();
    let (emitted, mut events) = mpsc::unbounded_channel();
    let backend = Arc::new(Mock {
        registry: Arc::clone(&registry),
        current: Mutex::new(Some(current)),
        changed: Arc::clone(&changed),
        reads,
        emitted,
        change_during_read: AtomicBool::new(false),
        fail: AtomicBool::new(false),
        fail_emit: AtomicBool::new(true),
    });
    assert_eq!(
        run(backend, Arc::clone(&registry), changed).await,
        Err("injected delivery failure".into())
    );
    assert!(events.recv().await.ok_or("invalidation")?.is_none());
    assert_eq!(
        registry.session_status(Some(current)),
        Err(crate::board_write_registry::WriteFailure::Unavailable)
    );
    Ok(())
}
