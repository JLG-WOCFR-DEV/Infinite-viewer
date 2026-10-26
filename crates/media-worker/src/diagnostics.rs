//! Worker diagnostics on stderr.
//!
//! The V1 shell reads each stderr line of the worker as its latest diagnostic. A line therefore carries the
//! message alone, as the worker printed it before it used `tracing`, and only this crate's warnings and errors
//! reach it: dependency events (`jxl-oxide` traces, for instance) never become a shell diagnostic.

use tracing::Subscriber;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::{Layer, filter::Targets};

/// The formatting and filtering layer behind [`init_stderr_diagnostics`], with its writer as a parameter so a
/// test can read what the worker would print.
pub fn stderr_layer<S, W>(writer: W) -> impl Layer<S>
where
    S: Subscriber + for<'span> LookupSpan<'span>,
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_level(false)
        .with_target(false)
        .without_time()
        .with_filter(Targets::new().with_target(env!("CARGO_CRATE_NAME"), tracing::Level::WARN))
}

/// Installs the stderr layer as the process-wide subscriber. Does nothing if one is already installed.
pub fn init_stderr_diagnostics() {
    use tracing_subscriber::prelude::*;

    let _already_installed = tracing_subscriber::registry()
        .with(stderr_layer(std::io::stderr))
        .try_init();
}
