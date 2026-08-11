use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::path::Path;

use atlas_rename_runtime::{RenameStartupRecoveryReport, SystemJournalClock, recover_all_forward_renames};
use catalog_store::{CatalogStore, CatalogStoreConfig};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartupRenameRecoveryError {
    CatalogUnavailable,
    RecoveryFailed,
}

impl Display for StartupRenameRecoveryError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CatalogUnavailable => "rename recovery catalogue is unavailable",
            Self::RecoveryFailed => "rename startup recovery failed",
        })
    }
}

impl Error for StartupRenameRecoveryError {}

pub fn recover_startup_renames(
    database_path: &Path,
) -> Result<RenameStartupRecoveryReport, StartupRenameRecoveryError> {
    let mut catalog = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.to_path_buf()))
        .map_err(|_| StartupRenameRecoveryError::CatalogUnavailable)?;
    recover_all_forward_renames(&mut catalog, &mut SystemJournalClock)
        .map_err(|_| StartupRenameRecoveryError::RecoveryFailed)
}

#[cfg(test)]
mod tests {
    use atlas_rename_runtime::RenameStartupRecoveryReport;

    use super::recover_startup_renames;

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
