#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "this feature-gated executable is a multi-process open fixture"
)]

//! Opens a catalogue after a parent-provided start gate and writes the result.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use atlas_catalog_store::{CatalogStore, CatalogStoreConfig};

fn main() {
    let database_path = PathBuf::from(
        env::args()
            .nth(1)
            .unwrap_or_else(|| panic!("database path argument required")),
    );
    let work = PathBuf::from(
        env::args()
            .nth(2)
            .unwrap_or_else(|| panic!("work directory argument required")),
    );
    let worker_id = env::args()
        .nth(3)
        .unwrap_or_else(|| panic!("worker id argument required"));

    let go = work.join("go");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !go.exists() {
        assert!(Instant::now() < deadline, "start gate was not published");
        thread::sleep(Duration::from_millis(10));
    }

    let result_path = work.join(format!("result-{worker_id}"));
    let outcome = CatalogStore::open(&CatalogStoreConfig::local_default(database_path)).and_then(|store| {
        store.quick_check()?;
        store.schema_version()
    });
    let record = match outcome {
        Ok(version) => format!("ok\n{version}\n"),
        Err(error) => format!("err\n{error}\n"),
    };
    publish_result(&result_path, |pending| fs::write(pending, record.as_bytes()))
        .unwrap_or_else(|error| panic!("publish result: {error}"));
}

fn publish_result(result_path: &Path, write_record: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    // The parent treats the final filename as readiness. File creation is visible
    // before fs::write finishes, so publish only a closed, complete staging file.
    let pending = result_path.with_extension("pending");
    write_record(&pending)?;
    fs::rename(pending, result_path)
}

#[cfg(test)]
mod tests {
    use super::{fs, io, publish_result};

    #[test]
    fn result_marker_is_not_visible_during_an_incomplete_write() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let result = directory.path().join("result-0");
        publish_result(&result, |pending| {
            fs::write(pending, b"ok\n")?;
            assert!(!result.exists(), "the parent must not observe a partial record");
            fs::write(pending, b"ok\n17\n")
        })?;
        assert_eq!(fs::read_to_string(result)?, "ok\n17\n");
        Ok(())
    }

    #[test]
    fn failed_result_write_never_publishes_a_ready_marker() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let result = directory.path().join("result-0");
        let outcome = publish_result(&result, |pending| {
            fs::write(pending, b"ok\n")?;
            Err(io::Error::other("injected incomplete write"))
        });
        assert!(outcome.is_err());
        assert!(!result.exists());
        Ok(())
    }
}
