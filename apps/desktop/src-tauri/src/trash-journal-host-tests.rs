use super::*;
struct OwnedFilesystem {
    directory: PathBuf,
    fail_before_move: bool,
    fail_after_move: bool,
    fail_restore: bool,
    bookmark_target: Option<PathBuf>,
}
impl TrashFilesystem for OwnedFilesystem {
    fn directory(&self, _: &Path) -> Result<PathBuf, String> {
        Ok(self.directory.clone())
    }
    fn move_file(&self, source: &Path) -> Result<PathBuf, String> {
        if self.fail_before_move {
            return Err("owned fixture move refused".to_owned());
        }
        let receipt = self
            .directory
            .join(source.file_name().ok_or("missing fixture name")?);
        std::fs::rename(source, &receipt).map_err(error)?;
        if self.fail_after_move {
            return Err("fixture stopped before receipt persistence".to_owned());
        }
        Ok(receipt)
    }
    fn restore_file(&self, receipt: &Path, target: &Path) -> Result<(), String> {
        if self.fail_restore {
            return Err("fixture stopped before OS restore".to_owned());
        }
        if target.exists() {
            return Err("fixture target occupied".to_owned());
        }
        std::fs::rename(receipt, target).map_err(error)
    }
    fn recovery_bookmark(&self, _: &Path) -> Result<Option<Vec<u8>>, String> {
        Ok(self.bookmark_target.as_ref().map(|_| vec![1]))
    }
    fn resolve_bookmark(&self, _: &[u8]) -> Result<PathBuf, String> {
        self.bookmark_target
            .clone()
            .ok_or_else(|| "fixture bookmark unavailable".to_owned())
    }
}
struct Fixture {
    config: CatalogStoreConfig,
    filesystem: OwnedFilesystem,
    source: PathBuf,
    asset: Uuid,
    location: Uuid,
}
impl Fixture {
    fn new(path: &Path) -> Result<(Self, CatalogStore), Box<dyn std::error::Error>> {
        let folder = path.join("source");
        let directory = path.join("owned-trash");
        std::fs::create_dir(&folder)?;
        std::fs::create_dir(&directory)?;
        let source = folder.join("image.png");
        image::RgbaImage::new(2, 2).save(&source)?;
        let source = source.canonicalize()?;
        let config = CatalogStoreConfig::local_default(path.join("catalog.sqlite3"));
        let mut store = CatalogStore::open(&config)?;
        let report = library_scanner::scan_root(&folder, library_scanner::ScanOptions::default())?;
        let summary = store.apply_scan_report(&report)?;
        let row = &store.list_browse_assets(summary.root_id, 0, 10)?.assets[0];
        Ok((
            Self {
                config,
                filesystem: OwnedFilesystem {
                    directory,
                    fail_before_move: false,
                    fail_after_move: false,
                    fail_restore: false,
                    bookmark_target: None,
                },
                source,
                asset: row.asset_id,
                location: row.location_key,
            },
            store,
        ))
    }
    fn trash(&self, store: &mut CatalogStore) -> Result<(), String> {
        move_to_trash(store, &self.filesystem, &self.source, self.asset, self.location)
    }
}

