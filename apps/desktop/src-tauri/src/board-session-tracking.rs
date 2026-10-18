//! Native installation-local change tracking. No durable generation, renderer or IPC state.
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureStamp {
    pub installation: Uuid,
    pub sequence: u64,
}

impl CaptureStamp {
    pub const fn initial(installation: Uuid) -> Self {
        Self {
            installation,
            sequence: 0,
        }
    }
}

pub struct Tracking {
    installation: Uuid,
    changed: u64,
    acknowledged: Option<u64>,
    camera: Option<[f64; 3]>,
    exhausted: bool,
}

impl Tracking {
    pub const fn installation(&self) -> Uuid {
        self.installation
    }

    pub const fn new(installation: Uuid) -> Self {
        Self {
            installation,
            changed: 0,
            acknowledged: None,
            camera: None,
            exhausted: false,
        }
    }

    pub fn observe_camera(&mut self, camera: [f64; 3]) {
        let previous = self.camera.replace(camera);
        #[expect(
            clippy::float_cmp,
            reason = "persistence must retain every numeric camera change, including subpixel input"
        )]
        let changed = previous.is_some_and(|previous| previous != camera);
        if changed {
            self.changed();
        }
    }

    /// Record a completed mutation even if its following render/presentation fails.
    pub const fn changed(&mut self) {
        if let Some(next) = self.changed.checked_add(1) {
            self.changed = next;
        } else {
            self.exhausted = true;
        }
    }

    pub const fn capture(&self) -> Result<CaptureStamp, &'static str> {
        if self.exhausted || self.installation.is_nil() {
            return Err("native session change sequence is unavailable");
        }
        Ok(CaptureStamp {
            installation: self.installation,
            sequence: self.changed,
        })
    }

    /// Predict normalization before engaging a host mutation. Exhaustion must fail before install.
    pub fn capture_after_change(&self, changed: bool) -> Result<CaptureStamp, &'static str> {
        let mut stamp = self.capture()?;
        if changed {
            stamp.sequence = stamp
                .sequence
                .checked_add(1)
                .ok_or("native session change sequence is unavailable")?;
        }
        Ok(stamp)
    }

    pub fn acknowledge(&mut self, captured: CaptureStamp) -> Result<bool, &'static str> {
        if captured.installation != self.installation {
            return Ok(false);
        }
        if self.exhausted || captured.sequence > self.changed {
            return Err("native session acknowledgement exceeds the captured state");
        }
        self.acknowledged = Some(
            self.acknowledged
                .map_or(captured.sequence, |prior| prior.max(captured.sequence)),
        );
        Ok(true)
    }

    pub const fn dirty(&self) -> bool {
        self.exhausted || !matches!(self.acknowledged, Some(sequence) if sequence == self.changed)
    }
}

#[cfg(test)]
#[path = "board-session-tracking-tests.rs"]
mod tests;
