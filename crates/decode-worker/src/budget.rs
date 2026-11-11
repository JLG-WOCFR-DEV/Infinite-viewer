//! The worker's memory budget (lot B1): decodes are admitted by the memory they are expected to peak at, not by a
//! fixed number at once.
//!
//! A decode is admitted when it fits in what the decodes already running leave of the budget, and a decode alone
//! is always admitted, whatever it costs: the budget bounds what runs together, it never refuses a file. Decodes
//! are admitted in the order they asked, so a large one is not overtaken forever by small ones.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// Decision D17, applied as proposed and still to confirm: 6 GiB for the decodes running together.
pub const DEFAULT_MEMORY_BUDGET: u64 = 6 * 1024 * 1024 * 1024;

#[derive(Debug, Default)]
struct State {
    /// The costs of the decodes running, added up.
    in_flight: u64,
    running: usize,
    /// The next place to hand out in the queue, and the place being served.
    next: u64,
    serving: u64,
}

/// The budget shared by the worker's decode threads.
#[derive(Debug)]
pub struct Budget {
    limit: u64,
    state: Mutex<State>,
    changed: Condvar,
}

/// A decode's share of the budget, given back when it is dropped.
#[derive(Debug)]
pub struct Permit<'a> {
    budget: &'a Budget,
    cost: u64,
}

impl Budget {
    #[must_use]
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        }
    }

    /// The budget, in bytes.
    #[must_use]
    pub const fn limit(&self) -> u64 {
        self.limit
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a decode of `cost` may start beside what runs: it fits, or nothing runs.
    const fn fits(&self, state: &State, cost: u64) -> bool {
        state.running == 0 || state.in_flight.saturating_add(cost) <= self.limit
    }

    const fn start<'a>(&'a self, state: &mut State, cost: u64) -> Permit<'a> {
        state.in_flight = state.in_flight.saturating_add(cost);
        state.running += 1;
        Permit { budget: self, cost }
    }

    /// Admits a decode of `cost` bytes at once, or answers `None` when it must wait: it does not fit beside what
    /// runs, or another decode waits before it.
    #[must_use]
    pub fn try_admit(&self, cost: u64) -> Option<Permit<'_>> {
        let mut state = self.state();
        (state.next == state.serving && self.fits(&state, cost)).then(|| self.start(&mut state, cost))
    }

    /// Admits a decode of `cost` bytes, waiting for its turn and for room. A cost over the whole budget waits
    /// until nothing else runs.
    #[must_use]
    pub fn admit(&self, cost: u64) -> Permit<'_> {
        let mut state = self.state();
        let place = state.next;
        state.next += 1;
        while !(state.serving == place && self.fits(&state, cost)) {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state.serving += 1;
        let permit = self.start(&mut state, cost);
        drop(state);
        // The decode behind this one may fit too.
        self.changed.notify_all();
        permit
    }

    /// The decodes running and their costs added up, for the log.
    #[must_use]
    pub fn load(&self) -> (usize, u64) {
        let state = self.state();
        (state.running, state.in_flight)
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut state = self.budget.state();
        state.in_flight = state.in_flight.saturating_sub(self.cost);
        state.running = state.running.saturating_sub(1);
        drop(state);
        self.budget.changed.notify_all();
    }
}

#[cfg(test)]
mod tests;
