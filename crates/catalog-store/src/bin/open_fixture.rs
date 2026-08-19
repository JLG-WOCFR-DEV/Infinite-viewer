#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "this feature-gated executable is a multi-process open fixture"
)]

//! Opens a catalogue after a parent-provided start gate and writes the result.

use std::env;
use std::fs;
use std::path::PathBuf;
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
    match outcome {
        Ok(version) => {
            fs::write(&result_path, format!("ok\n{version}\n"))
                .unwrap_or_else(|error| panic!("write result: {error}"));
        }
        Err(error) => {
            fs::write(&result_path, format!("err\n{error}\n"))
                .unwrap_or_else(|write_error| panic!("write result: {write_error}"));
        }
    }
}
