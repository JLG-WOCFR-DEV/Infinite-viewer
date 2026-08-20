use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::{WorkerRuntime, default_lease_directory};

/// Runs the media-worker command-line process with the supplied arguments.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, the lease runtime cannot start, or the stdio protocol fails.
pub fn run_cli(args: impl Iterator<Item = String>) -> Result<()> {
    let options = Options::parse(args)?;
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::Options;

    #[test]
    fn parses_the_shared_cli_for_both_binary_names() -> Result<(), Box<dyn std::error::Error>> {
        let options = Options::parse(
            ["--parallel", "2", "--lease-dir", "custom-leases"]
                .into_iter()
                .map(str::to_owned),
        )?;
        assert_eq!(options.parallel, 2);
        assert_eq!(options.lease_directory, PathBuf::from("custom-leases"));
        assert!(Options::parse(["--parallel", "0"].into_iter().map(str::to_owned)).is_err());
        Ok(())
    }
}
