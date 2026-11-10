//! The preview cache behind the image service (lot A2), with the real decode worker: a file seen once gives its
//! pixels back without the worker, the full image replaces the preview, and the cache never fails a decode.
//! Shared memory is POSIX only for now (`media-transport`), hence Unix only.
#![cfg(unix)]
#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use infinite_viewer_gpui::error::ViewerError;
use infinite_viewer_gpui::image_service::{ImageService, ImageState, PreviewOptions};
use infinite_viewer_gpui::shell::ShellOptions;
use media_transport::ClientOptions;
use ui_kit::AppContext as _;
use ui_kit::gpui;
use ui_kit::testing::{TestAppContext, TestWindowExt as _};

fn temporary() -> tempfile::TempDir {
    match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("tempdir: {error}"),
    }
}

/// A service on the real worker, with a cache under `root`.
fn caching(root: &Path) -> ImageService {
    support::service(&[]).with_previews(PreviewOptions::at(root.join("previews")))
}

/// A service whose worker cannot start: any pixel it gives comes from the cache.
fn without_worker(root: &Path, options: PreviewOptions) -> ImageService {
    let missing = root.join("no-worker-here");
    ImageService::new(move |_| Ok(ClientOptions::new(missing.clone()))).with_previews(options)
}

/// Decodes `path` and writes its preview, as the shell does. Answers how many previews were written.
fn open_and_store(service: &ImageService, path: &Path) -> usize {
    let ticket = service.begin();
    assert!(
        service.preview(ticket, path).is_none(),
        "the first opening misses the cache"
    );
    if let Err(error) = service.decode(ticket, path) {
        panic!("decode: {error}");
    }
    service.store_previews()
}

#[test]
fn a_second_opening_gives_pixels_from_the_cache_without_the_worker() {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    let first = caching(directory.path());
    assert_eq!(
        first.preview_bytes(),
        None,
        "the cache is not open before a request"
    );
    assert_eq!(open_and_store(&first, &path), 1);
    assert!(first.preview_bytes().is_some_and(|bytes| bytes > 0));
    assert_eq!(first.store_previews(), 0, "nothing is written twice");

    // Another launch of the app, whose worker never starts.
    let options = PreviewOptions::at(directory.path().join("previews"));
    let second = without_worker(directory.path(), options);
    let ticket = second.begin();
    let Some(info) = second.preview(ticket, &path) else {
        panic!("the preview is in the cache");
    };
    assert_eq!(info.file_name, support::AVIF_NAME);
    assert_eq!(
        (info.width, info.height),
        (256, 48),
        "it fits in 2048 px: nothing is reduced"
    );
    assert_eq!(info.encoding(), "AVIF 10 bits");
    assert_eq!(second.launches(), 0, "no worker was asked");
    assert!(second.shows_preview());
    let shown = second.current_image();
    assert_eq!(
        shown.map(|image| (image.width(), image.height())),
        Some((256, 48))
    );
    // The same pixels as the decode gave.
    assert_eq!(
        second.current_image().map(|image| image.pixels().to_vec()),
        first.current_image().map(|image| image.pixels().to_vec())
    );
}

#[test]
fn the_full_image_replaces_the_preview_and_a_late_preview_does_not_come_back() {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    let service = caching(directory.path());
    assert_eq!(open_and_store(&service, &path), 1);

    let ticket = service.begin();
    assert!(service.preview(ticket, &path).is_some());
    assert!(service.shows_preview());
    assert!(service.decode(ticket, &path).is_ok());
    assert!(
        !service.shows_preview(),
        "the full image took the preview's place"
    );
    assert_eq!(service.store_previews(), 0, "a hit writes nothing");
    // A lookup that ends after the decode changes nothing.
    assert!(service.preview(ticket, &path).is_none());
    assert!(!service.shows_preview());
    assert!(service.current_image().is_some());
}

#[test]
fn a_superseded_lookup_keeps_no_pixels() {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    let service = caching(directory.path());
    assert_eq!(open_and_store(&service, &path), 1);
    let old = service.begin();
    let _newer = service.begin();
    assert!(service.preview(old, &path).is_none());
    assert!(service.current_image().is_none());
}

/// The reduced preview promises what the full image holds: same working description (its HDR headroom), same
/// source encoding, and the gain map is still there.
#[test]
fn a_reduced_preview_keeps_the_headroom_and_the_gain_map_of_the_full_image() {
    let directory = temporary();
    let path = support::gain_map_fixture(directory.path());
    let options = PreviewOptions {
        max_edge: 64,
        ..PreviewOptions::at(directory.path().join("previews"))
    };
    let first = support::service(&[]).with_previews(options.clone());
    // Without a lookup first: the key is then computed when the preview is written.
    if let Err(error) = first.decode(first.begin(), &path) {
        panic!("decode: {error}");
    }
    assert_eq!(first.store_previews(), 1);
    let Some(full) = first.current_image() else {
        panic!("the full image is kept");
    };
    assert_eq!((full.width(), full.height()), (192, 256));
    assert!(full.gain_map().is_some(), "the fixture has a gain map");

    let second = without_worker(directory.path(), options);
    let Some(info) = second.preview(second.begin(), &path) else {
        panic!("the preview is in the cache");
    };
    assert_eq!((info.width, info.height), (48, 64));
    let Some(preview) = second.current_image() else {
        panic!("the preview is the current image");
    };
    assert_eq!(preview.working(), full.working());
    assert!(preview.working().hdr_headroom.is_some());
    assert_eq!(preview.source(), full.source());
    assert!(preview.gain_map().is_some());
}

