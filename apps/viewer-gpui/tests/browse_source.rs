//! Browsing a catalogue source (lot A6), without a window server and with the real decode worker: choosing a
//! source in the sidebar walks its photos, read from the catalogue without writing to it.
//! Shared memory is POSIX only for now (`media-transport`), hence Unix only.
#![cfg(unix)]
#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use infinite_viewer_gpui::catalog::{self, CatalogSummary, SourceSummary};
use infinite_viewer_gpui::error::ViewerError;
use infinite_viewer_gpui::identity::Paths;
use infinite_viewer_gpui::image_service::ImageState;
use infinite_viewer_gpui::keymap::{NextPhoto, PreviousPhoto};
use infinite_viewer_gpui::shell::{Shell, ShellOptions};
use ui_kit::AppContext as _;
use ui_kit::gpui::{self, ElementId};
use ui_kit::testing::{TestAppContext, TestWindowExt as _};
use ui_kit::{AnyWindowHandle, Entity};
use uuid::Uuid;

fn temporary() -> (tempfile::TempDir, PathBuf) {
    let directory = match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("tempdir: {error}"),
    };
    // The canonical path: macOS reaches its temporary directory through a link.
    let root = match directory.path().canonicalize() {
        Ok(root) => root,
        Err(error) => panic!("canonicalize: {error}"),
    };
    (directory, root)
}

fn names(photos: &[PathBuf]) -> Vec<String> {
    photos
        .iter()
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

/// The files beside the catalogue, which a reader must not add to.
fn beside(catalog: &Path) -> BTreeSet<String> {
    let Some(directory) = catalog.parent() else {
        panic!("the catalogue has a directory");
    };
    match std::fs::read_dir(directory) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(error) => panic!("read_dir: {error}"),
    }
}

/// A shell on the real worker whose catalogue is `catalog`, with the source `source` in the sidebar. The sidebar
/// is filled by hand: the catalogue lists there the sources it has scanned, and these fixtures were never scanned.
fn shell_with_catalogue(
    cx: &mut TestAppContext,
    root: &Path,
    catalog: &Path,
    source: (u128, &str),
) -> (AnyWindowHandle, Entity<Shell>) {
    let data = root.join("data");
    let options = ShellOptions {
        images: Some(support::service(&[])),
        paths: Some(Paths {
            logs: data.join("logs"),
            previews: data.join("cache").join("previews"),
            data,
            catalog: catalog.to_owned(),
        }),
        ..ShellOptions::default()
    };
    let (window, shell) = support::open_shell_with(cx, options);
    let summary = CatalogSummary {
        photos: 4,
        sources: 1,
        recent_sources: vec![SourceSummary {
            id: Uuid::from_u128(source.0),
            name: source.1.to_owned(),
            photos: 4,
        }],
    };
    shell.update(cx, |shell, cx| shell.set_catalog(Ok(summary), cx));
    support::draw(cx, window);
    (window, shell)
}

fn label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> Option<String> {
    support::draw(cx, window);
    support::draw(cx, window);
    cx.update_window(window, |_, window, _| {
        window
            .try_find(id)
            .and_then(|item| item.label().map(ToOwned::to_owned))
    })
    .ok()
    .flatten()
}

fn shown(cx: &TestAppContext, shell: &Entity<Shell>) -> String {
    shell.read_with(cx, |shell, _| match shell.image() {
        ImageState::Ready(info) | ImageState::Preview(info) => info.file_name.clone(),
        ImageState::Failed { file_name, .. } => format!("failed: {file_name}"),
        ImageState::Decoding { file_name } => format!("decoding: {file_name}"),
        ImageState::Idle => "idle".to_owned(),
    })
}

#[test]
fn a_source_lists_its_photos_in_the_grid_order_without_the_missing_ones() {
    let (_directory, root) = temporary();
    let catalog = support::photo_catalog(&root);
    let photos = match catalog::read_source_photos(&catalog, Uuid::from_u128(support::ALBUM_SOURCE)) {
        Ok(photos) => photos,
        Err(error) => panic!("read_source_photos: {error}"),
    };
    // The catalogue's browse order: by name, character by character, as the V1's grid shows a source. It is not
    // the natural order of a folder session, where `c 2` would come before `c 10`. The photo the catalogue knows
    // is missing is left out; the one the disk lost since is still listed, and says so when it is opened.
    assert_eq!(
        names(&photos),
        ["b.avif", "c 10.avif", "c 2.avif", "gone from disk.avif"]
    );
    assert!(
        photos.iter().all(|path| path.starts_with(&root)),
        "absolute paths of the source"
    );

    let unknown = catalog::read_source_photos(&catalog, Uuid::from_u128(999));
    assert!(
        matches!(unknown.as_deref(), Ok([])),
        "an unknown source has no photo: {unknown:?}"
    );
    let missing = catalog::read_source_photos(&root.join("nowhere.sqlite3"), Uuid::from_u128(1));
    assert!(matches!(missing, Err(ViewerError::CatalogMissing)), "{missing:?}");
}

