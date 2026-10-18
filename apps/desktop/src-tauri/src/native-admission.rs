//! Short admission locks; owned leases survive cancellation of the waiting IPC.
//! A newer departure supersedes an older destination, never an admitted producer.
use std::{
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

const CLOSED: &str = "native document departure is in progress";
const SUPERSEDED: &str = "native document departure was superseded";
const UNAVAILABLE: &str = "native document admission unavailable";

#[derive(Default)]
pub struct NativeAdmission {
    state: Mutex<State>,
    changed: Notify,
}
#[derive(Default)]
struct State {
    epoch: u64,
    latest: Option<u64>,
    active: usize,
    exclusive: bool,
    shutdown: bool,
}

impl NativeAdmission {
    pub fn activity(self: &Arc<Self>) -> Result<Activity, String> {
        self.try_activity()?.ok_or_else(|| CLOSED.into())
    }

    pub fn try_activity(self: &Arc<Self>) -> Result<Option<Activity>, String> {
        let mut state = self.state.lock().map_err(|_| UNAVAILABLE)?;
        if state.latest.is_some() || state.exclusive {
            return Ok(None);
        }
        state.active = state.active.checked_add(1).ok_or(UNAVAILABLE)?;
        drop(state);
        Ok(Some(Activity(Arc::new(ActivityLease(Arc::clone(self))))))
    }

    pub const fn changes(&self) -> &Notify {
        &self.changed
    }

    /// Background intake waits without owning an activity. The caller may cancel this
    /// wait when its watcher is retired; after reopening it consumes the newest snapshot.
    pub async fn wait_activity(self: &Arc<Self>) -> Result<Activity, String> {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some(activity) = self.try_activity()? {
                return Ok(activity);
            }
            notified.await;
        }
    }

    pub fn depart(self: &Arc<Self>) -> Result<Departure, String> {
        self.begin_departure(false, true)
    }

    /// Recovery does not represent a new destination. It must never supersede a navigation
    /// or close already requested, even when its retained error still matches.
    pub fn recover(self: &Arc<Self>) -> Result<Departure, String> {
        self.begin_departure(false, false)
    }

    /// A system-close owner cannot be superseded by a document navigation.
    /// The close coordinator coalesces requests and retains this lease through actual exit.
    pub fn shutdown(self: &Arc<Self>) -> Result<Departure, String> {
        self.begin_departure(true, true)
    }

    fn begin_departure(self: &Arc<Self>, shutdown: bool, supersede: bool) -> Result<Departure, String> {
        let mut state = self.state.lock().map_err(|_| UNAVAILABLE)?;
        if state.shutdown || (!supersede && (state.latest.is_some() || state.exclusive)) {
            return Err(CLOSED.into());
        }
        state.epoch = state.epoch.checked_add(1).ok_or(UNAVAILABLE)?;
        let epoch = state.epoch;
        state.latest = Some(epoch);
        state.shutdown = shutdown;
        drop(state);
        self.changed.notify_waiters();
        Ok(Departure(Arc::new(DepartureLease {
            admission: Arc::clone(self),
            epoch,
        })))
    }
}

#[derive(Clone)]
pub struct Activity(Arc<ActivityLease>);
struct ActivityLease(Arc<NativeAdmission>);
impl Drop for ActivityLease {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state.lock() {
            state.active -= 1;
        }
        self.0.changed.notify_waiters();
    }
}
impl Activity {
    /// A detached producer, not its IPC waiter, owns the lease until all native work returns.
    pub async fn run<T: Send + 'static>(
        self,
        work: impl Future<Output = Result<T, String>> + Send + 'static,
    ) -> Result<T, String> {
        tokio::spawn(async move {
            let _lease = self;
            work.await
        })
        .await
        .map_err(|_| UNAVAILABLE.to_owned())?
    }
}

#[derive(Clone)]
pub struct Departure(Arc<DepartureLease>);
struct DepartureLease {
    admission: Arc<NativeAdmission>,
    epoch: u64,
}
impl Drop for DepartureLease {
    fn drop(&mut self) {
        if let Ok(mut state) = self.admission.state.lock()
            && state.latest == Some(self.epoch)
        {
            state.latest = None;
            state.shutdown = false;
        }
        self.admission.changed.notify_waiters();
    }
}
impl Departure {
    pub fn current(&self) -> Result<(), String> {
        let state = self.0.admission.state.lock().map_err(|_| UNAVAILABLE)?;
        if state.latest == Some(self.0.epoch) {
            Ok(())
        } else {
            Err(SUPERSEDED.into())
        }
    }

    pub async fn drain(&self, limit: Duration) -> Result<DeparturePhase, String> {
        tokio::time::timeout(limit, async {
            loop {
                let notified = self.0.admission.changed.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                {
                    let mut state = self.0.admission.state.lock().map_err(|_| UNAVAILABLE)?;
                    if state.latest != Some(self.0.epoch) {
                        return Err(SUPERSEDED.to_owned());
                    }
                    if state.active == 0 && !state.exclusive {
                        state.exclusive = true;
                        drop(state);
                        return Ok(DeparturePhase(Arc::new(PhaseLease(Arc::clone(
                            &self.0.admission,
                        )))));
                    }
                }
                notified.await;
            }
        })
        .await
        .map_err(|_| "native document departure timed out; accepted operations remain owned".to_owned())?
    }
}

#[derive(Clone)]
pub struct DeparturePhase(Arc<PhaseLease>);
struct PhaseLease(Arc<NativeAdmission>);
impl Drop for PhaseLease {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state.lock() {
            state.exclusive = false;
        }
        self.0.changed.notify_waiters();
    }
}

/// Only an already admitted activity or the exclusive drain owner may continue a write.
#[derive(Clone)]
pub enum WritePermit {
    Activity(Activity),
    Departure(DeparturePhase),
}
impl WritePermit {
    pub fn belongs_to(&self, admission: &Arc<NativeAdmission>) -> bool {
        let owner = match self {
            Self::Activity(lease) => &lease.0.0,
            Self::Departure(lease) => &lease.0.0,
        };
        Arc::ptr_eq(owner, admission)
    }
}

#[cfg(test)]
#[path = "native-admission-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "native-admission-bench.rs"]
mod bench;
