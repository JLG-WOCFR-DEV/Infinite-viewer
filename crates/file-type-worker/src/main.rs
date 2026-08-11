//! Dedicated Magika sidecar entry point.

use std::env;
use std::io;

use atlas_file_type_worker::{MagikaClassifier, WorkerEngine, WorkerStartupError, serve};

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
    #[cfg(target_os = "macos")]
    let runtime = directory.join("libonnxruntime.dylib");
    #[cfg(target_os = "windows")]
    let runtime = directory.join("onnxruntime.dll");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let runtime = directory.join("libonnxruntime.so");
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
