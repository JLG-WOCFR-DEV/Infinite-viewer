//! Typed errors: catalogue failures map to their own variants, and every variant has a status-bar sentence.

use catalog_store::CatalogError;
use infinite_viewer_gpui::error::ViewerError;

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
    ]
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
