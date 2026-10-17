use super::{MAX_BATCH_TILES, TextError, TextRasterizer, TextTile, TextTileRequest};
use parking_lot::{Condvar, Mutex};
use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
    thread::{self, JoinHandle},
};

#[derive(Debug)]
pub struct TextCompletion {
    pub generation: u64,
    pub key: u128,
    pub result: Result<TextTile, TextError>,
}
#[derive(Default)]
struct State {
    generation: u64,
    stopped: bool,
    pending: VecDeque<TextTileRequest>,
    ready: VecDeque<TextCompletion>,
}
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

/// One serial worker; at most eight accepted tiles per generation, plus one obsolete in-flight tile.
///
/// Replacing a batch drops old queued/results immediately. Drop requests cancellation without joining
/// font I/O on the calling thread. The detached worker exits after its current bounded request.
pub struct TextWorker {
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
}
impl TextWorker {
    /// Start a lazily initialized font worker. The callback only announces ready work, without pixels.
    /// # Errors
    /// Failure to create the thread.
    pub fn new(notify: impl Fn() + Send + 'static) -> Result<Self, TextError> {
        let mut rasterizer = None;
        Self::start(notify, move |request, cancelled| {
            rasterizer
                .get_or_insert_with(TextRasterizer::new)
                .rasterize(request, cancelled)
        })
    }

    fn start(
        notify: impl Fn() + Send + 'static,
        rasterize: impl FnMut(&TextTileRequest, &dyn Fn() -> bool) -> Result<TextTile, TextError> + Send + 'static,
    ) -> Result<Self, TextError> {
        let shared = Arc::new(Shared::default());
        let owned = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("note-text".into())
            .spawn(move || run(&owned, notify, rasterize))
            .map_err(|_| TextError::WorkerUnavailable)?;
        Ok(Self { shared, thread })
    }

    /// Atomically replace desired work; callers may submit an empty batch to invalidate everything.
    /// # Errors
    /// Invalid/duplicate input, excessive batch size, exhausted generations or a stopped worker.
    pub fn replace(&self, requests: Vec<TextTileRequest>) -> Result<u64, TextError> {
        if requests.len() > MAX_BATCH_TILES {
            return Err(TextError::Capacity);
        }
        let mut keys = HashSet::new();
        for request in &requests {
            request.validate()?;
            if !keys.insert(request.key) {
                return Err(TextError::InvalidRequest);
            }
        }
        if self.thread.is_finished() {
            return Err(TextError::WorkerUnavailable);
        }
        let mut state = self.shared.state.lock();
        state.generation = state.generation.checked_add(1).ok_or(TextError::Capacity)?;
        state.pending = requests.into();
        state.ready.clear();
        self.shared.wake.notify_one();
        Ok(state.generation)
    }

    /// Drain one completion. There is no retry, busy polling or implicit resubmission.
    /// # Errors
    /// The background thread terminated unexpectedly.
    pub fn try_next(&self) -> Result<Option<TextCompletion>, TextError> {
        let result = self.shared.state.lock().ready.pop_front();
        if result.is_none() && self.thread.is_finished() {
            return Err(TextError::WorkerUnavailable);
        }
        Ok(result)
    }
}
impl Drop for TextWorker {
    fn drop(&mut self) {
        let mut state = self.shared.state.lock();
        state.stopped = true;
        state.pending.clear();
        state.ready.clear();
        drop(state);
        self.shared.wake.notify_one();
    }
}

fn run(
    shared: &Shared,
    notify: impl Fn(),
    mut rasterize: impl FnMut(&TextTileRequest, &dyn Fn() -> bool) -> Result<TextTile, TextError>,
) {
    loop {
        let (generation, request) = {
            let mut state = shared.state.lock();
            while !state.stopped && state.pending.is_empty() {
                shared.wake.wait(&mut state);
            }
            if state.stopped {
                return;
            }
            let Some(request) = state.pending.pop_front() else {
                continue;
            };
            (state.generation, request)
        };
        let cancelled = || {
            let state = shared.state.lock();
            state.stopped || state.generation != generation
        };
        if cancelled() {
            continue;
        }
        let result = rasterize(&request, &cancelled);
        let accepted = {
            let mut state = shared.state.lock();
            if state.stopped || state.generation != generation {
                false
            } else {
                state.ready.push_back(TextCompletion {
                    generation,
                    key: request.key,
                    result,
                });
                true
            }
        };
        if accepted {
            notify();
        }
    }
}

#[cfg(test)]
#[path = "worker-tests.rs"]
mod tests;
