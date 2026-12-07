//! Typed errors at the boundaries between the chrome and the core.
//!
//! `Display` is the diagnostic form written to the log; [`ViewerError::user_message`] is the sentence shown in the
//! status bar. Neither contains a path: library, catalogue and image locations stay out of logs and messages.

use std::error::Error as StdError;

use catalog_store::CatalogError;
use media_transport::TransportError;
use thiserror::Error;
use viewer_session::EnumerateError;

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
    /// The decode worker could not be started, on the first request or on the relaunch after it died.
    #[error("the decode worker cannot start")]
    WorkerUnavailable(#[source] TransportError),
    /// The decode worker died during this request. The request is not retried, since the file may be what killed
    /// it; the next request relaunches the worker.
    #[error("the decode worker died during the decode")]
    WorkerDied(#[source] TransportError),
    /// The worker is running but could not decode the file.
    #[error("the file cannot be decoded")]
    Undecodable(#[source] TransportError),
    /// The worker did not answer before its lease expired.
    #[error("the decode took too long")]
    DecodeTimedOut(#[source] TransportError),
    /// The worker answered, but its image could not be received (a region check failed, or no slot came free).
    #[error("the decoded image cannot be received")]
    ImageTransport(#[source] TransportError),
    /// The request was given up because a later one replaced it. The shell keeps only the latest request's answer,
    /// so this one is never shown.
    #[error("the request was replaced by a later one")]
    Superseded,
    /// A folder was opened and none of its files is an image candidate.
    #[error("the opened folder holds no image candidate")]
    NoPhotoInFolder,
    /// A folder was opened and could not be listed.
    #[error("the opened folder cannot be listed")]
    FolderUnreadable(#[source] EnumerateError),
}

impl ViewerError {
    /// Classifies a failure of [`media_transport::DecodeClient::decode`]. `worker_alive` is the client's state
    /// after the failure: an error from a worker that died is reported as its death, whatever it was.
    #[must_use]
    pub fn from_decode(error: TransportError, worker_alive: bool) -> Self {
        match error {
            TransportError::Cancelled => Self::Superseded,
            TransportError::WorkerExited => Self::WorkerDied(error),
            _ if !worker_alive => Self::WorkerDied(error),
            TransportError::Decode(_) => Self::Undecodable(error),
            TransportError::LeaseExpired => Self::DecodeTimedOut(error),
            other => Self::ImageTransport(other),
        }
    }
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
            Self::WorkerUnavailable(_) => {
                "Le décodeur ne démarre pas. Le journal de diagnostic donne le détail."
            }
            Self::WorkerDied(_) => {
                "Le décodeur s’est arrêté sur ce fichier ; il redémarre à la prochaine ouverture."
            }
            Self::Undecodable(_) => {
                "Ce fichier ne peut pas être décodé. Le journal de diagnostic donne le détail."
            }
            Self::DecodeTimedOut(_) => "Le décodage a pris trop de temps et a été abandonné.",
            Self::ImageTransport(_) => {
                "L’image décodée n’a pas pu être reçue. Le journal de diagnostic donne le détail."
            }
            Self::Superseded => "Cette demande a été remplacée par une plus récente.",
            Self::NoPhotoInFolder => "Ce dossier ne contient aucune image.",
            Self::FolderUnreadable(_) => {
                "Ce dossier ne peut pas être lu. Le journal de diagnostic donne le détail."
            }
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
