//! Blocking native filesystem execution and durable recovery; no `WebView` state.
use atlas_native_file_id::NativeFileIdKey;
#[cfg(not(unix))]
use atlas_native_file_id::{NativeFileIdProbe, probe_path};
use atlas_native_path_key::NativePathKey;
use atlas_rename_core::{NativeTimestamp, RenameFingerprint};
use catalog_store::{CatalogStore, CatalogStoreConfig, PreparedTrash, TrashOperation, TrashState};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub trait TrashFilesystem {
    fn directory(&self, source: &Path) -> Result<PathBuf, String>;
    fn move_file(&self, source: &Path) -> Result<PathBuf, String>;
    fn restore_file(&self, receipt: &Path, target: &Path) -> Result<(), String>;
    fn recovery_bookmark(&self, _: &Path) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    fn resolve_bookmark(&self, _: &[u8]) -> Result<PathBuf, String> {
        Err("persistent file references are unavailable for this adapter".to_owned())
    }
}

#[cfg(target_os = "macos")]
pub struct MacosTrashFilesystem;
#[cfg(target_os = "macos")]
impl TrashFilesystem for MacosTrashFilesystem {
    fn directory(&self, source: &Path) -> Result<PathBuf, String> {
        crate::macos_trash::trash_directory_for(source)
    }
    fn move_file(&self, source: &Path) -> Result<PathBuf, String> {
        crate::macos_trash::move_to_trash(source)
    }
    fn restore_file(&self, receipt: &Path, target: &Path) -> Result<(), String> {
        crate::macos_trash::restore(receipt, target)
    }
    fn recovery_bookmark(&self, source: &Path) -> Result<Option<Vec<u8>>, String> {
        crate::macos_trash::recovery_bookmark(source).map(Some)
    }
    fn resolve_bookmark(&self, bytes: &[u8]) -> Result<PathBuf, String> {
        crate::macos_trash::resolve_recovery_bookmark(bytes)
    }
}

fn now() -> Result<i64, String> {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "system clock unavailable")?
            .as_millis(),
    )
    .map_err(|_| "system clock out of range".to_owned())
}
fn identity(path: &Path) -> Result<NativeFileIdKey, String> {
    #[cfg(unix)]
    {
        use atlas_native_file_id::NativeFileIdParts;
        use std::os::unix::fs::MetadataExt;
        // Identity needs stat metadata, not permission to enumerate a protected directory.
        let metadata = std::fs::metadata(path).map_err(|_| "native file identity unavailable")?;
        NativeFileIdKey::from_parts(NativeFileIdParts::Unix {
            device: metadata.dev(),
            inode: metadata.ino(),
        })
        .map_err(|_| "native file identity invalid".to_owned())
    }
    #[cfg(not(unix))]
    {
        match probe_path(path).map_err(|_| "native file identity unavailable")? {
            NativeFileIdProbe::Supported(key) => Ok(key),
            NativeFileIdProbe::Unsupported(_) => {
                Err("durable trash requires native file identity".to_owned())
            }
        }
    }
}
fn fingerprint(path: &Path) -> Result<RenameFingerprint, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|_| "the journal file is unavailable")?;
    if !metadata.file_type().is_file() {
        return Err("the journal target is not a regular file".to_owned());
    }
    let modified = metadata.modified().map_err(|_| "file timestamp unavailable")?;
    let (seconds, nanos) = match modified.duration_since(UNIX_EPOCH) {
        Ok(value) => (
            i64::try_from(value.as_secs()).map_err(|_| "timestamp out of range")?,
            value.subsec_nanos(),
        ),
        Err(value) => {
            let duration = value.duration();
            let seconds = -i64::try_from(duration.as_secs()).map_err(|_| "timestamp out of range")?;
            if duration.subsec_nanos() == 0 {
                (seconds, 0)
            } else {
                (
                    seconds.checked_sub(1).ok_or("timestamp out of range")?,
                    1_000_000_000 - duration.subsec_nanos(),
                )
            }
        }
    };
    Ok(RenameFingerprint::new(
        identity(path)?,
        metadata.len(),
        NativeTimestamp::new(seconds, nanos).ok_or("invalid timestamp")?,
    ))
}
fn same_file(path: &Path, expected: &RenameFingerprint) -> bool {
    fingerprint(path).is_ok_and(|actual| actual == *expected)
}
fn check_directory(path: &Path, expected: &NativeFileIdKey) -> Result<(), String> {
    if !path.is_dir() || identity(path)? != *expected {
        return Err("the original directory is unavailable or replaced".to_owned());
    }
    Ok(())
}
fn error(value: impl std::fmt::Display) -> String {
    value.to_string()
}

