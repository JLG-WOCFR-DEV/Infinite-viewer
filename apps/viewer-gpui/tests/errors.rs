//! Typed errors: catalogue failures map to their own variants, and every variant has a status-bar sentence.

use catalog_store::CatalogError;
use infinite_viewer_gpui::error::ViewerError;
use media_transport::TransportError;

fn every_variant() -> Vec<ViewerError> {
    vec![
        ViewerError::NoDataDirectory,
        ViewerError::LogDirectory(std::io::Error::other("denied")),
        ViewerError::CatalogMissing,
        ViewerError::CatalogOutdated {
            found: 27,
            expected: 28,
        },
        ViewerError::CatalogNewer {
            found: 29,
            supported: 28,
        },
        ViewerError::CatalogUnreadable(CatalogError::Fts5Disabled),
        ViewerError::Chrome("theme".into()),
        ViewerError::WorkerUnavailable(TransportError::Spawn(std::io::Error::other("denied"))),
        ViewerError::WorkerDied(TransportError::WorkerExited),
        ViewerError::Undecodable(TransportError::Decode("bad header".to_owned())),
        ViewerError::DecodeTimedOut(TransportError::LeaseExpired),
        ViewerError::ImageTransport(TransportError::Corrupted),
        ViewerError::Superseded,
        ViewerError::NoPhotoInFolder,
        ViewerError::FolderUnreadable(viewer_session::EnumerateError::NotAFile),
    ]
}

#[test]
fn decode_failures_are_classified() {
    let died = ViewerError::from_decode(TransportError::WorkerExited, false);
    assert!(matches!(died, ViewerError::WorkerDied(_)));
    // Whatever the error, a worker that is gone afterwards died during the decode.
    let gone = ViewerError::from_decode(TransportError::Corrupted, false);
    assert!(matches!(gone, ViewerError::WorkerDied(_)));
    let undecodable = ViewerError::from_decode(TransportError::Decode("bad".to_owned()), true);
    assert!(matches!(undecodable, ViewerError::Undecodable(_)));
    let late = ViewerError::from_decode(TransportError::LeaseExpired, true);
    assert!(matches!(late, ViewerError::DecodeTimedOut(_)));
    let transport = ViewerError::from_decode(TransportError::Corrupted, true);
    assert!(matches!(transport, ViewerError::ImageTransport(_)));
    // A decode that was given up says so, whatever became of the worker meanwhile.
    for worker_alive in [true, false] {
        let given_up = ViewerError::from_decode(TransportError::Cancelled, worker_alive);
        assert!(matches!(given_up, ViewerError::Superseded));
    }
}

#[test]
fn catalogue_schema_errors_get_their_own_variants() {
    let outdated = ViewerError::from(CatalogError::ReadOnlyCatalogNotCurrent {
        found: 27,
        expected: 28,
    });
    assert!(matches!(
        outdated,
        ViewerError::CatalogOutdated {
            found: 27,
            expected: 28
        }
    ));
    let newer = ViewerError::from(CatalogError::UnsupportedSchemaVersion {
        found: 29,
        supported: 28,
    });
    assert!(matches!(
        newer,
        ViewerError::CatalogNewer {
            found: 29,
            supported: 28
        }
    ));
    let other = ViewerError::from(CatalogError::Fts5Disabled);
    assert!(matches!(other, ViewerError::CatalogUnreadable(_)));
}

#[test]
fn every_error_has_a_sentence_without_a_path() {
    for error in every_variant() {
        let message = error.user_message();
        assert!(message.ends_with('.'), "{message}");
        assert!(!message.contains('/') && !message.contains('\\'), "{message}");
        assert!(!error.to_string().contains('/'), "{error}");
    }
}
