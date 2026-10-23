//! Opt-in native publication-to-GPU evidence. No pixels or source paths are recorded.
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use serde::Serialize;
use uuid::Uuid;

const MAX_TRACES: usize = 2_048;
const MAX_PROBES: usize = 64;
static ORIGIN: OnceLock<Instant> = OnceLock::new();
static STATE: OnceLock<Mutex<Measurements>> = OnceLock::new();
static DESTINATION: OnceLock<Option<PathBuf>> = OnceLock::new();

#[derive(Default)]
struct Measurements {
    probes: HashMap<(u64, u64), u64>,
    offsets: HashMap<u64, VecDeque<(i128, i128)>>,
    publications: HashMap<Uuid, Publication>,
    ingress: HashMap<(Uuid, Uuid, u16), ResidencyTrace>,
}

struct Publication {
    generation: u64,
    job_id: Uuid,
    worker_started_us: u64,
    optimized: bool,
}

/// A unique accepted native ingress, consumed by its corresponding GPU submission.
#[derive(Debug)]
pub struct ResidencyTrace {
    generation: u64,
    job_id: Uuid,
    lease_id: Uuid,
    asset_id: Uuid,
    location_key: Uuid,
    lod: u16,
    worker_started_us: u64,
    host_ingress_us: u64,
    worker_optimized: bool,
    pub width: u32,
    pub height: u32,
}

impl ResidencyTrace {
    #[must_use]
    pub const fn lod(&self) -> u16 {
        self.lod
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResidencySample {
    generation: u64,
    job_id: Uuid,
    lease_id: Uuid,
    asset_id: Uuid,
    location_key: Uuid,
    lod: u16,
    width: u32,
    height: u32,
    worker_started_us: u64,
    host_ingress_us: u64,
    host_completed_us: u64,
    latency_lower_us: Option<u64>,
    latency_upper_us: Option<u64>,
    clock_uncertainty_us: Option<u64>,
    gpu_complete: bool,
    host_release_build: bool,
    worker_release_build: bool,
    adapter_name: String,
    backend_name: String,
}

fn destination() -> Option<&'static PathBuf> {
    DESTINATION
        .get_or_init(|| {
            let path = PathBuf::from(std::env::var_os("INFINITE_VIEWER_LEASE_BENCHMARK_DIR")?);
            // Only a pre-created evidence directory may enable this opt-in observer.
            (path.is_absolute()
                && path.is_dir()
                && path.components().any(|part| part.as_os_str() == "artifacts"))
            .then_some(path)
        })
        .as_ref()
}

#[must_use]
pub fn enabled() -> bool {
    destination().is_some()
}

#[must_use]
pub fn ticks_us() -> u64 {
    u64::try_from(ORIGIN.get_or_init(Instant::now).elapsed().as_micros()).unwrap_or(u64::MAX)
}

fn state() -> &'static Mutex<Measurements> {
    STATE.get_or_init(|| Mutex::new(Measurements::default()))
}

/// Begins a bounded interprocess clock probe; no clock origin is serialized.
pub fn probe_started(generation: u64, nonce: u64) {
    if !enabled() {
        return;
    }
    if let Ok(mut data) = state().lock() {
        if data.probes.len() >= MAX_PROBES {
            data.probes.clear();
        }
        data.probes.insert((generation, nonce), ticks_us());
    }
}

/// Completes a probe using host send/receive and worker receive/send ticks.
pub fn probe_completed(generation: u64, nonce: u64, received_us: u64, sent_us: u64) {
    let host_received = ticks_us();
    if !enabled() {
        return;
    }
    if let Ok(mut data) = state().lock()
        && let Some(host_sent) = data.probes.remove(&(generation, nonce))
        && let Some(interval) = offset_interval(host_sent, received_us, sent_us, host_received)
    {
        let offsets = data.offsets.entry(generation).or_default();
        if offsets.len() >= MAX_PROBES {
            offsets.pop_front();
        }
        offsets.push_back(interval);
        let row = serde_json::json!({
            "kind": "clock", "generation": generation,
            "hostSentUs": host_sent, "hostReceivedUs": host_received,
            "lowerOffsetUs": interval.0, "upperOffsetUs": interval.1,
        });
        drop(data);
        write_evidence(row);
    }
}

fn offset_interval(h1: u64, w2: u64, w3: u64, h4: u64) -> Option<(i128, i128)> {
    if h4 < h1 || w3 < w2 {
        return None;
    }
    let lower = i128::from(h1) - i128::from(w2);
    let upper = i128::from(h4) - i128::from(w3);
    (lower <= upper).then_some((lower, upper))
}

/// Records private worker publication metadata before the public result is delivered.
pub fn publication(generation: u64, job_id: Uuid, lease_id: Uuid, worker_started_us: u64, optimized: bool) {
    if !enabled() {
        return;
    }
    if let Ok(mut data) = state().lock()
        && data.publications.len() < MAX_TRACES
    {
        data.publications.insert(
            lease_id,
            Publication {
                generation,
                job_id,
                worker_started_us,
                optimized,
            },
        );
    }
}