#[test]
fn recovery_bookmark_cannot_redirect_to_a_matching_hard_link_outside_the_recorded_trash()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (mut fixture, mut store) = Fixture::new(directory.path())?;
    let outside = directory.path().join("owned-outside.png");
    std::fs::hard_link(&fixture.source, &outside)?;
    let bytes = std::fs::read(&fixture.source)?;
    fixture.filesystem.bookmark_target = Some(outside.clone());
    fixture.filesystem.fail_after_move = true;
    assert!(fixture.trash(&mut store).is_err());
    drop(store);
    let mut store = CatalogStore::open(&fixture.config)?;
    assert_eq!(recover_pending(&mut store, &fixture.filesystem)?, 1);
    assert!(undo(&mut store, &fixture.filesystem).is_err());
    assert_eq!(std::fs::read(&outside)?, bytes);
    assert!(!fixture.source.exists());
    fixture.filesystem.bookmark_target = Some(fixture.filesystem.directory.join("image.png"));
    assert_eq!(recover_pending(&mut store, &fixture.filesystem)?, 0);
    assert!(undo(&mut store, &fixture.filesystem)?);
    assert_eq!(std::fs::read(&fixture.source)?, bytes);
    assert_eq!(std::fs::read(&outside)?, bytes);
    Ok(())
}
#[test]
fn receipt_gap_recovers_by_identity_after_reopen_and_undo_preserves_bytes()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (mut fixture, mut store) = Fixture::new(directory.path())?;
    let bytes = std::fs::read(&fixture.source)?;
    fixture.filesystem.fail_after_move = true;
    assert!(fixture.trash(&mut store).is_err());
    assert!(!fixture.source.exists());
    assert_eq!(
        store.last_trash()?.ok_or("missing intent")?.state,
        TrashState::Prepared
    );
    drop(store);
    let mut store = CatalogStore::open(&fixture.config)?;
    assert_eq!(recover_pending(&mut store, &fixture.filesystem)?, 0);
    assert_eq!(
        store.last_trash()?.ok_or("missing receipt")?.state,
        TrashState::Trashed
    );
    assert!(undo(&mut store, &fixture.filesystem)?);
    assert_eq!(std::fs::read(&fixture.source)?, bytes);
    assert!(store.last_trash()?.is_none());
    Ok(())
}
#[test]
fn pending_restore_finishes_after_reopen_and_a_completed_restore_is_not_repeated()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (mut fixture, mut store) = Fixture::new(directory.path())?;
    let bytes = std::fs::read(&fixture.source)?;
    fixture.trash(&mut store)?;
    fixture.filesystem.fail_restore = true;
    assert!(undo(&mut store, &fixture.filesystem).is_err());
    assert_eq!(
        store.last_trash()?.ok_or("missing restore intent")?.state,
        TrashState::Restoring
    );
    drop(store);
    fixture.filesystem.fail_restore = false;
    let mut store = CatalogStore::open(&fixture.config)?;
    assert_eq!(recover_pending(&mut store, &fixture.filesystem)?, 0);
    assert_eq!(std::fs::read(&fixture.source)?, bytes);
    assert_eq!(recover_pending(&mut store, &fixture.filesystem)?, 0);
    assert!(!undo(&mut store, &fixture.filesystem)?);
    Ok(())
}
#[test]
fn occupied_destination_and_replaced_receipt_keep_the_original_and_history()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (fixture, mut store) = Fixture::new(directory.path())?;
    let bytes = std::fs::read(&fixture.source)?;
    fixture.trash(&mut store)?;
    std::fs::write(&fixture.source, b"owned collision")?;
    assert!(undo(&mut store, &fixture.filesystem).is_err());
    assert_eq!(std::fs::read(&fixture.source)?, b"owned collision");
    std::fs::remove_file(&fixture.source)?;
    let receipt = fixture.filesystem.directory.join("image.png");
    let parked = fixture.filesystem.directory.join("parked.png");
    std::fs::rename(&receipt, &parked)?;
    std::fs::write(&receipt, &bytes)?;
    assert!(undo(&mut store, &fixture.filesystem).is_err());
    assert_eq!(std::fs::read(&parked)?, bytes);
    assert_eq!(
        store.last_trash()?.ok_or("lost receipt")?.state,
        TrashState::Trashed
    );
    Ok(())
}

