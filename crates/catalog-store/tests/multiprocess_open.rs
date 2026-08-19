//! Injects bounded multi-process catalogue open/migration contention.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "this integration test drives real child processes"
)]

use std::fs;
use std::path::Path;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use atlas_catalog_store::{CatalogStore, CatalogStoreConfig};

const WORKER_COUNT: usize = 4;

fn spawn_open_fixture(database_path: &Path, work: &Path, worker_id: usize) -> Child {
    Command::new(env!("CARGO_BIN_EXE_atlas-catalog-open-fixture"))
        .arg(database_path)
        .arg(work)
        .arg(worker_id.to_string())
        .spawn()
        .unwrap_or_else(|error| panic!("spawn catalog open fixture {worker_id}: {error}"))
}

fn wait_for_results(work: &Path) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_mins(1);
    loop {
        let mut results = Vec::with_capacity(WORKER_COUNT);
        for worker_id in 0..WORKER_COUNT {
            let path = work.join(format!("result-{worker_id}"));
            match fs::read_to_string(&path) {
                Ok(contents) => results.push(contents),
                Err(_) => break,
            }
        }
        if results.len() == WORKER_COUNT {
            return results;
        }
        assert!(
            Instant::now() < deadline,
            "catalog open fixtures did not publish all result markers"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn assert_healthy_catalog(database_path: &Path, expected_version: i64) {
    let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.to_path_buf()))
        .expect("reopen catalogue after multi-process contention");
    store.quick_check().expect("catalogue quick_check");
    assert_eq!(store.schema_version().expect("schema version"), expected_version);
}

fn run_contending_opens(database_path: &Path, work: &Path) -> i64 {
    let children: Vec<Child> = (0..WORKER_COUNT)
        .map(|worker_id| spawn_open_fixture(database_path, work, worker_id))
        .collect();
    fs::write(work.join("go"), b"go").expect("publish start gate");
    let results = wait_for_results(work);
    for (worker_id, mut child) in children.into_iter().enumerate() {
        let status = child
            .wait()
            .unwrap_or_else(|error| panic!("reap catalog open fixture {worker_id}: {error}"));
        assert!(status.success(), "fixture {worker_id} must exit successfully");
    }

    let versions: Vec<i64> = results
        .iter()
        .enumerate()
        .map(|(worker_id, contents)| {
            let mut lines = contents.lines();
            assert_eq!(lines.next(), Some("ok"), "fixture {worker_id} failed: {contents}");
            lines
                .next()
                .expect("fixture schema version")
                .parse::<i64>()
                .expect("schema version integer")
        })
        .collect();
    let expected = versions[0];
    assert!(
        versions.iter().all(|version| *version == expected),
        "contending opens must agree on schema version: {versions:?}"
    );
    expected
}

#[test]
fn multiprocess_open_creates_and_migrates_an_empty_catalog() {
    let work = tempfile::tempdir().expect("work directory");
    let database_path = work.path().join("catalog.sqlite3");
    let version = run_contending_opens(&database_path, work.path());
    assert_healthy_catalog(&database_path, version);
}

#[test]
fn multiprocess_open_of_an_existing_catalog_stays_healthy() {
    let work = tempfile::tempdir().expect("work directory");
    let database_path = work.path().join("catalog.sqlite3");
    let created = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))
        .expect("create catalogue before contention");
    let expected = created.schema_version().expect("created schema version");
    drop(created);

    let version = run_contending_opens(&database_path, work.path());
    assert_eq!(version, expected);
    assert_healthy_catalog(&database_path, expected);
}
