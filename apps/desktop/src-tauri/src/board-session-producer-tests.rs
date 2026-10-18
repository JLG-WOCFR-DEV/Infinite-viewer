use super::*;
use crate::board_write_registry::{BoardWriteRequest, WriteOrigin, session::outcome::Phase};
use catalog_store::{
    BoardCamera, BoardCommand, BoardSelectionToken, CatalogStore, ViewerSessionBoardCheckpoint,
    ViewerSessionCameraMode, ViewerSessionDestination,
};
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tokio::sync::mpsc;

type TestResult = Result<(), Box<dyn std::error::Error>>;
#[path = "board-session-producer-bench.rs"]
mod bench;
const LIMIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy)]
enum Mode {
    Normal,
    Preparation,
    Invalid,
    InvalidSources,
    InvalidNone,
    InvalidIdentity,
    Reject,
    Publish,
}

struct Mock {
    view: Mutex<Option<View>>,
    after_snapshot: Mutex<Option<View>>,
    before_capture: Mutex<Option<View>>,
    changed: Arc<Notify>,
    store: Mutex<CatalogStore>,
    mode: Mutex<Mode>,
    captures: AtomicUsize,
    writes: AtomicUsize,
    held: AtomicBool,
    release: (Mutex<usize>, Condvar),
    started: mpsc::UnboundedSender<CaptureStamp>,
    observed: mpsc::UnboundedSender<Option<View>>,
    finished: mpsc::UnboundedSender<Result<(), String>>,
}

impl Mock {
    fn current(&self) -> Result<View, String> {
        self.view
            .lock()
            .map_err(|_| "view lock")?
            .ok_or_else(|| "view missing".into())
    }
    fn change(&self, view: View) -> Result<(), String> {
        *self.view.lock().map_err(|_| "view lock")? = Some(view);
        self.changed.notify_waiters();
        Ok(())
    }
    fn release_one(&self) -> Result<(), String> {
        *self.release.0.lock().map_err(|_| "release lock")? += 1;
        self.release.1.notify_one();
        Ok(())
    }
    fn wait_release(&self) -> Result<(), String> {
        if !self.held.load(Ordering::Acquire) {
            return Ok(());
        }
        let (mut permit, timeout) = self
            .release
            .1
            .wait_timeout_while(
                self.release.0.lock().map_err(|_| "release lock")?,
                LIMIT,
                |count| *count == 0,
            )
            .map_err(|_| "release wait")?;
        if timeout.timed_out() && *permit == 0 {
            return Err("release timed out".into());
        }
        *permit -= 1;
        drop(permit);
        Ok(())
    }
}