#[cfg(all(feature = "e2e", target_os = "macos"))]
#[test]
#[ignore = "isolated subprocess entry point for owned native crash qualification"]
fn native_crash_child() -> Result<(), Box<dyn std::error::Error>> {
    let directory =
        PathBuf::from(std::env::var_os("IV_OWNED_TRASH_CRASH_ROOT").ok_or("missing owned crash root")?);
    let stage: u8 = std::env::var("IV_OWNED_TRASH_CRASH_STAGE")?.parse()?;
    let (fixture, mut store) = Fixture::new(&directory)?;
    std::fs::copy(&fixture.source, directory.join("owned-expected.png"))?;
    store.update_asset_classification(fixture.asset, 5, true, Some("yellow"), 1)?;
    store.set_asset_note(fixture.asset, "Owned crash qualification note")?;
    let root = store
        .resolve_native_location(fixture.asset, fixture.location)?
        .root_id;
    store.set_canvas_position(
        root,
        fixture.location,
        catalog_store::CanvasRect::new(12.0, 24.0, 320.0, 180.0)?,
        2,
    )?;
    let marker = directory.join("owned-boundary.txt");
    if stage >= 4 {
        move_to_trash(
            &mut store,
            &MacosTrashFilesystem,
            &fixture.source,
            fixture.asset,
            fixture.location,
        )?;
    }
    arm_e2e_interrupt(stage, true)?;
    std::thread::spawn(move || {
        while e2e_reached() != stage {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Only this child creates this exact marker in its isolated parent-owned directory.
        if std::fs::write(marker, [stage]).is_err() {
            std::process::exit(2);
        }
    });
    if stage >= 4 {
        undo(&mut store, &MacosTrashFilesystem)?;
    } else {
        move_to_trash(
            &mut store,
            &MacosTrashFilesystem,
            &fixture.source,
            fixture.asset,
            fixture.location,
        )?;
    }
    Err("the armed native crash boundary unexpectedly returned".into())
}

#[cfg(all(feature = "e2e", target_os = "macos"))]
#[test]
#[ignore = "real macOS SIGKILL matrix; run serially with an explicit bounded Portly job"]
fn native_sigkill_boundaries_recover_exact_file_and_catalogue() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    for stage in 1..=5_u8 {
        let mut directory = OwnedCrashDirectory {
            root: Some(
                tempfile::Builder::new()
                    .prefix("iv-owned-native-crash-")
                    .tempdir()?,
            ),
            passed: false,
        };
        let mut child = OwnedCrashChild(
            Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "trash_journal_host::tests::native_crash_child",
                    "--ignored",
                    "--nocapture",
                ])
                .env("IV_OWNED_TRASH_CRASH_ROOT", directory.path()?)
                .env("IV_OWNED_TRASH_CRASH_STAGE", stage.to_string())
                .stdout(Stdio::null())
                .stderr(Stdio::inherit())
                .spawn()?,
        );
        let started = Instant::now();
        let marker = directory.path()?.join("owned-boundary.txt");
        while !marker.exists() {
            if child.0.try_wait()?.is_some() {
                return Err("owned native crash child exited before its boundary".into());
            }
            if started.elapsed() > Duration::from_mins(3) {
                child.0.kill()?;
                child.0.wait()?;
                // Preserve the isolated profile if its owned file still needs recovery.
                return Err(format!("native crash stage {stage} did not reach its boundary").into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(std::fs::read(&marker)?, [stage]);
        let config = CatalogStoreConfig::local_default(directory.path()?.join("catalog.sqlite3"));
        let store = CatalogStore::open(&config)?;
        let operation = store.last_trash()?.ok_or("missing native crash intent")?;
        let asset = operation.evidence.asset_id;
        let location = operation.evidence.location_id;
        let original = operation.evidence.original_path.to_path_buf()?;
        let expected = operation.evidence.fingerprint.clone();
        child.0.kill()?;
        assert_eq!(child.0.wait()?.signal(), Some(9));
        drop(store);
        let mut store = CatalogStore::open(&config)?;
        if recover_pending(&mut store, &MacosTrashFilesystem)? != 0 {
            return Err(format!("native crash stage {stage} remains pending").into());
        }
        if stage == 2 || stage == 3 {
            assert!(undo(&mut store, &MacosTrashFilesystem)?);
        }
        assert!(same_file(&original, &expected));
        assert_eq!(
            std::fs::read(&original)?,
            std::fs::read(directory.path()?.join("owned-expected.png"))?
        );
        assert!(store.last_trash()?.is_none());
        assert_eq!(
            store.asset_note(asset)?.as_deref(),
            Some("Owned crash qualification note")
        );
        let root = store.resolve_native_location(asset, location)?.root_id;
        let page = store.list_browse_assets(root, 0, 10)?;
        assert_eq!(page.assets.len(), 1);
        assert_eq!(page.assets[0].location_key, location);
        assert_eq!(page.assets[0].rating, 5);
        assert!(page.assets[0].favorite);
        assert_eq!(page.assets[0].label.as_deref(), Some("yellow"));
        assert!(!page.assets[0].missing);
        assert_eq!(
            page.assets[0].canvas_rect,
            Some(catalog_store::CanvasRect::new(12.0, 24.0, 320.0, 180.0)?)
        );
        assert_eq!(recover_pending(&mut store, &MacosTrashFilesystem)?, 0);
        assert!(!undo(&mut store, &MacosTrashFilesystem)?);
        store.quick_check()?;
        directory.passed = true;
        println!("native SIGKILL stage {stage}: signal=9, recovered=true, repeated=false");
    }
    Ok(())
}

#[cfg(all(feature = "e2e", target_os = "macos"))]
struct OwnedCrashChild(std::process::Child);
#[cfg(all(feature = "e2e", target_os = "macos"))]
impl Drop for OwnedCrashChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[cfg(all(feature = "e2e", target_os = "macos"))]
struct OwnedCrashDirectory {
    root: Option<tempfile::TempDir>,
    passed: bool,
}
#[cfg(all(feature = "e2e", target_os = "macos"))]
impl OwnedCrashDirectory {
    fn path(&self) -> Result<&Path, &'static str> {
        self.root
            .as_ref()
            .map(tempfile::TempDir::path)
            .ok_or("owned crash root is unavailable")
    }
}
#[cfg(all(feature = "e2e", target_os = "macos"))]
impl Drop for OwnedCrashDirectory {
    fn drop(&mut self) {
        if !self.passed
            && let Some(root) = self.root.take()
        {
            let _preserved = root.keep();
        }
    }
}