/// Caller owns the scan/mutation permit for the entire blocking operation.
pub fn move_to_trash(
    store: &mut CatalogStore,
    filesystem: &impl TrashFilesystem,
    path: &Path,
    asset: Uuid,
    location: Uuid,
) -> Result<(), String> {
    let directory = filesystem.directory(path)?;
    let parent = path.parent().ok_or("source parent unavailable")?;
    let evidence = PreparedTrash {
        operation_id: Uuid::new_v4(),
        asset_id: asset,
        location_id: location,
        original_path: NativePathKey::from_absolute_path(path).map_err(error)?,
        parent_file_id: identity(parent)?,
        trash_directory: NativePathKey::from_absolute_path(&directory).map_err(error)?,
        trash_directory_file_id: identity(&directory)?,
        fingerprint: fingerprint(path)?,
        recovery_bookmark: filesystem.recovery_bookmark(path)?,
    };
    store.prepare_trash(&evidence, now()?).map_err(error)?;
    #[cfg(feature = "e2e")]
    e2e_checkpoint(1)?;
    let receipt = match filesystem.move_file(path) {
        Ok(receipt) => receipt,
        Err(cause) => {
            if same_file(path, &evidence.fingerprint)
                && check_directory(parent, &evidence.parent_file_id).is_ok()
            {
                store.cancel_trash(evidence.operation_id, now()?).map_err(error)?;
            }
            return Err(cause);
        }
    };
    check_directory(&directory, &evidence.trash_directory_file_id)?;
    if !same_file(&receipt, &evidence.fingerprint) {
        return Err("the system trash receipt no longer matches the selected file".to_owned());
    }
    #[cfg(feature = "e2e")]
    e2e_checkpoint(2)?;
    store
        .record_trash_receipt(
            evidence.operation_id,
            &NativePathKey::from_absolute_path(&receipt).map_err(error)?,
            now()?,
        )
        .map_err(error)?;
    #[cfg(feature = "e2e")]
    e2e_checkpoint(3)?;
    store.commit_trash(evidence.operation_id, now()?).map_err(error)
}

fn check_receipt_directory(item: &TrashOperation) -> Result<(), String> {
    check_directory(
        &item.evidence.trash_directory.to_path_buf().map_err(error)?,
        &item.evidence.trash_directory_file_id,
    )
}

fn find_receipt(item: &TrashOperation, filesystem: &impl TrashFilesystem) -> Result<PathBuf, String> {
    let directory = item.evidence.trash_directory.to_path_buf().map_err(error)?;
    check_directory(&directory, &item.evidence.trash_directory_file_id)?;
    if let Some(bookmark) = &item.evidence.recovery_bookmark {
        let receipt = filesystem.resolve_bookmark(bookmark)?;
        if receipt.parent() != Some(directory.as_path()) || !same_file(&receipt, &item.evidence.fingerprint) {
            return Err("the bookmarked trash receipt is unavailable or replaced".to_owned());
        }
        return Ok(receipt);
    }
    let mut matching = None;
    let entries =
        std::fs::read_dir(&directory).map_err(|_| "the system trash cannot be inspected for recovery")?;
    for (index, entry) in entries.enumerate() {
        if index >= 10_000 {
            return Err("trash recovery needs a smaller or accessible system trash".to_owned());
        }
        let path = entry
            .map_err(|_| "the system trash cannot be inspected for recovery")?
            .path();
        if same_file(&path, &item.evidence.fingerprint) {
            if matching.is_some() {
                return Err("the trash receipt identity is ambiguous".to_owned());
            }
            matching = Some(path);
        }
    }
    matching.ok_or_else(|| "the original trash receipt is unavailable".to_owned())
}

