//! Diagnostic log, rotating under the preview's data directory.
//!
//! `tracing` events go to a file distinct from the V1 log: each launch starts a new file and keeps the previous
//! ones, and a file that reaches [`MAX_FILE_BYTES`] rotates too.
//!
//! Log lines never carry paths. As a second line of defence, the writer replaces the home directory with `~`, so a
//! path that slips into an error message does not reveal the account name or the library layout.

use std::borrow::Cow;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use tracing::Level;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::writer::MakeWriterExt as _;

use crate::error::ViewerError;

/// Name of the current log file.
pub const LOG_FILE: &str = "viewer.log";
/// Files kept, the current one included.
pub const KEPT_FILES: usize = 5;
/// Size at which the current file rotates.
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// A text replaced in every line before it is written, and its replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redaction {
    pub text: String,
    pub replacement: &'static str,
}

/// The rotating log file. Cloning shares the same file.
#[derive(Clone)]
pub struct RotatingLog {
    state: Arc<Mutex<State>>,
}

struct State {
    directory: PathBuf,
    file: File,
    written: u64,
    max_bytes: u64,
    redactions: Vec<Redaction>,
}

impl RotatingLog {
    /// Rotates the files in `directory` and starts a new current file.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the directory or the file cannot be created.
    pub fn open(directory: &Path, max_bytes: u64, mut redactions: Vec<Redaction>) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        rotate(directory)?;
        // The longest text first, so a nested location is replaced before its parent.
        redactions.retain(|redaction| !redaction.text.is_empty());
        redactions.sort_by_key(|redaction| std::cmp::Reverse(redaction.text.len()));
        Ok(Self {
            state: Arc::new(Mutex::new(State {
                directory: directory.to_path_buf(),
                file: create(directory)?,
                written: 0,
                max_bytes,
                redactions,
            })),
        })
    }
}

/// Path of log file `index`: 0 is the current file, then older ones.
#[must_use]
pub fn file_path(directory: &Path, index: usize) -> PathBuf {
    if index == 0 {
        directory.join(LOG_FILE)
    } else {
        directory.join(format!("viewer.{index}.log"))
    }
}

fn create(directory: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(file_path(directory, 0))
}

fn rotate(directory: &Path) -> io::Result<()> {
    let ignore_missing = |result: io::Result<()>| match result {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    ignore_missing(fs::remove_file(file_path(directory, KEPT_FILES - 1)))?;
    for index in (0..KEPT_FILES - 1).rev() {
        ignore_missing(fs::rename(
            file_path(directory, index),
            file_path(directory, index + 1),
        ))?;
    }
    Ok(())
}

/// `text` with every redaction applied.
#[must_use]
pub fn redact<'a>(text: &'a str, redactions: &[Redaction]) -> Cow<'a, str> {
    let mut text = Cow::Borrowed(text);
    for redaction in redactions {
        if text.contains(redaction.text.as_str()) {
            text = Cow::Owned(text.replace(redaction.text.as_str(), redaction.replacement));
        }
    }
    text
}

impl Write for RotatingLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let line = String::from_utf8_lossy(buf);
        let line = redact(&line, &state.redactions);
        let length = line.len() as u64;
        if state.written > 0 && state.written + length > state.max_bytes {
            state.file.flush()?;
            rotate(&state.directory)?;
            state.file = create(&state.directory)?;
            state.written = 0;
        }
        state.file.write_all(line.as_bytes())?;
        state.written += length;
        drop(state);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .file
            .flush()
    }
}

impl<'a> MakeWriter<'a> for RotatingLog {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// The home directory, replaced by `~` in log lines.
#[must_use]
pub fn default_redactions(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Vec<Redaction> {
    ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(env)
        .map(|home| Redaction {
            text: home.to_string_lossy().trim_end_matches(['/', '\\']).to_owned(),
            replacement: "~",
        })
        .filter(|redaction| redaction.text.len() > 1)
        .collect()
}

/// Installs the global subscriber: the rotating file under `logs` when it can be opened, and standard error in
/// debug builds. Returns the reason the file is unavailable, for the status bar.
pub fn init(logs: Option<&Path>) -> Option<ViewerError> {
    let file = logs.map(|logs| {
        RotatingLog::open(
            logs,
            MAX_FILE_BYTES,
            default_redactions(|name| std::env::var_os(name)),
        )
    });
    let (file, failure) = match file {
        Some(Ok(file)) => (Some(file), None),
        Some(Err(error)) => (None, Some(ViewerError::LogDirectory(error))),
        None => (None, None),
    };
    let builder = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(Level::INFO);
    let installed = match file {
        Some(file) if cfg!(debug_assertions) => builder.with_writer(file.and(io::stderr)).try_init(),
        Some(file) => builder.with_writer(file).try_init(),
        None => builder.with_writer(io::stderr).try_init(),
    };
    if let Err(error) = installed {
        tracing::warn!(%error, "a global subscriber was already installed");
    }
    failure
}
