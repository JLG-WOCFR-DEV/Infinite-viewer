//! Native close ownership. No window, `WebView` or persistence work runs under this mutex.
use crate::native_admission::{Departure, NativeAdmission};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
use uuid::Uuid;

const UNAVAILABLE: &str = "native close state unavailable";
const STALE: &str = "native close request is no longer current";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloseTarget {
    Window,
    Application,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ClosePhase {
    #[default]
    Idle,
    Decision,
    Draining,
    Recovering,
    Prepared,
    Closing,
    Failed,
}
impl ClosePhase {
    pub const fn terminal(self) -> bool {
        matches!(self, Self::Prepared | Self::Closing)
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseSnapshot {
    // Decimal strings keep the monotone notice order exact in the WebView.
    pub revision: String,
    pub request_id: Option<Uuid>,
    pub target: Option<CloseTarget>,
    pub phase: ClosePhase,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct NativeCloseState {
    inner: Mutex<Lifecycle>,
}
#[derive(Default)]
struct Lifecycle {
    revision: u64,
    phase: ClosePhase,
    error: Option<String>,
    active: Option<Attempt>,
}
struct Attempt {
    id: Uuid,
    target: CloseTarget,
    _document: Departure,
    _application: Departure,
    decision: Option<bool>,
    reply: Option<oneshot::Sender<bool>>,
}
pub struct CloseWork {
    pub id: Uuid,
    pub document: Departure,
    pub application: Departure,
    pub decision: oneshot::Receiver<bool>,
}

impl Lifecycle {
    fn advance(&mut self) -> Result<(), String> {
        self.revision = self.revision.checked_add(1).ok_or(UNAVAILABLE)?;
        Ok(())
    }
    fn snapshot(&self) -> CloseSnapshot {
        CloseSnapshot {
            revision: self.revision.to_string(),
            request_id: self.active.as_ref().map(|a| a.id),
            target: self.active.as_ref().map(|a| a.target),
            phase: self.phase,
            error: self.error.clone(),
        }
    }
    fn matches(&self, id: Uuid) -> Result<(), String> {
        if self.active.as_ref().is_some_and(|a| a.id == id) {
            Ok(())
        } else {
            Err(STALE.into())
        }
    }
}

impl NativeCloseState {
    /// Synchronous admission, called only after vetoing the original OS request.
    /// Repeated requests share one decision and one producer. Quit can only promote the target.
    pub fn request(
        &self,
        target: CloseTarget,
        application: &Arc<NativeAdmission>,
        document: &Arc<NativeAdmission>,
    ) -> Result<Option<CloseWork>, String> {
        let mut state = self.inner.lock().map_err(|_| UNAVAILABLE)?;
        if let Some(active) = &state.active {
            if target == CloseTarget::Application && active.target != target {
                state.advance()?;
                if let Some(active) = &mut state.active {
                    active.target = target;
                }
            }
            return Ok(None);
        }
        state.advance()?;
        // Close application intake first: failure of the document reservation cannot
        // invalidate an outgoing scene while application admission remains open.
        let application = application.shutdown()?;
        let document = document.shutdown()?;
        let id = Uuid::new_v4();
        let (reply, decision) = oneshot::channel();
        let work = CloseWork {
            id,
            document: document.clone(),
            application: application.clone(),
            decision,
        };
        state.active = Some(Attempt {
            id,
            target,
            _document: document,
            _application: application,
            decision: None,
            reply: Some(reply),
        });
        state.phase = ClosePhase::Decision;
        state.error = None;
        drop(state);
        Ok(Some(work))
    }

    /// Repeated delivery is idempotent; neither a different decision nor an old request can win.
    pub fn decide(&self, id: Uuid, approved: bool) -> Result<(), String> {
        let mut state = self.inner.lock().map_err(|_| UNAVAILABLE)?;
        state.matches(id)?;
        let active = state.active.as_mut().ok_or(STALE)?;
        if let Some(previous) = active.decision {
            return if previous == approved {
                Ok(())
            } else {
                Err(STALE.into())
            };
        }
        active.decision = Some(approved);
        let reply = active.reply.take().ok_or(STALE)?;
        drop(state);
        reply.send(approved).map_err(|_| STALE.to_owned())
    }

    pub fn draining(&self, id: Uuid) -> Result<(), String> {
        let mut state = self.inner.lock().map_err(|_| UNAVAILABLE)?;
        state.matches(id)?;
        if state.phase != ClosePhase::Decision || state.active.as_ref().and_then(|a| a.decision) != Some(true)
        {
            return Err(STALE.into());
        }
        state.advance()?;
        state.phase = ClosePhase::Draining;
        drop(state);
        Ok(())
    }

    pub fn prepared(&self, id: Uuid) -> Result<CloseTarget, String> {
        let mut state = self.inner.lock().map_err(|_| UNAVAILABLE)?;
        state.matches(id)?;
        if state.phase != ClosePhase::Draining {
            return Err(STALE.into());
        }
        state.advance()?;
        state.phase = ClosePhase::Prepared;
        Ok(state.active.as_ref().ok_or(STALE)?.target)
    }

    pub fn recovering(&self, id: Uuid) -> Result<(), String> {
        let mut state = self.inner.lock().map_err(|_| UNAVAILABLE)?;
        state.matches(id)?;
        state.advance()?;
        state.phase = ClosePhase::Recovering;
        drop(state);
        Ok(())
    }

    pub fn closing(&self, id: Uuid) -> Result<CloseTarget, String> {
        let mut state = self.inner.lock().map_err(|_| UNAVAILABLE)?;
        state.matches(id)?;
        if !state.phase.terminal() {
            return Err(STALE.into());
        }
        state.advance()?;
        state.phase = ClosePhase::Closing;
        Ok(state.active.as_ref().ok_or(STALE)?.target)
    }

    /// Consume the producer after recovery. No new request can race the last lease release.
    pub fn recovered(&self, work: CloseWork, error: Option<String>) -> Result<CloseSnapshot, String> {
        let mut state = self.inner.lock().map_err(|_| UNAVAILABLE)?;
        state.matches(work.id)?;
        state.advance()?;
        drop(work);
        // Lock order is lifecycle -> admission, also used by request. Neither admission
        // nor its leases call back into lifecycle. These drops perform no I/O or await.
        drop(state.active.take());
        state.phase = if error.is_some() {
            ClosePhase::Failed
        } else {
            ClosePhase::Idle
        };
        state.error = error;
        Ok(state.snapshot())
    }

    pub fn snapshot(&self) -> Result<CloseSnapshot, String> {
        self.inner
            .lock()
            .map(|state| state.snapshot())
            .map_err(|_| UNAVAILABLE.into())
    }

    pub fn allows_exit(&self) -> bool {
        self.inner.lock().is_ok_and(|state| state.phase.terminal())
    }
}

#[cfg(test)]
#[path = "native-close-state-tests.rs"]
mod tests;
