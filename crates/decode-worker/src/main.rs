//! The v2 decode worker: a separate process, so that a codec that crashes on a file takes nothing else with it.
//!
//! It reads commands on stdin and answers on stdout, one JSON object per line, and hands pixels over in shared
//! memory (`media-transport`). When its stdin ends, the host is gone: it finishes what it was doing and removes every
//! region of its session, since nobody will claim them.
//!
//! Decodes are admitted by a memory budget ([`budget`], lot B1): each is costed from its file's header, and waits
//! when it does not fit beside those running. `--memory-budget <bytes>` sets the budget.
//!
//! The host may give a decode up ([`jobs`]). One that waits for a decode thread or for the budget stops at once.
//! One that runs stops at its next check: before the codec, after it, and before each band of an image converted
//! a band at a time. A codec that has started is not interrupted. A decode given up leaves no region.

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use media_decode::{DecodeError, Limits, decode_staged, decode_thumbnail_staged, probe};
use media_transport::{
    Command, Event, ImageDescription, PROTOCOL_VERSION, Publication, RegionName, RegionWriter, Stage,
    remove_session,
};

/// Decodes at once, at most. Each decode is parallel inside, so more would only compete for the same cores. The
/// memory budget may allow fewer.
const DECODE_THREADS: usize = 2;

mod budget;
mod jobs;

use budget::{Budget, DEFAULT_MEMORY_BUDGET};
use jobs::{Cancelled, Job, Jobs};

#[cfg(feature = "fault-injection")]
mod fault;

/// Why a decode published nothing.
enum Failure {
    /// The host gave it up.
    GivenUp,
    Failed(String),
}

impl Failure {
    fn of(error: &impl ToString) -> Self {
        Self::Failed(error.to_string())
    }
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
    let jobs = Arc::new(Jobs::default());
    let workers: Vec<_> = (0..DECODE_THREADS)
        .map(|_| {
            let (jobs, output, budget) = (Arc::clone(&jobs), Arc::clone(&output), Arc::clone(&budget));
            thread::spawn(move || work(session, &jobs, &output, &budget))
        })
        .collect();
    read_commands(&jobs, &output, &budget);
    jobs.close();
    for worker in workers {
        let _ = worker.join();
    }
    remove_session(session);
    ExitCode::SUCCESS
}

/// Queues decodes and gives up those the host no longer wants, until a shutdown, or until stdin ends because the
/// host is gone.
fn read_commands(jobs: &Jobs, output: &Mutex<std::io::Stdout>, budget: &Budget) {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match serde_json::from_str::<Command>(&line) {
            Ok(Command::Decode {
                job,
                lease,
                path,
                max_pixels,
                max_edge,
            }) => jobs.push(Job::new(job, lease, path, max_pixels, max_edge)),
            Ok(Command::Cancel { job }) => match jobs.cancel(job) {
                Cancelled::BeforeItStarted(job) => {
                    let event = Event::Cancelled {
                        job: job.id,
                        lease: job.lease,
                    };
                    if send(output, &event).is_err() {
                        break;
                    }
                }
                // It may be waiting for the budget.
                Cancelled::WhileItRuns => budget.wake(),
                Cancelled::Unknown => {}
            },
            Ok(Command::Shutdown) => break,
            Err(error) => {
                tracing::error!(%error, "unreadable command");
                break;
            }
        }
    }
}

fn work(session: u64, jobs: &Jobs, output: &Mutex<std::io::Stdout>, budget: &Budget) {
    while let Some(job) = jobs.next() {
        let event = match decode(session, &job, budget) {
            Ok(byte_len) => Event::Decoded {
                job: job.id,
                lease: job.lease,
                byte_len,
            },
            Err(Failure::GivenUp) => {
                tracing::debug!(job = job.id, "decode given up");
                Event::Cancelled {
                    job: job.id,
                    lease: job.lease,
                }
            }
            Err(Failure::Failed(message)) => Event::Failed {
                job: job.id,
                lease: job.lease,
                message,
            },
        };
        jobs.answered(job.id);
        #[cfg(feature = "fault-injection")]
        fault::before_report();
        if send(output, &event).is_err() {
            return;
        }
    }
}

