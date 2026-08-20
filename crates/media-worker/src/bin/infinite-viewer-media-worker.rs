use anyhow::Result;
use atlas_media_worker::run_cli;

fn main() -> Result<()> {
    run_cli(std::env::args().skip(1))
}