#[test]
fn the_disk_budget_is_respected() {
    let directory = temporary();
    let path = support::gain_map_fixture(directory.path());
    let root = directory.path().join("previews");
    let large = PreviewOptions {
        max_edge: 128,
        ..PreviewOptions::at(&root)
    };
    let first = support::service(&[]).with_previews(large);
    assert_eq!(open_and_store(&first, &path), 1);
    let Some(first_bytes) = first.preview_bytes() else {
        panic!("the cache is open");
    };
    // Room for the first preview and a little more, but not for both.
    let budget = first_bytes + 64;
    let small = PreviewOptions {
        root,
        budget,
        max_edge: 64,
    };
    let second = support::service(&[]).with_previews(small.clone());
    assert_eq!(open_and_store(&second, &path), 1);
    let Some(used) = second.preview_bytes() else {
        panic!("the cache is open");
    };
    assert!(
        used > 0 && used <= budget,
        "{used} bytes for a budget of {budget}"
    );
    assert!(used < first_bytes, "the older preview was evicted");

    // A preview larger than the whole budget is not written at all.
    let tiny = PreviewOptions { budget: 16, ..small };
    let third = support::service(&[]).with_previews(tiny);
    let ticket = third.begin();
    let _ = third.preview(ticket, &path);
    assert!(third.decode(ticket, &path).is_ok());
    assert_eq!(third.store_previews(), 0);
    assert_eq!(third.preview_bytes(), Some(0));
}

#[test]
fn a_file_that_changed_while_it_was_decoded_is_not_cached() {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    let service = caching(directory.path());
    let ticket = service.begin();
    assert!(service.preview(ticket, &path).is_none());
    // The file is touched between the lookup and the end of the decode.
    let later = SystemTime::now() + Duration::from_mins(2);
    let touched = std::fs::File::options()
        .write(true)
        .open(&path)
        .and_then(|file| file.set_modified(later));
    if let Err(error) = touched {
        panic!("touch: {error}");
    }
    assert!(service.decode(ticket, &path).is_ok());
    assert_eq!(service.store_previews(), 0);
    assert_eq!(service.preview_bytes(), Some(0));
}

#[test]
fn a_cache_that_cannot_open_never_fails_a_decode() {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    // The cache root is a file: no directory can be made there.
    let blocked = directory.path().join("blocked");
    if let Err(error) = std::fs::write(&blocked, b"not a directory") {
        panic!("{error}");
    }
    let service = support::service(&[]).with_previews(PreviewOptions::at(blocked.join("previews")));
    let ticket = service.begin();
    assert!(service.preview(ticket, &path).is_none());
    assert!(service.decode(ticket, &path).is_ok());
    assert_eq!(service.store_previews(), 0);
    assert_eq!(service.preview_bytes(), None);
    assert!(service.current_image().is_some());
}

#[test]
fn a_file_that_cannot_be_read_leaves_the_error_to_the_worker() {
    let directory = temporary();
    let missing: PathBuf = directory.path().join("gone.avif");
    let service = caching(directory.path());
    let ticket = service.begin();
    assert!(service.preview(ticket, &missing).is_none());
    let result = service.decode(ticket, &missing);
    assert!(matches!(result, Err(ViewerError::Undecodable(_))), "{result:?}");
    assert_eq!(service.store_previews(), 0);
}

/// The shell end to end: the first opening writes the preview once the image is ready, and a later launch whose
/// worker cannot start still shows the cached preview's pixels beside the failure.
#[gpui::test]
fn the_shell_stores_the_preview_and_a_later_launch_shows_it(cx: &mut TestAppContext) {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    let service = caching(directory.path());
    let options = ShellOptions {
        images: Some(service.clone()),
        ..ShellOptions::default()
    };
    let (window, shell) = support::open_shell_with(cx, options);
    shell.update(cx, |shell, cx| shell.open_image(path.clone(), cx));
    support::draw(cx, window);
    shell.read_with(cx, |shell, _| {
        assert!(
            matches!(shell.image(), ImageState::Ready(_)),
            "{:?}",
            shell.image()
        );
    });
    assert!(!service.shows_preview());
    assert!(
        service.preview_bytes().is_some_and(|bytes| bytes > 0),
        "the shell wrote the preview after the decode"
    );

    let cached = without_worker(
        directory.path(),
        PreviewOptions::at(directory.path().join("previews")),
    );
    let options = ShellOptions {
        images: Some(cached.clone()),
        ..ShellOptions::default()
    };
    let (window, shell) = support::open_shell_with(cx, options);
    shell.update(cx, |shell, cx| shell.open_image(path, cx));
    support::draw(cx, window);
    let status = cx.update_window(window, |_, window, _| {
        window.find("status-image").label().map(ToOwned::to_owned)
    });
    let status = status.ok().flatten().unwrap_or_default();
    assert!(status.starts_with(support::AVIF_NAME), "{status}");
    shell.read_with(cx, |shell, _| {
        assert!(
            matches!(
                shell.image(),
                ImageState::Failed {
                    error: ViewerError::WorkerUnavailable(_),
                    ..
                }
            ),
            "{:?}",
            shell.image()
        );
    });
    // The failure is said, and the preview stays on screen rather than nothing.
    assert!(cached.shows_preview());
    assert_eq!(cached.launches(), 1);
}
