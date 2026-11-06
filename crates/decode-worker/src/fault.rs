//! Failures on demand, for the transport's tests: `--fault <kind>`. A crash ends the process; a stall hits the first
//! job only.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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
}

/// Far longer than the short lease of the tests, itself far longer than a small decode.
const STALL: Duration = Duration::from_millis(1_500);

static FAULT: OnceLock<Fault> = OnceLock::new();
static STALLED: AtomicBool = AtomicBool::new(false);

pub fn configure(arguments: &[String]) {
    let kind = arguments
        .iter()
        .position(|argument| argument == "--fault")
        .and_then(|at| arguments.get(at + 1));
    let fault = match kind.map(String::as_str) {
        Some("crash-after-header") => Fault::CrashAfterHeader,
        Some("crash-mid-write") => Fault::CrashMidWrite,
        Some("crash-before-report") => Fault::CrashBeforeReport,
        Some("stall") => Fault::Stall,
        _ => return,
    };
    let _ = FAULT.set(fault);
}

fn active() -> Option<Fault> {
    FAULT.get().copied()
}

pub fn before_publishing() {
    if active() == Some(Fault::Stall) && !STALLED.swap(true, Ordering::Relaxed) {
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
