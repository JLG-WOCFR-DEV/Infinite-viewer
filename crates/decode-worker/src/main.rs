//! The v2 decode worker: a separate process, so that a codec that crashes on a file takes nothing else with it.
//!
//! It reads commands on stdin and answers on stdout, one JSON object per line, and hands pixels over in shared
//! memory (`media-transport`). When its stdin ends, the host is gone: it finishes what it was doing and removes every
//! region of its session, since nobody will claim them.
//!
//! Decodes are admitted by a memory budget ([`budget`], lot B1): each is costed from its file's header, and waits
//! when it does not fit beside those running. `--memory-budget <bytes>` sets the budget.

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use media_decode::{Limits, decode_staged, probe};
use media_transport::{
    Command, Event, ImageDescription, Lease, PROTOCOL_VERSION, Publication, RegionName, RegionWriter, Stage,
    remove_session,
};

/// Decodes at once, at most. Each decode is parallel inside, so more would only compete for the same cores. The
/// memory budget may allow fewer.
const DECODE_THREADS: usize = 2;

mod budget;

use budget::{Budget, DEFAULT_MEMORY_BUDGET};

#[cfg(feature = "fault-injection")]
mod fault;

struct Job {
    id: u64,
    lease: Lease,
    path: std::path::PathBuf,
    max_pixels: u64,
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(session) = arguments
        .iter()
        .position(|argument| argument == "--session")
        .and_then(|at| arguments.get(at + 1))
        .and_then(|value| u64::from_str_radix(value, 16).ok())
    else {
        tracing::error!("--session is required");
        return ExitCode::from(2);
    };
    #[cfg(feature = "fault-injection")]
    fault::configure(&arguments);
    let memory_budget = arguments
        .iter()
        .position(|argument| argument == "--memory-budget")
        .and_then(|at| arguments.get(at + 1))
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(DEFAULT_MEMORY_BUDGET);
    let budget = Arc::new(Budget::new(memory_budget));
    let output = Arc::new(Mutex::new(std::io::stdout()));
    let ready = Event::Ready {
        protocol: PROTOCOL_VERSION,
        session,
    };
    if send(&output, &ready).is_err() {
        return ExitCode::FAILURE;
    }
    let (jobs, queue) = mpsc::channel();
    let queue = Arc::new(Mutex::new(queue));
    let workers: Vec<_> = (0..DECODE_THREADS)
        .map(|_| {
            let (queue, output, budget) = (Arc::clone(&queue), Arc::clone(&output), Arc::clone(&budget));
            thread::spawn(move || work(session, &queue, &output, &budget))
        })
        .collect();
    read_commands(&jobs);
    drop(jobs);
    for worker in workers {
        let _ = worker.join();
    }
    remove_session(session);
    ExitCode::SUCCESS
}

/// Queues decodes until a shutdown, or until stdin ends because the host is gone.
fn read_commands(jobs: &Sender<Job>) {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match serde_json::from_str::<Command>(&line) {
            Ok(Command::Decode {
                job,
                lease,
                path,
                max_pixels,
            }) => {
                let job = Job {
                    id: job,
                    lease,
                    path,
                    max_pixels,
                };
                if jobs.send(job).is_err() {
                    break;
                }
            }
            Ok(Command::Shutdown) => break,
            Err(error) => {
                tracing::error!(%error, "unreadable command");
                break;
            }
        }
    }
}

fn work(session: u64, queue: &Mutex<Receiver<Job>>, output: &Mutex<std::io::Stdout>, budget: &Budget) {
    loop {
        let job = queue.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(job) = job else { return };
        let event = match decode(session, &job, budget) {
            Ok(byte_len) => Event::Decoded {
                job: job.id,
                lease: job.lease,
                byte_len,
            },
            Err(message) => Event::Failed {
                job: job.id,
                lease: job.lease,
                message,
            },
        };
        #[cfg(feature = "fault-injection")]
        fault::before_report();
        if send(output, &event).is_err() {
            return;
        }
    }
}

fn read(job: &Job) -> Result<Vec<u8>, String> {
    std::fs::read(&job.path).map_err(|error| format!("the file cannot be read: {}", error.kind()))
}

/// Reads, decodes and publishes one file. Messages name no path: the host knows which file it asked for.
fn decode(session: u64, job: &Job, budget: &Budget) -> Result<u64, String> {
    let bytes = read(job)?;
    let extension = Path::new(&job.path)
        .extension()
        .and_then(|extension| extension.to_str());
    let limits = Limits {
        max_pixels: job.max_pixels,
    };
    // A header that cannot be read costs the whole budget: the decode then runs alone, and most likely fails fast.
    let cost = probe(&bytes, extension, limits)
        .map_or_else(|_| budget.limit(), |probe| probe.estimated_peak_bytes());
    let (permit, bytes) = if let Some(permit) = budget.try_admit(cost) {
        (permit, bytes)
    } else {
        // While it waits for room, the decode holds nothing: the file is read again once it is admitted.
        drop(bytes);
        tracing::info!(job = job.id, cost, "decode waits for the memory budget");
        let permit = budget.admit(cost);
        (permit, read(job)?)
    };
    let (running, in_flight) = budget.load();
    tracing::debug!(job = job.id, cost, running, in_flight, "decode admitted");
    // The staged image takes the file: it frees it once the codec has run, or reads it band by band as it
    // converts, when the codec can.
    let staged = decode_staged(bytes, extension, limits).map_err(|error| error.to_string())?;
    let name = RegionName::new(session, job.lease.slot);
    let publication = Publication {
        name: &name,
        session,
        generation: job.lease.generation,
    };
    #[cfg(feature = "fault-injection")]
    fault::before_publishing();
    let pixel_samples = staged.pixel_samples().map_err(|error| error.to_string())?;
    let mut writer = RegionWriter::create(
        &publication,
        pixel_samples,
        staged.gain_map_samples(),
        &mut reached,
    )
    .map_err(|error| error.to_string())?;
    // The pixels are converted straight into the shared region: the f16 image is held once, not twice.
    let (pixels, map) = writer.samples_mut().map_err(|error| error.to_string())?;
    let converted = staged.convert_into(pixels).map_err(|error| error.to_string())?;
    if let Some(gain_map) = &converted.gain_map {
        if map.len() != gain_map.samples().len() {
            return Err("the gain map changed size".to_owned());
        }
        map.copy_from_slice(gain_map.samples());
    }
    reached(Stage::HalfWritten);
    let description = ImageDescription::of_parts(
        converted.width,
        converted.height,
        &converted.encoding,
        converted.working.hdr_headroom.unwrap_or(1.0),
        converted.gain_map.as_ref(),
    );
    let published = writer
        .finish(&description, &mut reached)
        .map_err(|error| error.to_string());
    // The share is given back once the region is complete and the decode's own copies are gone.
    drop(converted);
    drop(permit);
    published
}

#[cfg(feature = "fault-injection")]
fn reached(stage: Stage) {
    fault::reached(stage);
}

#[cfg(not(feature = "fault-injection"))]
const fn reached(_: Stage) {}

fn send(output: &Mutex<std::io::Stdout>, event: &Event) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(event)?;
    line.push(b'\n');
    let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
    output.write_all(&line)?;
    output.flush()
}
