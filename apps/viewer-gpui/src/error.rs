//! Typed errors at the boundaries between the chrome and the core.
//!
//! `Display` is the diagnostic form written to the log; [`ViewerError::user_message`] is the sentence shown in the
//! status bar. Neither contains a path: library and catalogue locations stay out of logs and messages.

use std::error::Error as StdError;

use catalog_store::CatalogError;
use thiserror::Error;

/// A failure the preview reports to the person using it.
#[derive(Debug, Error)]
pub enum ViewerError {
    #[error("no data directory: neither an override nor the platform data root is set")]
    NoDataDirectory,
    #[error("cannot prepare the log directory")]
    LogDirectory(#[source] std::io::Error),
    #[error("no catalogue at the expected location")]
    CatalogMissing,
    #[error("catalogue schema {found} predates this build's schema {expected}")]
    CatalogOutdated { found: i64, expected: i64 },
    #[error("catalogue schema {found} is newer than this build's schema {supported}")]
    CatalogNewer { found: i64, supported: i64 },
    #[error("catalogue cannot be read")]
    CatalogUnreadable(#[source] CatalogError),
    #[error("the chrome cannot start")]
    Chrome(#[source] Box<dyn StdError + Send + Sync>),
}

impl From<CatalogError> for ViewerError {
    fn from(error: CatalogError) -> Self {
        match error {
            CatalogError::ReadOnlyCatalogNotCurrent { found, expected } => {
                Self::CatalogOutdated { found, expected }
            }
            CatalogError::UnsupportedSchemaVersion { found, supported } => {
                Self::CatalogNewer { found, supported }
            }
            other => Self::CatalogUnreadable(other),
        }
    }
}

impl ViewerError {
    /// The sentence shown in the status bar: what happened and what to do, in the UI language.
    #[must_use]
    pub const fn user_message(&self) -> &'static str {
        match self {
            Self::NoDataDirectory => {
                "Le dossier de données est introuvable : le catalogue et le journal sont indisponibles."
            }
            Self::LogDirectory(_) => {
                "Le journal de diagnostic ne peut pas être écrit ; l’application fonctionne sans."
            }
            Self::CatalogMissing => {
                "Aucun catalogue Infinite Viewer : ouvrez une fois la version 1 pour en créer un."
            }
            Self::CatalogOutdated { .. } => {
                "Le catalogue doit d’abord être mis à jour : ouvrez une fois la version 1."
            }
            Self::CatalogNewer { .. } => {
                "Le catalogue est plus récent que cette préversion : mettez-la à jour."
            }
            Self::CatalogUnreadable(_) => {
                "Le catalogue ne peut pas être lu. Le journal de diagnostic donne le détail."
            }
            Self::Chrome(_) => "L’interface n’a pas pu démarrer. Le journal de diagnostic donne le détail.",
        }
    }
}

/// `error`'s sources, outermost first, for the log: `cause; deeper cause`.
#[must_use]
pub fn causes(error: &dyn StdError) -> String {
    let mut causes = Vec::new();
    let mut source = error.source();
    while let Some(cause) = source {
        causes.push(cause.to_string());
        source = cause.source();
    }
    causes.join("; ")
}