fn recover_one(
    store: &mut CatalogStore,
    filesystem: &impl TrashFilesystem,
    item: &TrashOperation,
) -> Result<(), String> {
    let id = item.evidence.operation_id;
    match item.state {
        TrashState::Prepared => {
            let original = item.evidence.original_path.to_path_buf().map_err(error)?;
            if same_file(&original, &item.evidence.fingerprint) {
                check_directory(
                    original.parent().ok_or("source parent unavailable")?,
                    &item.evidence.parent_file_id,
                )?;
                store.cancel_trash(id, now()?).map_err(error)?;
                return Ok(());
            }
            let receipt = find_receipt(item, filesystem)?;
            store
                .record_trash_receipt(
                    id,
                    &NativePathKey::from_absolute_path(&receipt).map_err(error)?,
                    now()?,
                )
                .map_err(error)?;
            store.commit_trash(id, now()?).map_err(error)
        }
        TrashState::Moved => {
            check_receipt_directory(item)?;
            let receipt = item
                .receipt_path
                .as_ref()
                .ok_or("missing trash receipt")?
                .to_path_buf()
                .map_err(error)?;
            if !same_file(&receipt, &item.evidence.fingerprint) {
                return Err("the trash receipt is unavailable or replaced".to_owned());
            }
            store.commit_trash(id, now()?).map_err(error)
        }
        TrashState::Restoring => {
            let target = item
                .restore_path
                .as_ref()
                .ok_or("missing restore target")?
                .to_path_buf()
                .map_err(error)?;
            check_directory(
                target.parent().ok_or("restore parent unavailable")?,
                &item.evidence.parent_file_id,
            )?;
            if !same_file(&target, &item.evidence.fingerprint) {
                if target
                    .try_exists()
                    .map_err(|_| "restore destination unavailable")?
                {
                    return Err("restore destination is already occupied".to_owned());
                }
                check_receipt_directory(item)?;
                let receipt = item
                    .receipt_path
                    .as_ref()
                    .ok_or("missing trash receipt")?
                    .to_path_buf()
                    .map_err(error)?;
                if !same_file(&receipt, &item.evidence.fingerprint) {
                    return Err("the original trash receipt is unavailable or replaced".to_owned());
                }
                filesystem.restore_file(&receipt, &target)?;
                if !same_file(&target, &item.evidence.fingerprint) {
                    return Err("the restored file identity changed".to_owned());
                }
            }
            store.commit_trash_restore(id, now()?).map_err(error)
        }
        _ => Ok(()),
    }
}

pub fn recover_pending(store: &mut CatalogStore, filesystem: &impl TrashFilesystem) -> Result<usize, String> {
    let mut failed = 0;
    for item in store.pending_trash().map_err(error)? {
        if recover_one(store, filesystem, &item).is_err() {
            let code = if item.state == TrashState::Restoring {
                "source-unavailable"
            } else {
                "receipt-unavailable"
            };
            store
                .set_trash_failure(item.evidence.operation_id, code, now()?)
                .map_err(error)?;
            failed += 1;
        }
    }
    Ok(failed)
}

pub fn undo(store: &mut CatalogStore, filesystem: &impl TrashFilesystem) -> Result<bool, String> {
    if let Some(item) = store.last_trash().map_err(error)?
        && matches!(item.state, TrashState::Prepared | TrashState::Moved)
    {
        recover_one(store, filesystem, &item)?;
    }
    let Some(item) = store.last_trash().map_err(error)? else {
        return Ok(false);
    };
    restore_item(store, filesystem, &item)
}

pub fn history_action(
    store: &mut CatalogStore,
    filesystem: &impl TrashFilesystem,
    id: Uuid,
    action: &str,
) -> Result<bool, String> {
    let item = store.read_trash(id).map_err(error)?;
    let result = match action {
        "recover"
            if matches!(
                item.state,
                TrashState::Prepared | TrashState::Moved | TrashState::Restoring
            ) =>
        {
            recover_one(store, filesystem, &item).map(|()| item.state == TrashState::Restoring)
        }
        "restore" if item.state == TrashState::Trashed => restore_item(store, filesystem, &item),
        "forget" => return store.forget_trash_history(id).map(|()| false).map_err(error),
        _ => return Err("the history action is no longer available; refresh the history".to_owned()),
    };
    if result.is_err() {
        let code = if matches!(item.state, TrashState::Trashed | TrashState::Restoring) {
            "source-unavailable"
        } else {
            "receipt-unavailable"
        };
        store.set_trash_failure(id, code, now()?).map_err(error)?;
    }
    result
}