#[test]
fn rejected_unexecuted_move_cancels_intent_and_allows_retry() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (mut fixture, mut store) = Fixture::new(directory.path())?;
    let bytes = std::fs::read(&fixture.source)?;
    fixture.filesystem.fail_before_move = true;
    assert!(fixture.trash(&mut store).is_err());
    assert_eq!(std::fs::read(&fixture.source)?, bytes);
    assert!(
        store.last_trash()?.is_none(),
        "a refused move must not leave a live intent when the original still matches"
    );
    fixture.filesystem.fail_before_move = false;
    fixture.trash(&mut store)?;
    assert!(undo(&mut store, &fixture.filesystem)?);
    assert_eq!(std::fs::read(&fixture.source)?, bytes);
    Ok(())
}

#[test]
fn replaced_trash_directory_cannot_redirect_undo_even_with_a_matching_hard_link()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (fixture, mut store) = Fixture::new(directory.path())?;
    let bytes = std::fs::read(&fixture.source)?;
    fixture.trash(&mut store)?;
    let parked = directory.path().join("parked-original-trash");
    std::fs::rename(&fixture.filesystem.directory, &parked)?;
    std::fs::create_dir(&fixture.filesystem.directory)?;
    let replacement = fixture.filesystem.directory.join("image.png");
    std::fs::hard_link(parked.join("image.png"), &replacement)?;
    assert!(
        undo(&mut store, &fixture.filesystem).is_err(),
        "Undo must require the recorded directory identity as well as the file fingerprint"
    );
    assert!(!fixture.source.exists());
    assert_eq!(std::fs::read(parked.join("image.png"))?, bytes);
    assert_eq!(
        store.last_trash()?.ok_or("missing operation")?.state,
        TrashState::Trashed
    );
    std::fs::remove_file(replacement)?;
    std::fs::remove_dir(&fixture.filesystem.directory)?;
    std::fs::rename(parked, &fixture.filesystem.directory)?;
    assert!(undo(&mut store, &fixture.filesystem)?);
    assert_eq!(std::fs::read(&fixture.source)?, bytes);
    Ok(())
}

