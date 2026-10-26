use anyhow::Result;
use atlas_media_worker::{init_stderr_diagnostics, run_cli};

fn main() -> Result<()> {
    init_stderr_diagnostics();
    run_cli(std::env::args().skip(1))
}
