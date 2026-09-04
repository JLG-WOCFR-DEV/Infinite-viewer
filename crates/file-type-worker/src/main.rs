//! Dedicated Magika sidecar entry point.

use std::env;
use std::io;

use atlas_file_type_worker::{
    MagikaClassifier, WorkerEngine, WorkerStartupError, require_adjacent_runtime, serve,
};

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), WorkerStartupError> {
    let executable = env::current_exe().map_err(|_| WorkerStartupError::RuntimeUnavailable)?;
    let directory = executable
        .parent()
        .ok_or(WorkerStartupError::RuntimeUnavailable)?;
    let runtime = require_adjacent_runtime(directory)?;
    let committed = ort::init_from(runtime)
        .map_err(|_| WorkerStartupError::RuntimeUnavailable)?
        .commit();
    if !committed {
        return Err(WorkerStartupError::RuntimeUnavailable);
    }
    let classifier = MagikaClassifier::new()?;
    let mut engine = WorkerEngine::new(classifier);
    serve(&mut engine, &mut io::stdin().lock(), &mut io::stdout().lock())
        .map_err(|_| WorkerStartupError::RuntimeUnavailable)
}
