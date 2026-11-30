//! Failures on demand, for the transport's tests: `--fault <kind>`. A crash ends the process; a stall hits one job
//! only, the first or the second.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use media_transport::Stage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// Dies with the region's header written.
    CrashAfterHeader,
    /// Dies with half of the pixels written.
    CrashMidWrite,
    /// Dies with the region complete, before saying so.
    CrashBeforeReport,
    /// Stops the first job before it publishes, past any short lease.
    Stall,
    /// Stops the second job instead, so that the first one decodes as usual.
    StallSecond,
}

/// Far longer than the short lease of the tests, itself far longer than a small decode.
const STALL: Duration = Duration::from_millis(1_500);

// In the concurrent transport test, each worker job announces that it has reached publication
// and waits for the test to release both jobs. The deadline also releases a failed test.
static PUBLISH_GATE: OnceLock<PathBuf> = OnceLock::new();
static FAULT: OnceLock<Fault> = OnceLock::new();
static STALLED: AtomicBool = AtomicBool::new(false);
/// The jobs that reached the point where a stall happens.
static REACHED: AtomicU64 = AtomicU64::new(0);

pub fn configure(arguments: &[String]) {
    if let Some(directory) = arguments
        .windows(2)
        .find(|pair| pair[0] == "--publish-gate")
        .map(|pair| PathBuf::from(&pair[1]))
    {
        let _ = PUBLISH_GATE.set(directory);
    }
    let kind = arguments
        .iter()
        .position(|argument| argument == "--fault")
        .and_then(|at| arguments.get(at + 1));
    let fault = match kind.map(String::as_str) {
        Some("crash-after-header") => Fault::CrashAfterHeader,
        Some("crash-mid-write") => Fault::CrashMidWrite,
        Some("crash-before-report") => Fault::CrashBeforeReport,
        Some("stall") => Fault::Stall,
        Some("stall-second") => Fault::StallSecond,
        _ => return,
    };
    let _ = FAULT.set(fault);
}

fn active() -> Option<Fault> {
    FAULT.get().copied()
}

pub fn before_publishing() {
    let job = REACHED.fetch_add(1, Ordering::Relaxed);
    if let Some(directory) = PUBLISH_GATE.get() {
        let release = directory.join("release");
        if std::fs::write(directory.join(format!("ready-{job}")), []).is_ok() {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !release.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        return;
    }
    let stalls = match active() {
        Some(Fault::Stall) => !STALLED.swap(true, Ordering::Relaxed),
        Some(Fault::StallSecond) => job == 1,
        _ => false,
    };
    if stalls {
        std::thread::sleep(STALL);
    }
}

pub fn reached(stage: Stage) {
    match (stage, active()) {
        (Stage::HeaderWritten, Some(Fault::CrashAfterHeader))
        | (Stage::HalfWritten, Some(Fault::CrashMidWrite)) => {
            std::process::abort();
        }
        _ => {}
    }
}

pub fn before_report() {
    if active() == Some(Fault::CrashBeforeReport) {
        std::process::abort();
    }
}