impl Backend for Arc<Mock> {
    async fn snapshot(&self) -> Option<View> {
        let snapshot = *self.view.lock().ok()?;
        let next = self.after_snapshot.lock().ok()?.take();
        if let Some(next) = next {
            self.change(next).ok()?;
        }
        let _ = self.observed.send(snapshot);
        snapshot
    }
    async fn capture(&self, expected: View, policy: Policy) -> Capture {
        let result = (|| -> Result<Capture, String> {
            let next = self.before_capture.lock().map_err(|_| "capture hook")?.take();
            if let Some(next) = next {
                self.change(next)?;
            }
            let view = self.current()?;
            if !view.same_installation(expected) || policy.decide(view, Instant::now()) != Decision::Ready {
                return Ok(Capture::Superseded);
            }
            let mode = *self.mode.lock().map_err(|_| "mode")?;
            if matches!(mode, Mode::Preparation) || view.stamp.is_none() {
                return Ok(Capture::Failed {
                    view,
                    reason: "captureUnavailable",
                });
            }
            self.captures.fetch_add(1, Ordering::AcqRel);
            let destination = match mode {
                Mode::InvalidSources => ViewerSessionDestination::Sources,
                Mode::InvalidNone => ViewerSessionDestination::None,
                _ => ViewerSessionDestination::Board {
                    id: view.context.id,
                    selection: BoardSelectionToken::all(),
                    active: None,
                },
            };
            Ok(Capture::Ready {
                view,
                draft: Draft {
                    destination,
                    board: Some(ViewerSessionBoardCheckpoint {
                        camera_mode: ViewerSessionCameraMode::View,
                        expected_revision: view.context.revision,
                        camera: BoardCamera::new(1.0, 2.0, 0.0).map_err(|e| e.to_string())?,
                    }),
                    saved_at_ms: if matches!(mode, Mode::Invalid) { -1 } else { 2 },
                    activation_id: None,
                    capture_stamp: if matches!(mode, Mode::InvalidIdentity) {
                        Some(CaptureStamp::initial(Uuid::new_v4()))
                    } else {
                        view.stamp
                    },
                },
            })
        })();
        result.unwrap_or(Capture::Failed {
            view: expected,
            reason: "fixtureUnavailable",
        })
    }
    async fn write(&self, operation: Guard) -> Result<(), String> {
        let mock = Self::clone(self);
        operation
            .spawn(move |mut operation| {
                let result = (|| -> Result<(), String> {
                    let stamp = operation.capture_stamp().ok_or("stamp")?;
                    mock.writes.fetch_add(1, Ordering::AcqRel);
                    let _ = mock.started.send(stamp);
                    mock.wait_release()?;
                    let mut store = mock.store.lock().map_err(|_| "store")?;
                    operation.apply(&mut store).map_err(|e| e.to_string())?;
                    let result = operation.acknowledge(|_, _| {
                        if matches!(*mock.mode.lock().map_err(|_| "mode")?, Mode::Publish) {
                            return Err("publication failed".into());
                        }
                        let mut view = mock.current()?;
                        if view.stamp == Some(stamp) {
                            view.dirty = false;
                        }
                        mock.change(view)
                    });
                    drop(store);
                    result
                })();
                let _ = mock.finished.send(result.clone());
                result
            })
            .await
            .map_err(|e| e.to_string())?
    }
}

struct Harness {
    mock: Arc<Mock>,
    registry: Arc<BoardWriteRegistry>,
    started: mpsc::UnboundedReceiver<CaptureStamp>,
    observed: mpsc::UnboundedReceiver<Option<View>>,
    finished: mpsc::UnboundedReceiver<Result<(), String>>,
}
impl Harness {
    fn new(mode: Mode) -> Result<Self, Box<dyn std::error::Error>> {
        let id = Uuid::new_v4();
        let mut store = CatalogStore::open_in_memory(false)?;
        store.apply_board_operation(
            id,
            0,
            Uuid::new_v4(),
            &BoardCommand::CreateDocument {
                name: "Producer".into(),
            },
            1,
        )?;
        if matches!(mode, Mode::Reject) {
            store.apply_board_operation(
                id,
                0,
                Uuid::new_v4(),
                &BoardCommand::Rename {
                    name: "Newer catalogue revision".into(),
                },
                2,
            )?;
        }
        let (started_tx, started) = mpsc::unbounded_channel();
        let (observed_tx, observed) = mpsc::unbounded_channel();
        let (finished_tx, finished) = mpsc::unbounded_channel();
        let installation = Uuid::new_v4();
        Ok(Self {
            registry: Arc::new(BoardWriteRegistry::default()),
            started,
            observed,
            finished,
            mock: Arc::new(Mock {
                view: Mutex::new(Some(View {
                    context: BoardContext {
                        id,
                        revision: 0,
                        scope_generation: 1,
                    },
                    installation,
                    stamp: Some(CaptureStamp {
                        installation,
                        sequence: 1,
                    }),
                    dirty: true,
                    moving: false,
                    stream_input: None,
                })),
                after_snapshot: Mutex::new(None),
                before_capture: Mutex::new(None),
                changed: Arc::new(Notify::new()),
                store: Mutex::new(store),
                mode: Mutex::new(mode),
                captures: AtomicUsize::new(0),
                writes: AtomicUsize::new(0),
                held: AtomicBool::new(false),
                release: (Mutex::new(0), Condvar::new()),
                started: started_tx,
                observed: observed_tx,
                finished: finished_tx,
            }),
        })
    }
    fn start(&self) -> Result<tokio::task::JoinHandle<Result<(), String>>, String> {
        let policy = Policy::new(Duration::from_millis(100)).ok_or("policy")?;
        Ok(tokio::spawn(run(
            Arc::clone(&self.mock),
            Arc::clone(&self.registry),
            Arc::clone(&self.mock.changed),
            Some(policy),
        )))
    }
    async fn next_write(&mut self) -> Result<CaptureStamp, Box<dyn std::error::Error>> {
        Ok(tokio::time::timeout(LIMIT, self.started.recv())
            .await?
            .ok_or("write channel")?)
    }
    async fn completion(&mut self) -> Result<Result<(), String>, Box<dyn std::error::Error>> {
        Ok(tokio::time::timeout(LIMIT, self.finished.recv())
            .await?
            .ok_or("finish channel")?)
    }
    async fn observed(&mut self, expected: View) -> TestResult {
        tokio::time::timeout(LIMIT, async {
            while let Some(view) = self.observed.recv().await {
                if view == Some(expected) {
                    return Ok(());
                }
            }
            Err("observation channel".into())
        })
        .await?
    }
}