#[test]
fn history_restores_selected_operation_and_preserves_a_later_receipt()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (fixture, mut store) = Fixture::new(directory.path())?;
    let expected = std::fs::read(&fixture.source)?;
    fixture.trash(&mut store)?;
    let first = store
        .last_trash()?
        .ok_or("missing first operation")?
        .evidence
        .operation_id;
    let folder = fixture.source.parent().ok_or("missing fixture folder")?;
    let second_source = folder.join("second.png");
    std::fs::write(&second_source, &expected)?;
    let report = library_scanner::scan_root(folder, library_scanner::ScanOptions::default())?;
    let summary = store.apply_scan_report(&report)?;
    let row = store
        .list_browse_assets(summary.root_id, 0, 10)?
        .assets
        .into_iter()
        .find(|row| row.file_name == "second.png")
        .ok_or("missing second location")?;
    move_to_trash(
        &mut store,
        &fixture.filesystem,
        &second_source,
        row.asset_id,
        row.location_key,
    )?;
    let second = store
        .last_trash()?
        .ok_or("missing second operation")?
        .evidence
        .operation_id;
    assert!(history_action(&mut store, &fixture.filesystem, first, "restore")?);
    assert_eq!(std::fs::read(&fixture.source)?, expected);
    assert!(!second_source.exists());
    assert_eq!(
        store
            .last_trash()?
            .ok_or("lost later receipt")?
            .evidence
            .operation_id,
        second
    );
    assert!(history_action(&mut store, &fixture.filesystem, first, "restore").is_err());
    assert!(!history_action(&mut store, &fixture.filesystem, first, "forget")?);
    assert_eq!(std::fs::read(&fixture.source)?, expected);
    assert!(history_action(
        &mut store,
        &fixture.filesystem,
        second,
        "restore"
    )?);
    assert_eq!(std::fs::read(&second_source)?, expected);
    Ok(())
}
#[test]
fn history_records_failure_without_losing_receipt_and_can_retry_after_reopen()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (fixture, mut store) = Fixture::new(directory.path())?;
    let expected = std::fs::read(&fixture.source)?;
    fixture.trash(&mut store)?;
    let operation = store
        .last_trash()?
        .ok_or("missing operation")?
        .evidence
        .operation_id;
    std::fs::write(&fixture.source, b"owned collision")?;
    assert!(history_action(&mut store, &fixture.filesystem, operation, "restore").is_err());
    assert_eq!(std::fs::read(&fixture.source)?, b"owned collision");
    drop(store);
    let mut store = CatalogStore::open(&fixture.config)?;
    let page = store.trash_history(None, 20)?;
    assert_eq!(
        page.entries[0].failure_code.as_deref(),
        Some("source-unavailable")
    );
    assert_eq!(page.entries[0].state, TrashState::Trashed);
    std::fs::remove_file(&fixture.source)?;
    assert!(history_action(
        &mut store,
        &fixture.filesystem,
        operation,
        "restore"
    )?);
    assert_eq!(std::fs::read(&fixture.source)?, expected);
    let page = store.trash_history(None, 20)?;
    assert_eq!(page.entries[0].failure_code, None);
    assert_eq!(page.entries[0].state, TrashState::Restored);
    Ok(())
}
