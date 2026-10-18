//! One automatic writer, with a scalar latest intention and notification-before-observation waits.
//! This module has no Tauri, renderer, selection payload or clock policy chosen for production.
use crate::{
    board_session_tracking::CaptureStamp,
    board_write_registry::{
        BoardWriteRegistry, WriteFailure,
        session::{Draft, Guard, ReservationKind},
    },
    native_admission::WritePermit,
    viewport_board_runtime::BoardContext,
};
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{sync::Notify, time::Instant};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub context: BoardContext,
    pub installation: Uuid,
    pub stamp: Option<CaptureStamp>,
    pub dirty: bool,
    pub moving: bool,
    pub stream_input: Option<Instant>,
}

impl View {
    pub fn same_installation(self, other: Self) -> bool {
        self.context.id == other.context.id && self.installation == other.installation
    }
}

#[derive(Clone, Copy)]
pub struct Policy {
    stream_quiet: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Idle,
    Moving,
    After(Instant),
    Ready,
    ClockUnavailable,
}

impl Policy {
    pub fn new(stream_quiet: Duration) -> Option<Self> {
        (!stream_quiet.is_zero()).then_some(Self { stream_quiet })
    }

    pub fn decide(self, view: View, now: Instant) -> Decision {
        if !view.dirty {
            return Decision::Idle;
        }
        if view.moving {
            return Decision::Moving;
        }
        if let Some(input) = view.stream_input {
            let Some(deadline) = input.checked_add(self.stream_quiet) else {
                return Decision::ClockUnavailable;
            };
            if now < deadline {
                return Decision::After(deadline);
            }
        }
        Decision::Ready
    }
}

/// A native-only signal. Reads do not signal; updates contain no selection clone or per-frame IPC.
#[derive(Default)]
pub struct Signal {
    notify: Option<Arc<Notify>>,
    latest: Option<View>,
    status_notify: Option<Arc<Notify>>,
    status_latest: Option<crate::board_write_registry::session::status::Current>,
}

impl Signal {
    pub fn attach(&mut self, notify: Arc<Notify>) {
        self.notify = Some(notify);
    }

    pub fn attach_status(&mut self, notify: Arc<Notify>) {
        self.status_notify = Some(notify);
    }

    pub const fn attached(&self) -> bool {
        self.notify.is_some() || self.status_notify.is_some()
    }

    pub fn observe(&mut self, view: Option<View>) {
        if let Some(notify) = &self.status_notify {
            let status = view.map(crate::board_write_registry::session::status::Current::from);
            if self.status_latest != status {
                self.status_latest = status;
                notify.notify_waiters();
            }
        }
        if self.notify.is_some() && self.latest != view {
            self.latest = view;
            if let Some(notify) = &self.notify {
                notify.notify_waiters();
            }
        }
    }
}

pub enum Capture {
    Superseded,
    Failed { view: View, reason: &'static str },
    Ready { view: View, draft: Draft },
}

pub trait Backend: Send + Sync + 'static {
    fn snapshot(&self) -> impl Future<Output = Option<View>> + Send;
    /// Recheck installation, dirtiness and motion under the host lock before cloning selection.
    fn capture(&self, expected: View, policy: Policy) -> impl Future<Output = Capture> + Send;
    /// The native writer owns its permit through commit and publication, even if this waiter is lost.
    fn write(&self, operation: Guard) -> impl Future<Output = Result<(), String>> + Send;
}

pub async fn run(
    backend: impl Backend,
    registry: Arc<BoardWriteRegistry>,
    changed: Arc<Notify>,
    policy: Option<Policy>,
) -> Result<(), String> {
    let Some(policy) = policy else {
        return Ok(());
    };
    loop {
        let host_changed = changed.notified();
        let writes_changed = registry.changes().notified();
        let admission_changed = registry.admission.changes().notified();
        tokio::pin!(host_changed, writes_changed, admission_changed);
        host_changed.as_mut().enable();
        writes_changed.as_mut().enable();
        admission_changed.as_mut().enable();
        let view = backend.snapshot().await;
        let decision = view.map(|view| policy.decide(view, Instant::now()));
        let ready = match registry.automatic_session_ready() {
            Ok(ready) => ready,
            Err(WriteFailure::CheckpointRejected(_) | WriteFailure::CheckpointPreparationFailed(_)) => false,
            Err(error) => return Err(error.to_string()),
        };
        if ready
            && matches!(decision, Some(Decision::Ready | Decision::ClockUnavailable))
            && let Some(view) = view
            && let Some(activity) = registry.admission.try_activity()?
        {
            // The permit exists only for an attempt; busy admission/registry never retains it.
            match registry.reserve_session(ReservationKind::View, WritePermit::Activity(activity)) {
                Ok(reservation) => {
                    match backend.capture(view, policy).await {
                        Capture::Superseded => drop(reservation),
                        Capture::Failed { view, reason } => reservation
                            .preparation_failed(view.context.id, Some(view.installation), view.stamp, reason)
                            .map_err(|error| error.to_string())?,
                        Capture::Ready { view, draft } => {
                            match reservation.bind_view(draft, view.context, view.installation, view.stamp) {
                                Ok(operation) => {
                                    // Failure is retained by the registry, never automatically resumed here.
                                    let _ = backend.write(operation).await;
                                }
                                Err(WriteFailure::Rejected(_) | WriteFailure::Capacity) => {}
                                Err(error) => return Err(error.to_string()),
                            }
                        }
                    }
                    continue;
                }
                Err(
                    WriteFailure::Pending
                    | WriteFailure::CheckpointRejected(_)
                    | WriteFailure::CheckpointPreparationFailed(_),
                ) => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        let deadline = match decision {
            Some(Decision::After(at)) if ready => Some(at),
            _ => None,
        };
        tokio::select! {
            () = &mut host_changed => {},
            () = &mut writes_changed => {},
            () = &mut admission_changed => {},
            () = wait_deadline(deadline) => {},
        }
    }
}

async fn wait_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending::<()>().await,
    }
}

#[cfg(test)]
#[path = "board-session-producer-tests.rs"]
mod tests;
