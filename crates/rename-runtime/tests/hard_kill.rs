//! Hard-kills a child after the staging syscall and recovers from the durable journal.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "this integration test drives a real child process"
)]
#![cfg(any(target_os = "macos", windows))]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use atlas_catalog_store::{CatalogStore, CatalogStoreConfig};
use atlas_rename_core::{RenameOperationLineage, RenameOperationState};
use atlas_rename_runtime::{SystemJournalClock, recover_forward_rename};
use uuid::Uuid;

fn wait_for_ready(work: &Path) -> Uuid {
    let marker = work.join("ready");
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if let Ok(bytes) = fs::read(&marker)
            && bytes.len() == 16
        {
            return Uuid::from_bytes(bytes.as_slice().try_into().expect("ready marker uuid"));
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("hard-kill fixture did not publish a ready marker");
}

#[test]
fn hard_kill_after_staging_syscall_recovers_without_losing_the_file() {
    let work = tempfile::tempdir().expect("work directory");
    let mut child = Command::new(env!("CARGO_BIN_EXE_atlas-rename-hard-kill-fixture"))
        .arg(work.path())
        .spawn()
        .expect("spawn hard-kill fixture");
    let operation_id = wait_for_ready(work.path());
    child.kill().expect("hard-kill fixture");
    let status = child.wait().expect("reap hard-kill fixture");
    assert!(!status.success(), "fixture must terminate from the hard kill");

    let source = work.path().join("before.png");
    let target = work.path().join("after.png");
    let staging = work.path().join(".iv-stage-runtime-0000");
    assert!(!source.exists());
    assert!(staging.exists());
    assert!(!target.exists());

    let mut store = CatalogStore::open(&CatalogStoreConfig {
        database_path: work.path().join(".iv-rename-runtime-test.sqlite"),
        enable_wal: false,
        enable_fts5: true,
    })
    .expect("reopen catalogue after hard kill");
    let receipt = recover_forward_rename(&mut store, operation_id, &mut SystemJournalClock)
        .expect("recover after hard kill");
    assert_eq!(receipt.operation_id, operation_id);
    assert_eq!(receipt.state, RenameOperationState::Completed);
    assert_eq!(receipt.published_entries, 1);
    assert!(!source.exists());
    assert!(!staging.exists());
    assert!(
        fs::read(target).expect("published bytes").len() > 8,
        "recovered publication must keep the source bytes"
    );
}

#[test]
fn hard_kill_after_publish_syscall_recovers_without_duplicating_the_file() {
    let work = tempfile::tempdir().expect("work directory");
    let mut child = Command::new(env!("CARGO_BIN_EXE_atlas-rename-hard-kill-fixture"))
        .arg(work.path())
        .arg("publish")
        .spawn()
        .expect("spawn hard-kill fixture");
    let operation_id = wait_for_ready(work.path());
    child.kill().expect("hard-kill fixture");
    let status = child.wait().expect("reap hard-kill fixture");
    assert!(!status.success(), "fixture must terminate from the hard kill");

    let source = work.path().join("before.png");
    let target = work.path().join("after.png");
    let staging = work.path().join(".iv-stage-runtime-0000");
    assert!(!source.exists());
    assert!(!staging.exists());
    assert!(target.exists());

    let mut store = CatalogStore::open(&CatalogStoreConfig {
        database_path: work.path().join(".iv-rename-runtime-test.sqlite"),
        enable_wal: false,
        enable_fts5: true,
    })
    .expect("reopen catalogue after hard kill");
    let receipt = recover_forward_rename(&mut store, operation_id, &mut SystemJournalClock)
        .expect("recover after hard kill");
    assert_eq!(receipt.state, RenameOperationState::Completed);
    assert_eq!(receipt.published_entries, 1);
    assert!(!source.exists());
    assert!(!staging.exists());
    assert_eq!(
        store
            .completed_rename_operation(operation_id)
            .expect("completed evidence")
            .expect("completed row")
            .operation_id,
        operation_id
    );
}

#[test]
fn hard_kill_during_undo_staging_recovers_the_original_name() {
    let work = tempfile::tempdir().expect("work directory");
    let mut child = Command::new(env!("CARGO_BIN_EXE_atlas-rename-hard-kill-fixture"))
        .arg(work.path())
        .arg("undo-stage")
        .spawn()
        .expect("spawn Undo hard-kill fixture");
    let undo_operation_id = wait_for_ready(work.path());
    child.kill().expect("hard-kill Undo fixture");
    let status = child.wait().expect("reap Undo fixture");
    assert!(!status.success(), "fixture must terminate from the hard kill");

    let source = work.path().join("before.png");
    let renamed = work.path().join("after.png");
    assert!(!source.exists());
    assert!(!renamed.exists());

    let mut store = CatalogStore::open(&CatalogStoreConfig {
        database_path: work.path().join(".iv-rename-runtime-test.sqlite"),
        enable_wal: false,
        enable_fts5: true,
    })
    .expect("reopen catalogue after Undo hard kill");
    let unresolved = store
        .load_unresolved_rename_operations()
        .expect("load interrupted Undo");
    let operation = unresolved
        .iter()
        .find(|operation| operation.operation_id == undo_operation_id)
        .expect("interrupted Undo journal row");
    let staging = operation.entries[0]
        .staging_path
        .to_path_buf()
        .expect("Undo staging path");
    assert!(staging.exists());

    let receipt = recover_forward_rename(&mut store, undo_operation_id, &mut SystemJournalClock)
        .expect("recover Undo after staging hard kill");
    assert_eq!(receipt.state, RenameOperationState::Completed);
    assert!(source.exists());
    assert!(!renamed.exists());
    assert!(!staging.exists());
    assert!(
        fs::read(source).expect("restored bytes").len() > 8,
        "Undo recovery must keep the renamed bytes"
    );
    assert!(matches!(
        store
            .completed_rename_operation_evidence(undo_operation_id)
            .expect("completed Undo evidence")
            .expect("completed Undo row")
            .lineage,
        RenameOperationLineage::Undo { .. }
    ));
}

#[test]
fn hard_kill_during_undo_publish_recovers_without_duplication() {
    let work = tempfile::tempdir().expect("work directory");
    let mut child = Command::new(env!("CARGO_BIN_EXE_atlas-rename-hard-kill-fixture"))
        .arg(work.path())
        .arg("undo-publish")
        .spawn()
        .expect("spawn Undo publish hard-kill fixture");
    let undo_operation_id = wait_for_ready(work.path());
    child.kill().expect("hard-kill Undo publish fixture");
    let status = child.wait().expect("reap Undo publish fixture");
    assert!(!status.success(), "fixture must terminate from the hard kill");

    let source = work.path().join("before.png");
    let renamed = work.path().join("after.png");
    assert!(source.exists());
    assert!(!renamed.exists());

    let mut store = CatalogStore::open(&CatalogStoreConfig {
        database_path: work.path().join(".iv-rename-runtime-test.sqlite"),
        enable_wal: false,
        enable_fts5: true,
    })
    .expect("reopen catalogue after Undo publish hard kill");
    let receipt = recover_forward_rename(&mut store, undo_operation_id, &mut SystemJournalClock)
        .expect("recover Undo after publish hard kill");
    assert_eq!(receipt.state, RenameOperationState::Completed);
    assert!(source.exists());
    assert!(!renamed.exists());
    assert_eq!(
        store
            .completed_rename_operation(undo_operation_id)
            .expect("completed Undo evidence")
            .expect("completed Undo row")
            .operation_id,
        undo_operation_id
    );
}
