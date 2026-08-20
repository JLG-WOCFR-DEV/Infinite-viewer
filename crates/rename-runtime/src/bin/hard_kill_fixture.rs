#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "this feature-gated executable is a hard-kill integration fixture"
)]

//! Parks after a native rename syscall and before the matching journal checkpoint.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use atlas_catalog_store::{CatalogStore, CatalogStoreConfig};
use atlas_library_scanner::{ScanOptions, scan_root};
use atlas_native_path_key::NativePathKey;
use atlas_rename_core::{
    PreparedRenameEntry, PreparedRenameOperation, RenameEntryState, RenameOperationState, TransitionKind,
};
use atlas_rename_fs::{fingerprint_regular_file, publish_rename_entry, stage_rename_entry};
use atlas_rename_runtime::{SystemJournalClock, execute_prepared_rename, prepare_rename_undo};
use image::{ImageBuffer, Rgba};
use uuid::Uuid;

fn write_png(path: &Path) {
    ImageBuffer::from_pixel(2, 2, Rgba([1_u8, 1, 1, u8::MAX]))
        .save(path)
        .unwrap_or_else(|error| panic!("fixture png: {error}"));
}

fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_millis(),
    )
    .expect("timestamp")
}

fn main() {
    let work = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| panic!("work directory argument required")),
    );
    let mode = std::env::args().nth(2).unwrap_or_else(|| "stage".to_owned());
    let source = work.join("before.png");
    write_png(&source);
    let report = scan_root(&work, ScanOptions::default()).unwrap_or_else(|error| panic!("scan: {error}"));
    let config = CatalogStoreConfig {
        database_path: work.join(".iv-rename-runtime-test.sqlite"),
        enable_wal: false,
        enable_fts5: true,
    };
    let mut store = CatalogStore::open(&config).unwrap_or_else(|error| panic!("catalog: {error}"));
    let summary = store
        .apply_scan_report(&report)
        .unwrap_or_else(|error| panic!("apply: {error}"));
    let record = store
        .list_browse_assets(summary.root_id, 0, 1)
        .unwrap_or_else(|error| panic!("browse: {error}"))
        .assets
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("catalogue source missing"));
    let canonical = fs::canonicalize(&work).unwrap_or_else(|error| panic!("canonicalize: {error}"));
    let source_key = NativePathKey::from_absolute_path(&canonical.join("before.png"))
        .unwrap_or_else(|error| panic!("source key: {error}"));
    let forward_operation = PreparedRenameOperation::new(
        Uuid::new_v4(),
        summary.root_id,
        [0x41; 32],
        [0x42; 32],
        now_ms(),
        vec![PreparedRenameEntry::new(
            record.asset_id,
            record.location_key,
            source_key.clone(),
            NativePathKey::from_absolute_path(&canonical.join("after.png"))
                .unwrap_or_else(|error| panic!("target key: {error}")),
            NativePathKey::from_absolute_path(&canonical.join(".iv-stage-runtime-0000"))
                .unwrap_or_else(|error| panic!("staging key: {error}")),
            fingerprint_regular_file(&source_key).unwrap_or_else(|error| panic!("fingerprint: {error}")),
            TransitionKind::Rename,
            None,
            None,
            0,
        )],
    )
    .unwrap_or_else(|error| panic!("operation: {error}"));
    let operation = if mode.starts_with("undo-") {
        execute_prepared_rename(&mut store, &forward_operation, &mut SystemJournalClock)
            .unwrap_or_else(|error| panic!("complete forward rename: {error}"));
        prepare_rename_undo(
            &mut store,
            forward_operation.operation_id(),
            Uuid::new_v4(),
            now_ms(),
        )
        .unwrap_or_else(|error| panic!("prepare undo: {error}"))
    } else {
        forward_operation
    };
    store
        .prepare_rename_operation(&operation)
        .unwrap_or_else(|error| panic!("prepare: {error}"));
    let mut revision = store
        .transition_rename_operation(
            operation.operation_id(),
            0,
            RenameOperationState::Prepared,
            RenameOperationState::Staging,
            now_ms(),
            None,
        )
        .unwrap_or_else(|error| panic!("staging transition: {error}"));
    stage_rename_entry(&operation.entries()[0]).unwrap_or_else(|error| panic!("stage: {error}"));
    if mode.ends_with("publish") {
        revision = store
            .checkpoint_rename_entry(
                operation.operation_id(),
                0,
                revision,
                RenameOperationState::Staging,
                RenameEntryState::Planned,
                RenameEntryState::Staged,
                now_ms(),
                None,
                None,
            )
            .unwrap_or_else(|error| panic!("staged checkpoint: {error}"));
        store
            .transition_rename_operation(
                operation.operation_id(),
                revision,
                RenameOperationState::Staging,
                RenameOperationState::Publishing,
                now_ms(),
                None,
            )
            .unwrap_or_else(|error| panic!("publishing transition: {error}"));
        publish_rename_entry(&operation.entries()[0]).unwrap_or_else(|error| panic!("publish: {error}"));
    }
    fs::write(work.join("ready"), operation.operation_id().as_bytes())
        .unwrap_or_else(|error| panic!("ready marker: {error}"));
    loop {
        thread::sleep(Duration::from_mins(1));
    }
}