#[test]
fn motion_policy_uses_input_quiet_time_and_never_treats_drag_as_idle() -> TestResult {
    let harness = Harness::new(Mode::Normal)?;
    let now = Instant::now();
    let mut view = harness.mock.current()?;
    let policy = Policy::new(Duration::from_millis(100)).ok_or("policy")?;
    assert!(Policy::new(Duration::ZERO).is_none());
    view.stream_input = Some(now);
    assert_eq!(
        policy.decide(view, now),
        Decision::After(now + Duration::from_millis(100))
    );
    assert_eq!(
        policy.decide(view, now + Duration::from_millis(99)),
        Decision::After(now + Duration::from_millis(100))
    );
    assert_eq!(
        policy.decide(view, now + Duration::from_millis(100)),
        Decision::Ready
    );
    view.moving = true;
    assert_eq!(
        policy.decide(view, now + Duration::from_secs(10)),
        Decision::Moving
    );
    view.dirty = false;
    assert_eq!(policy.decide(view, now), Decision::Idle);
    Ok(())
}

#[tokio::test]
async fn notification_during_snapshot_is_not_lost_before_wait() -> TestResult {
    let mut h = Harness::new(Mode::Normal)?;
    let ready = h.mock.current()?;
    h.mock.change(View {
        moving: true,
        ..ready
    })?;
    *h.mock.after_snapshot.lock().map_err(|_| "hook")? = Some(ready);
    let task = h.start()?;
    assert_eq!(h.next_write().await?, ready.stamp.ok_or("stamp")?);
    h.completion().await??;
    task.abort();
    Ok(())
}

#[tokio::test]
async fn slow_write_coalesces_hundreds_of_changes_into_one_latest_capture() -> TestResult {
    let mut h = Harness::new(Mode::Normal)?;
    h.mock.held.store(true, Ordering::Release);
    let task = h.start()?;
    assert_eq!(h.next_write().await?.sequence, 1);
    let mut view = h.mock.current()?;
    for sequence in 2..=300 {
        view.stamp.as_mut().ok_or("stamp")?.sequence = sequence;
        h.mock.change(view)?;
    }
    assert_eq!(h.mock.captures.load(Ordering::Acquire), 1);
    h.mock.release_one()?;
    h.completion().await??;
    assert_eq!(h.next_write().await?.sequence, 300);
    assert!(h.mock.current()?.dirty);
    h.mock.release_one()?;
    h.completion().await??;
    let saved = h.mock.current()?;
    assert!(!saved.dirty);
    h.observed(saved).await?;
    assert_eq!(h.mock.captures.load(Ordering::Acquire), 2);
    task.abort();
    Ok(())
}