fn read(job: &Job) -> Result<Vec<u8>, Failure> {
    std::fs::read(&job.path)
        .map_err(|error| Failure::Failed(format!("the file cannot be read: {}", error.kind())))
}

/// `Ok` while the host still wants the job.
fn still_wanted(job: &Job) -> Result<(), Failure> {
    if job.wanted() {
        Ok(())
    } else {
        Err(Failure::GivenUp)
    }
}

/// Reads, decodes and publishes one file. Messages name no path: the host knows which file it asked for.
fn decode(session: u64, job: &Job, budget: &Budget) -> Result<u64, Failure> {
    still_wanted(job)?;
    let bytes = read(job)?;
    let extension = Path::new(&job.path)
        .extension()
        .and_then(|extension| extension.to_str());
    let limits = Limits {
        max_pixels: job.max_pixels,
    };
    // A header that cannot be read costs the whole budget: the decode then runs alone, and most likely fails fast.
    let probe_cost = probe(&bytes, extension, limits)
        .map_or_else(|_| budget.limit(), |probe| probe.estimated_peak_bytes());
    let cost = job.max_edge.map_or(probe_cost, |edge| {
        let thumb_bytes = u64::from(edge).saturating_mul(u64::from(edge)).saturating_mul(16);
        probe_cost.min(thumb_bytes.max(1024 * 1024))
    });
    let (permit, bytes) = if let Some(permit) = budget.try_admit(cost) {
        (permit, bytes)
    } else {
        // While it waits for room, the decode holds nothing: the file is read again once it is admitted.
        drop(bytes);
        tracing::info!(job = job.id, cost, "decode waits for the memory budget");
        let permit = budget
            .admit_while(cost, &|| job.wanted())
            .ok_or(Failure::GivenUp)?;
        (permit, read(job)?)
    };
    let (running, in_flight) = budget.load();
    tracing::debug!(job = job.id, cost, running, in_flight, "decode admitted");
    still_wanted(job)?;
    // The staged image takes the file: it frees it once the codec has run, or reads it band by band as it
    // converts, when the codec can.
    let staged = match job.max_edge {
        Some(max_edge) => decode_thumbnail_staged(&bytes, extension, max_edge, limits),
        None => decode_staged(bytes, extension, limits),
    }
    .map_err(|error| Failure::of(&error))?;
    let name = RegionName::new(session, job.lease.slot);
    let publication = Publication {
        name: &name,
        session,
        generation: job.lease.generation,
    };
    #[cfg(feature = "fault-injection")]
    fault::before_publishing();
    // The codec has run, and cannot be interrupted: this is the first point where a decode given up meanwhile
    // stops.
    still_wanted(job)?;
    let pixel_samples = staged.pixel_samples().map_err(|error| Failure::of(&error))?;
    let mut writer = RegionWriter::create(
        &publication,
        pixel_samples,
        staged.gain_map_samples(),
        &mut reached,
    )
    .map_err(|error| Failure::of(&error))?;
    // The pixels are converted straight into the shared region: the f16 image is held once, not twice.
    let (pixels, map) = writer.samples_mut().map_err(|error| Failure::of(&error))?;
    let converted = staged
        .convert_into_while(pixels, &|| job.wanted())
        .map_err(|error| match error {
            DecodeError::Stopped => Failure::GivenUp,
            other => Failure::of(&other),
        })?;
    if let Some(gain_map) = &converted.gain_map {
        if map.len() != gain_map.samples().len() {
            return Err(Failure::Failed("the gain map changed size".to_owned()));
        }
        map.copy_from_slice(gain_map.samples());
    }
    reached(Stage::HalfWritten);
    // A writer dropped here removes its region: the host holds the slot until this job is answered.
    still_wanted(job)?;
    let description = ImageDescription::of_parts(
        converted.width,
        converted.height,
        &converted.encoding,
        converted.working.hdr_headroom.unwrap_or(1.0),
        converted.gain_map.as_ref(),
    );
    let published = writer
        .finish(&description, &mut reached)
        .map_err(|error| Failure::of(&error));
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
