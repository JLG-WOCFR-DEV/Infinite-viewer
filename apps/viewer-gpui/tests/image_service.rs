//! The image service with the real decode worker (lot A1): a fixture crosses the process boundary, a worker killed
//! mid-decode gives a typed error and is relaunched for the next request, and the shell's status bar follows it.
//! Shared memory is POSIX only for now (`media-transport`), hence Unix only.
#![cfg(unix)]
#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use std::path::PathBuf;

use infinite_viewer_gpui::error::ViewerError;
use infinite_viewer_gpui::image_service::{ImageInfo, ImageService, ImageState};
use infinite_viewer_gpui::shell::ShellOptions;
use media_transport::{ClientOptions, SLOTS, region_exists};
use ui_kit::AppContext as _;
use ui_kit::gpui;
use ui_kit::testing::{TestAppContext, TestWindowExt as _};

fn temporary() -> tempfile::TempDir {
    match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("tempdir: {error}"),
    }
}

fn expected_avif() -> ImageInfo {
    ImageInfo {
        file_name: support::AVIF_NAME.to_owned(),
        width: 256,
        height: 48,
        codec: "avif".to_owned(),
        bits_per_sample: 10,
        float_samples: false,
    }
}

fn assert_no_region(session: u64) {
    for slot in 0..SLOTS {
        assert!(!region_exists(session, slot), "slot {slot} leaked");
    }
}

#[test]
fn the_real_worker_decodes_a_fixture_on_the_first_request() {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    let service = support::service(&[]);
    assert_eq!(service.launches(), 0, "nothing starts before the first request");
    assert!(service.current_image().is_none());
    let ticket = service.begin();
    let info = match service.decode(ticket, &path) {
        Ok(info) => info,
        Err(error) => panic!("decode: {error}"),
    };
    assert_eq!(info, expected_avif());
    assert_eq!(info.encoding(), "AVIF 10 bits");
    assert_eq!(info.dimensions(), "256 × 48 px");
    assert_eq!(service.launches(), 1);
    // The pixels stay in the service, for the viewport host.
    let image = service.current_image();
    assert_eq!(
        image.map(|image| (image.width(), image.height())),
        Some((256, 48))
    );
    // The same worker serves the next request.
    let again = service.decode(service.begin(), &path);
    assert!(again.is_ok(), "second decode: {again:?}");
    assert_eq!(service.launches(), 1);
}

#[test]
fn a_worker_killed_mid_decode_gives_a_typed_error_and_the_next_request_relaunches_it() {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    // The first worker dies with half of the pixels written (`decode-worker` fault points); its successor is sound.
    let service = ImageService::new(|launch| {
        let mut options = ClientOptions::new(support::worker());
        if launch == 0 {
            options.worker_arguments = vec!["--fault".to_owned(), "crash-mid-write".to_owned()];
        }
        Ok(options)
    });
    let first = service.decode(service.begin(), &path);
    assert!(
        matches!(first, Err(ViewerError::WorkerDied(_))),
        "a worker built without `fault-injection` does not crash: {first:?}"
    );
    assert_eq!(
        service.session(),
        None,
        "the dead worker is not reported as running"
    );
    assert!(service.current_image().is_none());
    let second = service.decode(service.begin(), &path);
    match second {
        Ok(info) => assert_eq!(info, expected_avif()),
        Err(error) => panic!("the relaunched worker failed: {error}"),
    }
    assert_eq!(service.launches(), 2, "relaunched once");
    if let Some(session) = service.session() {
        assert_no_region(session);
    }
}

#[test]
fn a_worker_that_cannot_start_is_a_typed_error_and_each_request_tries_once() {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    let missing = directory.path().join("no-worker-here");
    let service = ImageService::new(move |_| Ok(ClientOptions::new(missing.clone())));
    for attempt in 1..=2 {
        let result = service.decode(service.begin(), &path);
        assert!(
            matches!(result, Err(ViewerError::WorkerUnavailable(_))),
            "{result:?}"
        );
        assert_eq!(service.launches(), attempt);
    }
}

#[test]
fn a_file_that_cannot_be_decoded_keeps_the_worker() {
    let directory = temporary();
    let bad = directory.path().join("bad.avif");
    if let Err(error) = std::fs::write(&bad, b"not an image") {
        panic!("{error}");
    }
    let service = support::service(&[]);
    let result = service.decode(service.begin(), &bad);
    assert!(matches!(result, Err(ViewerError::Undecodable(_))), "{result:?}");
    let good = support::avif_fixture(directory.path());
    assert!(service.decode(service.begin(), &good).is_ok());
    assert_eq!(service.launches(), 1);
}

#[test]
fn a_superseded_request_keeps_no_pixels() {
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    let service = support::service(&[]);
    let old = service.begin();
    let _newer = service.begin();
    let info = service.decode(old, &path);
    assert!(info.is_ok(), "the answer still arrives: {info:?}");
    assert!(service.current_image().is_none(), "but its pixels are not kept");
}

/// `--decode` end to end, without a window server: the shell starts the worker on the request, off the UI thread,
/// and the status bar goes from « en cours » to « prêt ».
#[gpui::test]
fn the_status_bar_follows_a_decode_through_the_real_worker(cx: &mut TestAppContext) {
    let directory = temporary();
    let path: PathBuf = support::avif_fixture(directory.path());
    let service = support::service(&[]);
    let options = ShellOptions {
        images: Some(service.clone()),
        ..ShellOptions::default()
    };
    let (window, shell) = support::open_shell_with(cx, options);
    assert_eq!(service.launches(), 0, "opening the window starts no worker");
    shell.update(cx, |shell, cx| shell.open_image(path, cx));
    // A frame before the background decode runs.
    let decoding = cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find("status-image").label().map(ToOwned::to_owned)
    });
    assert_eq!(
        decoding.ok().flatten().as_deref(),
        Some("ffmpeg-av1-hlg-10bit-420-256x48.avif · décodage en cours…")
    );
    support::draw(cx, window);
    let ready = cx.update_window(window, |_, window, _| {
        window.find("status-image").label().map(ToOwned::to_owned)
    });
    assert_eq!(
        ready.ok().flatten().as_deref(),
        Some("ffmpeg-av1-hlg-10bit-420-256x48.avif · 256 × 48 px · AVIF 10 bits · prêt")
    );
    shell.read_with(cx, |shell, _| {
        assert!(matches!(shell.image(), ImageState::Ready(info) if *info == expected_avif()));
        assert!(shell.images().current_image().is_some());
    });
    assert_eq!(service.launches(), 1);
}