/// Reading a source never writes: no file appears beside the catalogue that reading its summary had not already
/// left there.
#[test]
fn reading_a_source_adds_no_file_beside_the_catalogue() {
    let (_directory, root) = temporary();
    let catalog = support::photo_catalog(&root);
    assert!(catalog::read_summary(&catalog).is_ok());
    let before = beside(&catalog);
    for _ in 0..3 {
        assert!(catalog::read_source_photos(&catalog, Uuid::from_u128(support::ALBUM_SOURCE)).is_ok());
    }
    assert_eq!(beside(&catalog), before);
    // And the catalogue itself is byte for byte what it was.
    let bytes = std::fs::read(&catalog).unwrap_or_default();
    assert!(catalog::read_source_photos(&catalog, Uuid::from_u128(support::ALBUM_SOURCE)).is_ok());
    assert_eq!(std::fs::read(&catalog).unwrap_or_default(), bytes);
}

/// Choosing a source in the sidebar opens its first photo, and previous and next walk the source.
#[gpui::test]
fn choosing_a_source_walks_its_photos(cx: &mut TestAppContext) {
    let (_directory, root) = temporary();
    let catalog = support::photo_catalog(&root);
    let (window, shell) = shell_with_catalogue(cx, &root, &catalog, (support::ALBUM_SOURCE, "Album"));
    assert_eq!(label(cx, window, "status-position"), None);
    let _ = cx.update_window(window, |_, window, cx| {
        window
            .within("sources")
            .click(ElementId::NamedInteger("row".into(), 0), cx);
    });
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("1 / 4"));
    assert_eq!(shown(cx, &shell), "b.avif");

    cx.dispatch_action(window, NextPhoto);
    assert_eq!(shown(cx, &shell), "c 10.avif");
    cx.dispatch_action(window, NextPhoto);
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("3 / 4"));
    assert_eq!(shown(cx, &shell), "c 2.avif");
    // The file the disk has lost says so, and the source can still be walked from it.
    cx.dispatch_action(window, NextPhoto);
    assert_eq!(shown(cx, &shell), "failed: gone from disk.avif");
    assert!(label(cx, window, "viewport-error").is_some());
    cx.dispatch_action(window, NextPhoto);
    assert_eq!(
        label(cx, window, "status-position").as_deref(),
        Some("4 / 4"),
        "nothing after the last"
    );
    cx.dispatch_action(window, PreviousPhoto);
    assert_eq!(shown(cx, &shell), "c 2.avif");
    assert_eq!(label(cx, window, "viewport-error"), None);
}

/// A source without a photo says so, and opening a file afterwards goes back to that file's folder.
#[gpui::test]
fn an_empty_source_says_so_and_a_file_opened_after_it_has_its_own_folder(cx: &mut TestAppContext) {
    let (_directory, root) = temporary();
    let catalog = support::fixture_catalog(&root, "library");
    let (window, shell) = shell_with_catalogue(cx, &root, &catalog, (1, "Voyages"));
    let _ = cx.update_window(window, |_, window, cx| {
        window
            .within("sources")
            .click(ElementId::NamedInteger("row".into(), 0), cx);
    });
    assert_eq!(
        label(cx, window, "viewport-error").as_deref(),
        Some("Ce dossier ne contient aucune image.")
    );
    assert_eq!(label(cx, window, "status-position"), None);

    let album = root.join("album");
    if let Err(error) = std::fs::create_dir(&album) {
        panic!("{error}");
    }
    let photo = support::avif_fixture(&album);
    shell.update(cx, |shell, cx| shell.open_path(photo, cx));
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("1 / 1"));
    assert_eq!(label(cx, window, "viewport-error"), None);
}
