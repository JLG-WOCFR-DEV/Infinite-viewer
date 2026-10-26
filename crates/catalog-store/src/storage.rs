//! Conversions between Rust values and their `SQLite` storage.

use std::path::Path;

use atlas_rename_core::NativeTimestamp;
use uuid::Uuid;

use crate::CatalogError;

pub fn strict_hash(bytes: Vec<u8>) -> Result<[u8; 32], CatalogError> {
    bytes.try_into().map_err(|_| CatalogError::MalformedRenameJournal)
}

pub fn strict_u64(value: i64) -> Result<u64, CatalogError> {
    u64::try_from(value).map_err(|_| CatalogError::MalformedRenameJournal)
}

pub fn strict_usize(value: i64) -> Result<usize, CatalogError> {
    usize::try_from(value).map_err(|_| CatalogError::MalformedRenameJournal)
}

pub fn strict_native_timestamp(seconds: i64, nanoseconds: i64) -> Result<NativeTimestamp, CatalogError> {
    let nanoseconds = u32::try_from(nanoseconds).map_err(|_| CatalogError::MalformedRenameJournal)?;
    NativeTimestamp::new(seconds, nanoseconds).ok_or(CatalogError::MalformedRenameJournal)
}

pub fn timestamp_to_milliseconds(timestamp: NativeTimestamp) -> Result<i64, CatalogError> {
    timestamp
        .seconds()
        .checked_mul(1_000)
        .and_then(|milliseconds| milliseconds.checked_add(i64::from(timestamp.nanoseconds() / 1_000_000)))
        .ok_or(CatalogError::IntegerOverflow {
            field: "rename source modified timestamp",
        })
}

pub fn sqlite_integer(value: u64, field: &'static str) -> Result<i64, CatalogError> {
    i64::try_from(value).map_err(|_| CatalogError::IntegerOverflow { field })
}

pub fn sqlite_usize(value: usize, field: &'static str) -> Result<i64, CatalogError> {
    i64::try_from(value).map_err(|_| CatalogError::IntegerOverflow { field })
}

pub fn bool_as_integer(value: bool) -> i64 {
    i64::from(value)
}

pub const fn database_boolean(value: i64, asset_id: Uuid) -> Result<bool, CatalogError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(CatalogError::MalformedGeometry(asset_id)),
    }
}

pub fn path_to_database_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn native_root_storage_key(root_id: Uuid) -> String {
    format!("native-root:{root_id}")
}
