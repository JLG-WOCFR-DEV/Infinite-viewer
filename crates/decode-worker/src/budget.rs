//! The worker's memory budget (lot B1): decodes are admitted by the memory they are expected to peak at, not by a
//! fixed number at once.
//!
//! A decode is admitted when it fits in what the decodes already running leave of the budget, and a decode alone
//! is always admitted, whatever it costs: the budget bounds what runs together, it never refuses a file. Decodes
//! are admitted in the order they asked, so a large one is not overtaken forever by small ones.
//!
//! A decode that waits may be given up ([`Budget::admit_while`]): it leaves the queue, and those behind it move up.

use std::collections::BTreeSet;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// Decision D17 (11 November 2026): 6 GiB for the decodes running together.
pub const DEFAULT_MEMORY_BUDGET: u64 = 6 * 1024 * 1024 * 1024;

#[derive(Debug, Default)]
struct State {
    /// The costs of the decodes running, added up.
    in_flight: u64,
    running: usize,
    /// The next place to hand out in the queue, and the place being served.
    next: u64,
    serving: u64,
    /// Places further back whose decode was given up while it waited: they are skipped when their turn comes.
    abandoned: BTreeSet<u64>,
}

impl State {
    /// Moves on to the next place whose decode still waits.
    fn serve_next(&mut self) {
        self.serving += 1;
        while self.abandoned.remove(&self.serving) {
            self.serving += 1;
        }
    }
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
    #[cfg(test)]
    #[must_use]
    pub fn admit(&self, cost: u64) -> Permit<'_> {
        loop {
            if let Some(permit) = self.admit_while(cost, &|| true) {
                return permit;
            }
        }
    }

    /// Admits a decode of `cost` bytes, waiting for its turn and for room while `wanted` answers `true`. A cost
    /// over the whole budget waits until nothing else runs. `None` when the decode was given up: it has left the
    /// queue. Whoever makes `wanted` answer `false` calls [`Self::wake`] afterwards.
    #[must_use]
    pub fn admit_while(&self, cost: u64, wanted: &dyn Fn() -> bool) -> Option<Permit<'_>> {
        let mut state = self.state();
        let place = state.next;
        state.next += 1;
        while !(state.serving == place && self.fits(&state, cost)) {
            if !wanted() {
                if state.serving == place {
                    state.serve_next();
                } else {
                    state.abandoned.insert(place);
                }
                drop(state);
                // The decode behind this one may be next.
                self.changed.notify_all();
                return None;
            }
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state.serve_next();
        let permit = self.start(&mut state, cost);
        drop(state);
        // The decode behind this one may fit too.
        self.changed.notify_all();
        Some(permit)
    }

    /// Makes the decodes that wait ask again whether they are still wanted.
    pub fn wake(&self) {
        // Under the lock: a waiter is either before its question, which it asks holding the lock, or waiting.
        let state = self.state();
        self.changed.notify_all();
        drop(state);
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
