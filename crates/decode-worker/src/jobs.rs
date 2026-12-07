//! The decodes the host asked for and the worker has not answered yet: those that wait for a decode thread, in
//! the order they were asked, and the stop flag of each one.
//!
//! The host may give a job up ([`Jobs::cancel`]). A job that still waits is taken out and never starts; one that
//! runs sees its flag at its next check.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use media_transport::Lease;

/// One decode.
#[derive(Debug)]
pub struct Job {
    pub id: u64,
    pub lease: Lease,
    pub path: PathBuf,
    pub max_pixels: u64,
    pub max_edge: Option<u32>,
    stop: Arc<AtomicBool>,
}

impl Job {
    #[must_use]
    pub fn new(id: u64, lease: Lease, path: PathBuf, max_pixels: u64, max_edge: Option<u32>) -> Self {
        Self {
            id,
            lease,
            path,
            max_pixels,
            max_edge,
            stop: Arc::default(),
        }
    }

    /// Whether the host still wants this decode.
    #[must_use]
    pub fn wanted(&self) -> bool {
        !self.stop.load(Ordering::Acquire)
    }
}

#[derive(Debug, Default)]
struct State {
    waiting: VecDeque<Job>,
    /// The stop flag of every job that is not answered yet, waiting or running.
    stops: HashMap<u64, Arc<AtomicBool>>,
    closed: bool,
}

/// What became of a job the host gave up.
#[derive(Debug)]
pub enum Cancelled {
    /// It still waited: it is out of the queue, and the caller answers for it.
    BeforeItStarted(Job),
    /// It runs: its flag is set, and the thread that runs it answers.
    WhileItRuns,
    /// It was answered already, or never asked.
    Unknown,
}

/// The queue shared by the command reader and the decode threads.
#[derive(Debug, Default)]
pub struct Jobs {
    state: Mutex<State>,
    ready: Condvar,
}

impl Jobs {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `job` for the next free decode thread.
    pub fn push(&self, job: Job) {
        let mut state = self.state();
        state.stops.insert(job.id, Arc::clone(&job.stop));
        state.waiting.push_back(job);
        drop(state);
        self.ready.notify_one();
    }

    /// The next job to run, waiting for one. `None` once the queue is closed and empty.
    #[must_use]
    pub fn next(&self) -> Option<Job> {
        let mut state = self.state();
        loop {
            if let Some(job) = state.waiting.pop_front() {
                return Some(job);
            }
            if state.closed {
                return None;
            }
            state = self.ready.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Gives the job `id` up.
    #[must_use]
    pub fn cancel(&self, id: u64) -> Cancelled {
        let mut state = self.state();
        let Some(stop) = state.stops.get(&id) else {
            return Cancelled::Unknown;
        };
        stop.store(true, Ordering::Release);
        let waiting = state.waiting.iter().position(|job| job.id == id);
        let Some(job) = waiting.and_then(|index| state.waiting.remove(index)) else {
            return Cancelled::WhileItRuns;
        };
        state.stops.remove(&id);
        drop(state);
        Cancelled::BeforeItStarted(job)
    }

    /// Forgets the job `id`, which a decode thread has just answered.
    pub fn answered(&self, id: u64) {
        self.state().stops.remove(&id);
    }

    /// No job will be queued any more: the decode threads end once the queue is empty.
    pub fn close(&self) {
        self.state().closed = true;
        self.ready.notify_all();
    }
}

#[cfg(test)]
mod tests;