fn restore_item(
    store: &mut CatalogStore,
    filesystem: &impl TrashFilesystem,
    item: &TrashOperation,
) -> Result<bool, String> {
    let id = item.evidence.operation_id;
    let target = if item.state == TrashState::Restoring {
        item.restore_path
            .as_ref()
            .ok_or("missing restore target")?
            .to_path_buf()
            .map_err(error)?
    } else {
        store
            .resolve_native_location(item.evidence.asset_id, item.evidence.location_id)
            .map_err(error)?
            .path
    };
    check_directory(
        target.parent().ok_or("restore parent unavailable")?,
        &item.evidence.parent_file_id,
    )?;
    let receipt = item
        .receipt_path
        .as_ref()
        .ok_or("missing trash receipt")?
        .to_path_buf()
        .map_err(error)?;
    if item.state == TrashState::Restoring && same_file(&target, &item.evidence.fingerprint) {
        store.commit_trash_restore(id, now()?).map_err(error)?;
        return Ok(true);
    }
    if target
        .try_exists()
        .map_err(|_| "restore destination unavailable")?
    {
        return Err("restore destination is already occupied".to_owned());
    }
    check_receipt_directory(item)?;
    if !same_file(&receipt, &item.evidence.fingerprint) {
        return Err("the original trash receipt is unavailable or replaced".to_owned());
    }
    store
        .begin_trash_restore(
            id,
            &NativePathKey::from_absolute_path(&target).map_err(error)?,
            now()?,
        )
        .map_err(error)?;
    #[cfg(feature = "e2e")]
    e2e_checkpoint(4)?;
    filesystem.restore_file(&receipt, &target)?;
    if !same_file(&target, &item.evidence.fingerprint) {
        return Err("the restored file identity changed".to_owned());
    }
    #[cfg(feature = "e2e")]
    e2e_checkpoint(5)?;
    store.commit_trash_restore(id, now()?).map_err(error)?;
    Ok(true)
}

#[cfg(feature = "e2e")]
static E2E_INTERRUPT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
#[cfg(feature = "e2e")]
static E2E_REACHED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
#[cfg(feature = "e2e")]
static E2E_HOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "e2e")]
pub fn arm_e2e_interrupt(stage: u8, hold: bool) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    if !(1..=5).contains(&stage) {
        return Err("invalid trash interruption stage".to_owned());
    }
    E2E_REACHED.store(0, Ordering::SeqCst);
    E2E_HOLD.store(hold, Ordering::SeqCst);
    E2E_INTERRUPT.store(stage, Ordering::SeqCst);
    Ok(())
}

#[cfg(feature = "e2e")]
pub fn e2e_reached() -> u8 {
    E2E_REACHED.load(std::sync::atomic::Ordering::SeqCst)
}

#[cfg(all(feature = "e2e", target_os = "macos"))]
pub fn e2e_recovery_probe(store: &mut CatalogStore) -> Result<(), String> {
    let item = store.last_trash().map_err(error)?.ok_or("missing trash intent")?;
    recover_one(store, &MacosTrashFilesystem, &item)
}

#[cfg(feature = "e2e")]
fn e2e_checkpoint(stage: u8) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    E2E_REACHED.store(stage, Ordering::SeqCst);
    if E2E_INTERRUPT
        .compare_exchange(stage, 0, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        E2E_REACHED.store(stage, Ordering::SeqCst);
        if E2E_HOLD.swap(false, Ordering::SeqCst) {
            // The isolated native E2E process is killed externally at this exact boundary.
            loop {
                std::thread::park();
            }
        }
        return Err("owned E2E trash interruption reached".to_owned());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn recover_startup(database: &Path) -> Result<usize, String> {
    let mut store =
        CatalogStore::open(&CatalogStoreConfig::local_default(database.to_path_buf())).map_err(error)?;
    recover_pending(&mut store, &MacosTrashFilesystem)
}

#[cfg(test)]
#[path = "trash-journal-host-tests.rs"]
mod tests;
