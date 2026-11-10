//! The preview's data locations differ from the V1's, and its log rotates and never carries a library path.

use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use catalog_store::CatalogStore;
use infinite_viewer_gpui::catalog;
use infinite_viewer_gpui::error::{ViewerError, causes};
use infinite_viewer_gpui::identity::{BUNDLE_ID, CATALOG_ENV, DATA_DIR_ENV, Paths, V1_BUNDLE_ID};
use infinite_viewer_gpui::logging::{KEPT_FILES, Redaction, RotatingLog, file_path, redact};

mod support;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn environment(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    let pairs: Vec<(String, OsString)> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
        .collect();
    move |name| {
        pairs
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.clone())
    }
}

#[test]
fn the_preview_has_its_own_data_directory_and_reads_the_v1_catalogue() -> TestResult {
    let home = if cfg!(windows) {
        r"C:\Users\test"
    } else {
        "/home/test"
    };
    let paths = Paths::resolve(environment(&[("HOME", home), ("APPDATA", home)]))?;
    assert!(paths.data.ends_with(BUNDLE_ID));
    assert!(paths.logs.starts_with(&paths.data));
    // The preview cache can be rebuilt: it lives in the platform's cache directory, outside the data directory.
    assert!(
        paths
            .previews
            .ends_with(PathBuf::from(BUNDLE_ID).join("previews"))
    );
    assert!(!paths.previews.starts_with(&paths.data));
    assert!(
        paths.catalog.ends_with(
            PathBuf::from(V1_BUNDLE_ID)
                .join("catalog")
                .join("infinite-viewer.sqlite3")
        )
    );
    assert!(
        !paths.catalog.starts_with(&paths.data),
        "the catalogue belongs to the V1"
    );
    assert_ne!(BUNDLE_ID, V1_BUNDLE_ID);
    Ok(())
}

#[test]
fn overrides_must_be_absolute() -> TestResult {
    let root = std::env::temp_dir();
    let data = root.join("preview-data");
    let catalog = root.join("fixture.sqlite3");
    let paths = Paths::resolve(environment(&[
        (DATA_DIR_ENV, &data.to_string_lossy()),
        (CATALOG_ENV, &catalog.to_string_lossy()),
    ]))?;
    assert_eq!(
        paths.previews,
        data.join("cache").join("previews"),
        "an override keeps the cache"
    );
    assert_eq!((paths.data, paths.catalog), (data, catalog));
    let relative = Paths::resolve(environment(&[
        (DATA_DIR_ENV, "relative"),
        (CATALOG_ENV, "x.sqlite3"),
    ]));
    assert!(matches!(relative, Err(ViewerError::NoDataDirectory)));
    Ok(())
}

#[test]
fn each_launch_starts_a_new_file_and_keeps_the_previous_ones() -> TestResult {
    let directory = tempfile::tempdir()?;
    for launch in 0..KEPT_FILES + 2 {
        let mut log = RotatingLog::open(directory.path(), 1 << 20, Vec::new())?;
        writeln!(log, "launch {launch}")?;
        log.flush()?;
    }
    for index in 0..KEPT_FILES {
        let expected = format!("launch {}\n", KEPT_FILES + 1 - index);
        assert_eq!(fs::read_to_string(file_path(directory.path(), index))?, expected);
    }
    assert!(!file_path(directory.path(), KEPT_FILES).exists());
    Ok(())
}

#[test]
fn a_full_file_rotates() -> TestResult {
    let directory = tempfile::tempdir()?;
    let mut log = RotatingLog::open(directory.path(), 64, Vec::new())?;
    // One `write` per event, as `tracing-subscriber` does.
    for line in 0..3 {
        log.write_all(format!("{line:-<39}\n").as_bytes())?;
    }
    log.flush()?;
    assert_eq!(
        fs::read_to_string(file_path(directory.path(), 0))?
            .lines()
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(file_path(directory.path(), 1))?
            .lines()
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(file_path(directory.path(), 2))?
            .lines()
            .count(),
        1
    );
    Ok(())
}

#[test]
fn the_home_directory_is_redacted() {
    let redactions = [Redaction {
        text: "/Users/alice".to_owned(),
        replacement: "~",
    }];
    assert_eq!(
        redact("cannot open /Users/alice/Pictures/x.jpg", &redactions),
        "cannot open ~/Pictures/x.jpg"
    );
    assert_eq!(redact("no path here", &redactions), "no path here");
}

/// Real catalogue failures, logged the way the shell logs them, leave no library or catalogue path in the file.
#[test]
fn catalogue_failures_log_no_path() -> TestResult {
    let library = tempfile::tempdir()?;
    let marker = "private-library-7f3a";
    let catalog_path = support::fixture_catalog(library.path(), marker);
    let garbage = library.path().join(marker).join("not-a-catalogue.sqlite3");
    fs::create_dir_all(garbage.parent().ok_or("garbage has a parent")?)?;
    fs::write(&garbage, b"definitely not SQLite")?;
    let failures = [
        catalog::read_summary(&library.path().join(marker).join("missing.sqlite3")),
        catalog::read_summary(&garbage),
        CatalogStore::open_read_only(&garbage)
            .map(|_| catalog::CatalogSummary::default())
            .map_err(ViewerError::from),
    ];

    let logs = tempfile::tempdir()?;
    let log = RotatingLog::open(logs.path(), 1 << 20, Vec::new())?;
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(log)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        for failure in &failures {
            let Err(error) = failure else {
                continue;
            };
            let causes = causes(error);
            tracing::warn!(%error, %causes, "catalogue unavailable");
        }
        if let Ok(summary) = catalog::read_summary(&catalog_path) {
            tracing::info!(
                photos = summary.photos,
                sources = summary.sources,
                "catalogue opened read-only"
            );
        }
    });
    assert!(failures.iter().all(Result::is_err));
    let written = fs::read_to_string(file_path(logs.path(), 0))?;
    assert_eq!(written.lines().count(), 4, "{written}");
    assert!(
        !written.contains(marker),
        "a library path reached the log:\n{written}"
    );
    assert!(!written.contains(&*library.path().to_string_lossy()));
    for failure in &failures {
        if let Err(error) = failure {
            assert!(!error.user_message().contains(marker));
        }
    }
    Ok(())
}
