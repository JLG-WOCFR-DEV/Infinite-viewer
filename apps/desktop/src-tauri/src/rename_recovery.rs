use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::path::Path;

use atlas_rename_runtime::{
    RenameExecutionError, RenameStartupRecoveryReport, SystemJournalClock, recover_all_forward_renames,
};
use catalog_store::{CatalogError, CatalogStore, CatalogStoreConfig};

// Only finite categories cross this boundary. In particular, SQLite messages, native paths,
// identifiers and the original source chain must not survive into startup or E2E diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatalogRecoveryCategory {
    Io,
    SqliteBusy,
    SqliteLocked,
    SqliteConstraint,
    SqliteCorrupt,
    SqliteNotDatabase,
    SqliteIo,
    SqliteOther,
    UnsupportedSchemaVersion,
    IntegrityCheckFailed,
    ForeignKeyCheckFailed,
    InvalidJournal,
    MalformedJournal,
    CheckpointConflict,
    SourceChanged,
    TargetOutsideRoot,
    TargetConflict,
    Other,
}

impl CatalogRecoveryCategory {
    fn from_error(error: &CatalogError) -> Self {
        match error {
            CatalogError::Io(_) => Self::Io,
            CatalogError::Sqlite(error) => match error.sqlite_error_code() {
                Some(rusqlite::ErrorCode::DatabaseBusy) => Self::SqliteBusy,
                Some(rusqlite::ErrorCode::DatabaseLocked) => Self::SqliteLocked,
                Some(rusqlite::ErrorCode::ConstraintViolation) => Self::SqliteConstraint,
                Some(rusqlite::ErrorCode::DatabaseCorrupt) => Self::SqliteCorrupt,
                Some(rusqlite::ErrorCode::NotADatabase) => Self::SqliteNotDatabase,
                Some(rusqlite::ErrorCode::SystemIoFailure) => Self::SqliteIo,
                _ => Self::SqliteOther,
            },
            CatalogError::UnsupportedSchemaVersion { .. } => Self::UnsupportedSchemaVersion,
            CatalogError::IntegrityCheckFailed(_) => Self::IntegrityCheckFailed,
            CatalogError::ForeignKeyCheckFailed(_) => Self::ForeignKeyCheckFailed,
            CatalogError::RenameJournal(_) => Self::InvalidJournal,
            CatalogError::MalformedRenameJournal => Self::MalformedJournal,
            CatalogError::RenameCheckpointConflict { .. } => Self::CheckpointConflict,
            CatalogError::RenameSourceChanged { .. } => Self::SourceChanged,
            CatalogError::RenameTargetOutsideRoot { .. } => Self::TargetOutsideRoot,
            CatalogError::RenameTargetCatalogConflict => Self::TargetConflict,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenameRecoveryCategory {
    ClockUnavailable,
    InvalidSelectionIdentity,
    SourceChanged,
    SourceIdentityUnavailable,
    PreviewTemplate,
    PreviewPlan,
    PreviewPreflight,
    PreviewPath,
    PreviewIo,
    PreviewDirectoryTooLarge,
    OperationNotFound,
    InvalidUndoOperationIdentity,
    InvalidUndoEvidence,
    UndoPlan,
    UndoPreflight,
    RecoveryConflict,
    ExecutionPreviewStale,
    RollbackRequiresUndo,
    RollbackConflict,
    Inspect,
    Catalog(CatalogRecoveryCategory),
    Stage,
    Publish,
    RollbackRestage,
    RollbackRestore,
}

impl RenameRecoveryCategory {
    fn from_error(error: &RenameExecutionError) -> Self {
        match error {
            RenameExecutionError::ClockUnavailable => Self::ClockUnavailable,
            RenameExecutionError::InvalidSelectionIdentity => Self::InvalidSelectionIdentity,
            RenameExecutionError::SourceChanged => Self::SourceChanged,
            RenameExecutionError::SourceIdentityUnavailable => Self::SourceIdentityUnavailable,
            RenameExecutionError::PreviewTemplate(_) => Self::PreviewTemplate,
            RenameExecutionError::PreviewPlan(_) => Self::PreviewPlan,
            RenameExecutionError::PreviewPreflight(_) => Self::PreviewPreflight,
            RenameExecutionError::PreviewPath(_) => Self::PreviewPath,
            RenameExecutionError::PreviewIo(_) => Self::PreviewIo,
            RenameExecutionError::PreviewDirectoryTooLarge => Self::PreviewDirectoryTooLarge,
            RenameExecutionError::OperationNotFound => Self::OperationNotFound,
            RenameExecutionError::InvalidUndoOperationIdentity => Self::InvalidUndoOperationIdentity,
            RenameExecutionError::InvalidUndoEvidence => Self::InvalidUndoEvidence,
            RenameExecutionError::UndoPlan(_) => Self::UndoPlan,
            RenameExecutionError::UndoPreflight(_) => Self::UndoPreflight,
            RenameExecutionError::RecoveryConflict => Self::RecoveryConflict,
            RenameExecutionError::ExecutionPreviewStale => Self::ExecutionPreviewStale,
            RenameExecutionError::RollbackRequiresUndo => Self::RollbackRequiresUndo,
            RenameExecutionError::RollbackConflict => Self::RollbackConflict,
            RenameExecutionError::Inspect { .. } => Self::Inspect,
            RenameExecutionError::Catalog(error) => Self::Catalog(CatalogRecoveryCategory::from_error(error)),
            RenameExecutionError::Stage { .. } => Self::Stage,
            RenameExecutionError::Publish { .. } => Self::Publish,
            RenameExecutionError::RollbackRestage { .. } => Self::RollbackRestage,
            RenameExecutionError::RollbackRestore { .. } => Self::RollbackRestore,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartupRenameRecoveryError {
    CatalogUnavailable(CatalogRecoveryCategory),
    RecoveryFailed(RenameRecoveryCategory),
}

impl StartupRenameRecoveryError {
    // Used by local backend logs and the feature-gated E2E command, never by product UI.
    pub fn diagnostic_message(self) -> String {
        format!("{self} [category={self:?}]")
    }
}

impl From<CatalogError> for StartupRenameRecoveryError {
    fn from(error: CatalogError) -> Self {
        Self::CatalogUnavailable(CatalogRecoveryCategory::from_error(&error))
    }
}

impl From<RenameExecutionError> for StartupRenameRecoveryError {
    fn from(error: RenameExecutionError) -> Self {
        Self::RecoveryFailed(RenameRecoveryCategory::from_error(&error))
    }
}

impl Display for StartupRenameRecoveryError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CatalogUnavailable(_) => "rename recovery catalogue is unavailable",
            Self::RecoveryFailed(_) => "rename startup recovery failed",
        })
    }
}

impl Error for StartupRenameRecoveryError {}

pub fn recover_startup_renames(
    database_path: &Path,
) -> Result<RenameStartupRecoveryReport, StartupRenameRecoveryError> {
    CatalogStore::open(&CatalogStoreConfig::local_default(database_path.to_path_buf()))
        .map_err(StartupRenameRecoveryError::from)
        .and_then(|mut catalog| {
            recover_all_forward_renames(&mut catalog, &mut SystemJournalClock)
                .map_err(StartupRenameRecoveryError::from)
        })
        .inspect_err(|error| eprintln!("{}", error.diagnostic_message()))
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use atlas_rename_runtime::{RenameExecutionError, RenameStartupRecoveryReport};
    use catalog_store::CatalogError;

    use super::{
        CatalogRecoveryCategory, RenameRecoveryCategory, StartupRenameRecoveryError, recover_startup_renames,
    };

    #[test]
    fn startup_recovery_diagnostics_discard_private_source_details() {
        let sentinel = "private-path-sql-and-catalogue-value-sentinel";
        let errors = [
            CatalogError::Io(std::io::Error::other(sentinel)),
            CatalogError::Sqlite(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some(sentinel.to_owned()),
            )),
            CatalogError::IntegrityCheckFailed(sentinel.to_owned()),
            CatalogError::ForeignKeyCheckFailed(sentinel.to_owned()),
            CatalogError::IntegerOverflow { field: sentinel },
        ];
        for error in errors {
            assert!(format!("{error:?}").contains(sentinel));
            let redacted = StartupRenameRecoveryError::from(RenameExecutionError::Catalog(error));
            assert_eq!(redacted.to_string(), "rename startup recovery failed");
            assert!(!redacted.diagnostic_message().contains(sentinel));
            assert!(redacted.source().is_none());
        }
        let redacted = StartupRenameRecoveryError::from(RenameExecutionError::PreviewIo(
            std::io::Error::other(sentinel),
        ));
        assert_eq!(
            redacted.diagnostic_message(),
            "rename startup recovery failed [category=RecoveryFailed(PreviewIo)]"
        );
        assert!(redacted.source().is_none());
    }

    #[test]
    fn startup_recovery_distinguishes_sqlite_lock_categories_without_extended_messages() {
        for (code, expected) in [
            (
                rusqlite::ffi::SQLITE_BUSY_RECOVERY,
                CatalogRecoveryCategory::SqliteBusy,
            ),
            (
                rusqlite::ffi::SQLITE_LOCKED_SHAREDCACHE,
                CatalogRecoveryCategory::SqliteLocked,
            ),
            (
                rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE,
                CatalogRecoveryCategory::SqliteConstraint,
            ),
            (
                rusqlite::ffi::SQLITE_CORRUPT,
                CatalogRecoveryCategory::SqliteCorrupt,
            ),
            (
                rusqlite::ffi::SQLITE_IOERR_READ,
                CatalogRecoveryCategory::SqliteIo,
            ),
        ] {
            let error = CatalogError::Sqlite(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(code),
                Some("private-sqlite-detail-sentinel".to_owned()),
            ));
            let redacted = StartupRenameRecoveryError::from(RenameExecutionError::Catalog(error));
            assert_eq!(
                redacted,
                StartupRenameRecoveryError::RecoveryFailed(RenameRecoveryCategory::Catalog(expected))
            );
            assert!(!redacted.diagnostic_message().contains("sentinel"));
        }
    }