#[tokio::test]
async fn content_priority_defers_capture_and_release_wakes_without_another_input() -> TestResult {
    let mut h = Harness::new(Mode::Normal)?;
    let mut view = h.mock.current()?;
    let mut content = h.registry.admit(
        BoardWriteRequest {
            board_id: view.context.id,
            expected_revision: 0,
            operation_id: Uuid::new_v4(),
            command: BoardCommand::Rename {
                name: "Content first".into(),
            },
        },
        WriteOrigin::Document,
    )?;
    let task = h.start()?;
    h.observed(view).await?;
    assert_eq!(h.mock.captures.load(Ordering::Acquire), 0);
    let receipt = {
        let mut store = h.mock.store.lock().map_err(|_| "store")?;
        content.apply(&mut store, 3, || Ok(()))?
    };
    view.context.revision = receipt.current_revision;
    view.stamp.as_mut().ok_or("stamp")?.sequence = 20;
    h.mock.change(view)?;
    h.observed(view).await?;
    assert_eq!(h.mock.captures.load(Ordering::Acquire), 0);
    content.finish()?;
    assert_eq!(h.next_write().await?.sequence, 20);
    h.completion().await??;
    task.abort();
    Ok(())
}

#[tokio::test]
async fn all_failure_classes_suspend_automatic_attempts_after_further_changes() -> TestResult {
    for (mode, phase, writes) in [
        (Mode::Preparation, Phase::PreparationFailed, 0),
        (Mode::Invalid, Phase::PreparationFailed, 0),
        (Mode::Reject, Phase::Rejected, 1),
        (Mode::Publish, Phase::Unconfirmed, 1),
        (Mode::InvalidSources, Phase::PreparationFailed, 0),
        (Mode::InvalidNone, Phase::PreparationFailed, 0),
        (Mode::InvalidIdentity, Phase::PreparationFailed, 0),
    ] {
        let mut h = Harness::new(mode)?;
        let task = h.start()?;
        let initial = h.mock.current()?;
        h.observed(initial).await?;
        if writes == 1 {
            assert!(h.completion().await?.is_err());
        }
        // The next snapshot follows capture/failure and precedes the stable waiting branch.
        h.observed(initial).await?;
        let before = h.registry.session_outcome()?;
        assert_eq!(before.phase, phase);
        if phase == Phase::PreparationFailed {
            let failure = before.preparation_failure.as_ref().ok_or("preparation failure")?;
            assert_eq!(failure.board_id, Some(initial.context.id));
            assert_eq!(failure.installation_id, Some(initial.installation));
            assert_eq!(failure.captured_sequence.as_deref(), Some("1"));
            assert!(
                h.registry
                    .resume_session(WritePermit::Activity(h.registry.admission.activity()?))?
                    .is_none()
            );
        }
        let mut latest = h.mock.current()?;
        latest.stamp.as_mut().ok_or("stamp")?.sequence = 100;
        h.mock.change(latest)?;
        h.observed(latest).await?;
        assert_eq!(h.mock.writes.load(Ordering::Acquire), writes);
        assert_eq!(
            h.mock.captures.load(Ordering::Acquire),
            usize::from(!matches!(mode, Mode::Preparation))
        );
        assert_eq!(h.registry.session_outcome()?, before);
        task.abort();
    }
    Ok(())
}

#[tokio::test]
async fn pending_owner_wait_does_not_hold_activity_or_prevent_departure_drain() -> TestResult {
    let mut h = Harness::new(Mode::Normal)?;
    let pending = h.registry.reserve_session(
        ReservationKind::View,
        WritePermit::Activity(h.registry.admission.activity()?),
    )?;
    // Binding without a producer keeps an uncertain checkpoint but releases its Activity.
    let view = h.mock.current()?;
    let policy = Policy::new(Duration::from_millis(100)).ok_or("policy")?;
    let Capture::Ready { draft, .. } = h.mock.capture(view, policy).await else {
        return Err("capture".into());
    };
    drop(pending.bind(draft)?);
    let task = h.start()?;
    h.observed(view).await?;
    let departure = h.registry.admission.depart()?;
    let _phase = departure.drain(LIMIT).await?;
    assert_eq!(h.mock.writes.load(Ordering::Acquire), 0);
    task.abort();
    Ok(())
}

