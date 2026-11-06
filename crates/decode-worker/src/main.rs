//! The v2 decode worker: a separate process, so that a codec that crashes on a file takes nothing else with it.
//!
//! It reads commands on stdin and answers on stdout, one JSON object per line, and hands pixels over in shared
//! memory (`media-transport`). When its stdin ends, the host is gone: it finishes what it was doing and removes every
//! region of its session, since nobody will claim them.

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use media_decode::{Limits, decode_working_named};
use media_transport::{
    Command, Event, Lease, PROTOCOL_VERSION, Publication, RegionName, Stage, publish, remove_session,
};

/// Decodes at once. Each decode is parallel inside, so more would only compete for the same cores.
const DECODE_THREADS: usize = 2;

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
            let (queue, output) = (Arc::clone(&queue), Arc::clone(&output));
            thread::spawn(move || work(session, &queue, &output))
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

fn work(session: u64, queue: &Mutex<Receiver<Job>>, output: &Mutex<std::io::Stdout>) {
    loop {
        let job = queue.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(job) = job else { return };
        let event = match decode(session, &job) {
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

/// Reads, decodes and publishes one file. Messages name no path: the host knows which file it asked for.
fn decode(session: u64, job: &Job) -> Result<u64, String> {
    let bytes =
        std::fs::read(&job.path).map_err(|error| format!("the file cannot be read: {}", error.kind()))?;
    let extension = Path::new(&job.path)
        .extension()
        .and_then(|extension| extension.to_str());
    let limits = Limits {
        max_pixels: job.max_pixels,
    };
    let image = decode_working_named(&bytes, extension, limits).map_err(|error| error.to_string())?;
    drop(bytes);
    let name = RegionName::new(session, job.lease.slot);
    let publication = Publication {
        name: &name,
        session,
        generation: job.lease.generation,
    };
    #[cfg(feature = "fault-injection")]
    fault::before_publishing();
    publish(&image, &publication, &mut reached).map_err(|error| error.to_string())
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