    #[test]
    fn startup_recovery_preserves_clock_and_checkpoint_categories_without_identifiers() {
        let operation_id = uuid::Uuid::new_v4();
        let checkpoint = StartupRenameRecoveryError::from(RenameExecutionError::Catalog(
            CatalogError::RenameCheckpointConflict { operation_id },
        ));
        assert_eq!(
            checkpoint.diagnostic_message(),
            "rename startup recovery failed [category=RecoveryFailed(Catalog(CheckpointConflict))]"
        );
        assert!(
            !checkpoint
                .diagnostic_message()
                .contains(&operation_id.to_string())
        );
        let clock = StartupRenameRecoveryError::from(RenameExecutionError::ClockUnavailable);
        assert_eq!(
            clock.diagnostic_message(),
            "rename startup recovery failed [category=RecoveryFailed(ClockUnavailable)]"
        );
        assert_ne!(clock, checkpoint);
    }

    #[test]
    fn startup_recovery_retains_catalogue_open_failure_without_private_data() -> Result<(), Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let database_path = directory.path().join("private-library-sentinel.sqlite3");
        let original = b"private-catalogue-sentinel: this is not a SQLite database";
        std::fs::write(&database_path, original)?;

        let error = recover_startup_renames(&database_path)
            .err()
            .ok_or("invalid database was accepted")?;
        assert_eq!(error.to_string(), "rename recovery catalogue is unavailable");
        assert_eq!(format!("{error:?}"), "CatalogUnavailable(SqliteNotDatabase)");
        assert!(error.source().is_none());
        assert_eq!(std::fs::read(database_path)?, original);
        Ok(())
    }

    #[test]
    fn startup_recovery_retains_journal_read_failure_without_sql() -> Result<(), Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let database_path = directory.path().join("private-library-sentinel.sqlite3");
        recover_startup_renames(&database_path)?;
        let connection = rusqlite::Connection::open(&database_path)?;
        connection.execute_batch("DROP TABLE rename_operations")?;
        drop(connection);

        let error = recover_startup_renames(&database_path)
            .err()
            .ok_or("missing journal was accepted")?;
        assert_eq!(error.to_string(), "rename startup recovery failed");
        assert_eq!(format!("{error:?}"), "RecoveryFailed(Catalog(SqliteOther))");
        assert!(error.source().is_none());
        Ok(())
    }

    #[test]
    fn startup_recovery_initializes_an_empty_catalogue_idempotently() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let database_path = directory.path().join("catalog.sqlite3");

        assert_eq!(
            recover_startup_renames(&database_path)?,
            RenameStartupRecoveryReport::default()
        );
        assert_eq!(
            recover_startup_renames(&database_path)?,
            RenameStartupRecoveryReport::default()
        );
        Ok(())
    }
}