/// Joins a verified lease to its resource identity, without retaining any pixels.
pub fn ingress(lease_id: Uuid, asset_id: Uuid, location_key: Uuid, lod: u16) {
    if !enabled() {
        return;
    }
    if let Ok(mut data) = state().lock()
        && let Some(publication) = data.publications.remove(&lease_id)
        && data.ingress.len() < MAX_TRACES
    {
        data.ingress.insert(
            (asset_id, location_key, lod),
            ResidencyTrace {
                generation: publication.generation,
                job_id: publication.job_id,
                lease_id,
                asset_id,
                location_key,
                lod,
                worker_started_us: publication.worker_started_us,
                host_ingress_us: ticks_us(),
                worker_optimized: publication.optimized,
                width: 0,
                height: 0,
            },
        );
    }
}

/// Transfers the observer to the unique renderer resource receiving these pixels.
#[must_use]
pub fn take_ingress(asset_id: Uuid, location_key: Uuid, lod: u16) -> Option<ResidencyTrace> {
    if !enabled() {
        return None;
    }
    state()
        .lock()
        .ok()?
        .ingress
        .remove(&(asset_id, location_key, lod))
}

/// Called only by a completion callback after the corresponding GPU submission.
pub fn gpu_completed(trace: &ResidencyTrace, adapter: &str, backend: &str) {
    let completed = ticks_us();
    if !enabled() {
        return;
    }
    let offset = state().lock().ok().and_then(|data| {
        data.offsets
            .get(&trace.generation)?
            .iter()
            .copied()
            .min_by_key(|(lower, upper)| upper - lower)
    });
    let bounds = offset.and_then(|(lower, upper)| {
        let elapsed = i128::from(completed) - i128::from(trace.worker_started_us);
        Some((
            u64::try_from(elapsed - upper).ok()?,
            u64::try_from(elapsed - lower).ok()?,
            u64::try_from(upper - lower).ok()?,
        ))
    });
    let sample = ResidencySample {
        generation: trace.generation,
        job_id: trace.job_id,
        lease_id: trace.lease_id,
        asset_id: trace.asset_id,
        location_key: trace.location_key,
        lod: trace.lod,
        width: trace.width,
        height: trace.height,
        worker_started_us: trace.worker_started_us,
        host_ingress_us: trace.host_ingress_us,
        host_completed_us: completed,
        latency_lower_us: bounds.map(|b| b.0),
        latency_upper_us: bounds.map(|b| b.1),
        clock_uncertainty_us: bounds.map(|b| b.2),
        gpu_complete: true,
        host_release_build: !cfg!(debug_assertions),
        worker_release_build: trace.worker_optimized,
        adapter_name: adapter.to_owned(),
        backend_name: backend.to_owned(),
    };
    if let Ok(mut row) = serde_json::to_value(sample) {
        row["kind"] = serde_json::json!("residency");
        write_evidence(row);
    }
}

/// Opt-in observation of the shared transport budget, sampled once per second per live generation.
pub fn transport_budget(session_id: Uuid, generation: u64, snapshot: (u64, usize, u64, usize)) {
    if !enabled() {
        return;
    }
    write_evidence(serde_json::json!({
        "kind": "transportBudget", "sessionId": session_id, "generation": generation,
        "hostTicksUs": ticks_us(), "usedBytes": snapshot.0, "reservations": snapshot.1,
        "peakBytes": snapshot.2, "peakReservations": snapshot.3,
        "hostReleaseBuild": !cfg!(debug_assertions),
    }));
}

fn write_evidence(row: serde_json::Value) {
    static WRITER: OnceLock<std::sync::mpsc::SyncSender<serde_json::Value>> = OnceLock::new();
    let Some(directory) = destination() else {
        return;
    };
    // Keep GPU callbacks brief. A single bounded writer owns evidence I/O.
    let directory = directory.clone();
    let sender = WRITER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<serde_json::Value>(MAX_TRACES);
        std::thread::spawn(move || {
            use std::io::Write;
            let path = directory.join(format!("lease-residency-{}.jsonl", std::process::id()));
            let Ok(mut output) = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path)
            else {
                return;
            };
            for row in rx {
                if serde_json::to_writer(&mut output, &row).is_err()
                    || output.write_all(b"\n").is_err()
                    || output.flush().is_err()
                {
                    break;
                }
            }
        });
        tx
    });
    // A missing row fails the benchmark rather than fabricating a sample.
    let _queued = sender.try_send(row);
}

#[cfg(test)]
mod tests {
    use super::offset_interval;

    #[test]
    fn bounds_offset_without_assuming_symmetric_network_delay() {
        assert_eq!(offset_interval(100, 510, 512, 130), Some((-410, -382)));
    }

    #[test]
    fn rejects_clock_samples_with_impossible_causal_order() {
        assert_eq!(offset_interval(130, 510, 512, 100), None);
        assert_eq!(offset_interval(100, 512, 510, 130), None);
        assert_eq!(offset_interval(100, 510, 550, 130), None);
    }
}