#[tokio::test]
async fn installation_is_rechecked_before_selection_capture() -> TestResult {
    let mut h = Harness::new(Mode::Normal)?;
    let mut other = h.mock.current()?;
    other.installation = Uuid::new_v4();
    other.stamp = Some(CaptureStamp::initial(other.installation));
    other.dirty = false;
    *h.mock.before_capture.lock().map_err(|_| "hook")? = Some(other);
    let task = h.start()?;
    h.observed(other).await?;
    assert_eq!(h.mock.captures.load(Ordering::Acquire), 0);
    assert_eq!(h.registry.session_outcome()?.phase, Phase::Abandoned);
    task.abort();
    Ok(())
}

#[tokio::test]
async fn accepted_blocking_producer_survives_loss_of_automatic_waiter() -> TestResult {
    let mut h = Harness::new(Mode::Normal)?;
    h.mock.held.store(true, Ordering::Release);
    let task = h.start()?;
    h.next_write().await?;
    task.abort();
    assert!(task.await.is_err());
    let departure = h.registry.admission.depart()?;
    assert!(
        tokio::time::timeout(Duration::from_millis(20), departure.drain(LIMIT))
            .await
            .is_err()
    );
    h.mock.release_one()?;
    h.completion().await??;
    let _phase = departure.drain(LIMIT).await?;
    assert_eq!(h.registry.session_outcome()?.phase, Phase::Confirmed);
    Ok(())
}

#[tokio::test]
async fn absent_qualified_policy_performs_no_observation_or_write() -> TestResult {
    let h = Harness::new(Mode::Normal)?;
    run(
        Arc::clone(&h.mock),
        Arc::clone(&h.registry),
        Arc::clone(&h.mock.changed),
        None,
    )
    .await?;
    assert_eq!(h.mock.captures.load(Ordering::Acquire), 0);
    assert_eq!(h.registry.session_outcome()?.phase, Phase::Idle);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn stream_deadline_and_capture_recheck_share_the_suspended_clock() -> TestResult {
    let mut h = Harness::new(Mode::Normal)?;
    let view = View {
        stream_input: Some(Instant::now()),
        ..h.mock.current()?
    };
    h.mock.change(view)?;
    let task = h.start()?;
    h.observed(view).await?;
    assert_eq!(h.mock.captures.load(Ordering::Acquire), 0);
    tokio::time::advance(Duration::from_millis(99)).await;
    tokio::task::yield_now().await;
    assert_eq!(h.mock.captures.load(Ordering::Acquire), 0);
    tokio::time::advance(Duration::from_millis(1)).await;
    // Return to wall time before waiting for the real blocking SQLite producer.
    tokio::time::resume();
    h.next_write().await?;
    h.completion().await??;
    assert_eq!(h.mock.captures.load(Ordering::Acquire), 1);
    task.abort();
    Ok(())
}

#[tokio::test]
async fn unavailable_change_sequence_retains_installation_without_an_exact_retry() -> TestResult {
    let mut h = Harness::new(Mode::Normal)?;
    let view = View {
        stamp: None,
        ..h.mock.current()?
    };
    h.mock.change(view)?;
    let task = h.start()?;
    h.observed(view).await?;
    h.observed(view).await?;
    let failed = h.registry.session_outcome()?;
    assert_eq!(failed.phase, Phase::PreparationFailed);
    assert_eq!(failed.installation_id, Some(view.installation));
    assert!(failed.captured_sequence.is_none());
    assert_eq!(
        failed.preparation_failure.ok_or("failure")?.installation_id,
        Some(view.installation)
    );
    assert_eq!(h.mock.writes.load(Ordering::Acquire), 0);
    task.abort();
    Ok(())
}
