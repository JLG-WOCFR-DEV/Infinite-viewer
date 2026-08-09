use std::path::PathBuf;

use anyhow::{Context, Result};
use atlas_media_worker::{WorkerRuntime, default_lease_directory};

fn main() -> Result<()> {
    let options = Options::parse(std::env::args().skip(1))?;
    WorkerRuntime::new(options.parallel, options.lease_directory)?.run_stdio()?;
    Ok(())
}

struct Options {
    parallel: u16,
    lease_directory: PathBuf,
}

impl Options {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self> {
        let mut parallel = 4_u16;
        let mut lease_directory = default_lease_directory();
        let mut args = args;
        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--parallel" => {
                    let value = args.next().context("--parallel requires a value")?;
                    parallel = value.parse().context("invalid --parallel value")?;
                    if parallel == 0 {
                        anyhow::bail!("--parallel must be greater than zero");
                    }
                }
                "--lease-dir" => {
                    lease_directory = PathBuf::from(args.next().context("--lease-dir requires a value")?);
                }
                other => anyhow::bail!("unknown media worker argument: {other}"),
            }
        }
        Ok(Self {
            parallel,
            lease_directory,
        })
    }
}
