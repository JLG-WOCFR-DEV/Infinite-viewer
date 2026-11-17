//! Decoded neighbours (the prefetch lot), with the real decode worker: the photo ahead is decoded while the
//! current one is looked at, and a move to it, or back to the one just left, is answered from memory.
//! Shared memory is POSIX only for now (`media-transport`), hence Unix only.
#![cfg(unix)]
#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use infinite_viewer_gpui::error::ViewerError;
use infinite_viewer_gpui::image_service::{ImageInfo, ImageService, ImageState};
use infinite_viewer_gpui::keymap::{NextPhoto, PreviousPhoto};
use infinite_viewer_gpui::shell::{Shell, ShellOptions};
use ui_kit::gpui;
use ui_kit::testing::TestAppContext;
use ui_kit::{AnyWindowHandle, Entity};

/// The f16 bytes of the 256 × 48 fixture once decoded: four samples of two bytes per pixel.
const PHOTO_BYTES: u64 = 256 * 48 * 4 * 2;

/// A folder with four copies of a photo, under names whose order is the folder's. The canonical path: macOS
/// reaches its temporary directory through a link.
fn album() -> (tempfile::TempDir, [PathBuf; 4]) {
    let directory = match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("tempdir: {error}"),
    };
    let root = match directory.path().canonicalize() {
        Ok(root) => root,
        Err(error) => panic!("canonicalize: {error}"),
    };
    let fixture = support::avif_fixture(&root);
    let photos = ["photo 1.avif", "photo 2.avif", "photo 3.avif", "photo 4.avif"].map(|name| root.join(name));
    for photo in &photos {
        if let Err(error) = std::fs::copy(&fixture, photo) {
            panic!("copy: {error}");
        }
    }
    if let Err(error) = std::fs::remove_file(&fixture) {
        panic!("remove: {error}");
    }
    (directory, photos)
}

fn decode(service: &ImageService, path: &Path) -> ImageInfo {
    match service.decode(service.begin(), path) {
        Ok(info) => info,
        Err(error) => panic!("decode: {error}"),
    }
}

/// Decodes `path` ahead, and answers whether it was kept.
fn decode_ahead(service: &ImageService, path: &Path) -> bool {
    let Some(prefetch) = service.plan_prefetch(path) else {
        panic!("nothing was planned for {}", path.display());
    };
    prefetch.run()
}

#[test]
fn a_photo_decoded_ahead_and_the_photo_just_left_are_answered_without_the_worker() {
    let (_directory, [first, second, ..]) = album();
    let service = support::service(&[]);
    assert!(
        service.plan_prefetch(&second).is_none(),
        "nothing is decoded ahead of nothing"
    );
    decode(&service, &first);
    assert_eq!((service.decodes(), service.neighbour_bytes()), (1, 0));
    assert!(decode_ahead(&service, &second));
    assert_eq!((service.decodes(), service.neighbour_bytes()), (2, PHOTO_BYTES));
    // The move ahead costs no decode, and what it shows is the photo.
    let info = decode(&service, &second);
    assert_eq!(
        (info.file_name.as_str(), info.width, info.height),
        ("photo 2.avif", 256, 48)
    );
    assert_eq!(service.decodes(), 2);
    assert_eq!(
        service
            .current_image()
            .map(|image| (image.width(), image.height())),
        Some((256, 48))
    );
    // The photo just left took the place of the one that was ahead.
    assert_eq!(service.neighbour_bytes(), PHOTO_BYTES);
    decode(&service, &first);
    assert_eq!(service.decodes(), 2, "going back costs no decode either");
    assert_eq!(service.launches(), 1);
}

#[test]
fn nothing_is_planned_when_it_would_not_help() {
    let (_directory, [first, second, third, _]) = album();
    let service = support::service(&[]);
    decode(&service, &first);
    assert!(
        service.plan_prefetch(&first).is_none(),
        "the current photo is there"
    );
    let Some(running) = service.plan_prefetch(&second) else {
        panic!("the photo ahead must be planned");
    };
    assert!(service.prefetching());
    assert!(
        service.plan_prefetch(&second).is_none(),
        "a photo is not decoded ahead twice at once"
    );
    assert!(service.plan_prefetch(&third).is_some(), "another photo is");
    assert!(running.run());
    assert!(!service.prefetching());
    assert!(
        service.plan_prefetch(&second).is_none(),
        "a photo already kept is there"
    );
}

#[test]
fn a_file_that_changed_since_it_was_decoded_ahead_is_decoded_again() {
    let (directory, [first, second, ..]) = album();
    let service = support::service(&[]);
    decode(&service, &first);
    assert!(decode_ahead(&service, &second));
    // Another picture under the same name: 192 × 256 where the photo was 256 × 48.
    let other = support::gain_map_fixture(directory.path());
    if let Err(error) = std::fs::copy(&other, &second) {
        panic!("copy: {error}");
    }
    let info = decode(&service, &second);
    assert_eq!((info.width, info.height), (192, 256), "the file as it is now");
    assert_eq!(service.decodes(), 3);
}

#[test]
fn a_request_waits_for_the_decode_ahead_of_its_file_instead_of_decoding_it_twice() {
    let (_directory, [first, second, ..]) = album();
    let service = support::service(&[]);
    decode(&service, &first);
    let Some(prefetch) = service.plan_prefetch(&second) else {
        panic!("the photo ahead must be planned");
    };
    let asking = {
        let service = service.clone();
        std::thread::spawn(move || {
            service
                .decode(service.begin(), &second)
                .map(|info| info.file_name)
        })
    };
    std::thread::sleep(Duration::from_millis(150));
    assert!(!asking.is_finished(), "the request waits for the decode ahead");
    assert!(prefetch.run());
    match asking.join() {
        Ok(Ok(name)) => assert_eq!(name, "photo 2.avif"),
        other => panic!("the request: {other:?}"),
    }
    assert_eq!(service.decodes(), 2, "the file was decoded once");
}

#[test]
fn a_decode_ahead_that_is_dropped_or_fails_lets_the_request_go_on() {
    let (directory, [first, second, ..]) = album();
    let service = support::service(&[]);
    decode(&service, &first);
    // Planned, never run: the request decodes the file itself.
    let Some(prefetch) = service.plan_prefetch(&second) else {
        panic!("the photo ahead must be planned");
    };
    let asking = {
        let service = service.clone();
        std::thread::spawn(move || service.decode(service.begin(), &second).is_ok())
    };
    std::thread::sleep(Duration::from_millis(100));
    drop(prefetch);
    assert!(matches!(asking.join(), Ok(true)));
    assert_eq!(service.decodes(), 2);
    // A file that is no image: nothing is kept, the worker lives on, and the photo says why when it is asked for.
    let broken = directory.path().join("photo 9.avif");
    if let Err(error) = std::fs::write(&broken, b"not an image") {
        panic!("write: {error}");
    }
    assert!(!decode_ahead(&service, &broken));
    assert!(!service.prefetching());
    assert!(service.decode(service.begin(), &broken).is_err());
    assert_eq!(service.launches(), 1, "a refused file does not cost the worker");
}

#[test]
fn neighbours_stay_within_their_budget_and_their_number() {
    let (_directory, [first, second, third, fourth]) = album();
    // Room for any number of these photos: two are kept, the newest.
    let service = support::service(&[]);
    decode(&service, &first);
    for photo in [&second, &third, &fourth] {
        assert!(decode_ahead(&service, photo));
    }
    assert_eq!(service.neighbour_bytes(), 2 * PHOTO_BYTES);
    assert!(service.plan_prefetch(&second).is_some(), "the oldest was let go");
    // Room for one photo.
    let service = support::service(&[]).with_neighbour_budget(PHOTO_BYTES + 1);
    decode(&service, &first);
    assert!(decode_ahead(&service, &second));
    assert!(decode_ahead(&service, &third));
    assert_eq!(service.neighbour_bytes(), PHOTO_BYTES);
    // Room for less than the current photo: its neighbours would not fit, none is decoded ahead.
    let service = support::service(&[]).with_neighbour_budget(PHOTO_BYTES - 1);
    decode(&service, &first);
    assert!(service.plan_prefetch(&second).is_none());
    // No room: every move is a decode.
    let service = support::service(&[]).with_neighbour_budget(0);
    for photo in [&first, &second, &first] {
        decode(&service, photo);
    }
    assert_eq!((service.decodes(), service.neighbour_bytes()), (3, 0));
}

/// A request for another photo gives the decode ahead up: the session is going elsewhere. The worker stalls on its
/// second job, the photo ahead, well past what this test allows.
#[test]
fn a_decode_ahead_is_given_up_when_the_session_goes_to_another_photo() {
    let (_directory, [first, second, third, _]) = album();
    let service = support::service(&["--fault", "stall-second"]);
    decode(&service, &first);
    let Some(prefetch) = service.plan_prefetch(&second) else {
        panic!("the photo ahead must be planned");
    };
    let ahead = std::thread::spawn(move || {
        let started = Instant::now();
        (prefetch.run(), started.elapsed())
    });
    // The worker has the photo ahead and is in its stall.
    std::thread::sleep(Duration::from_millis(300));
    assert!(service.prefetching());
    let info = decode(&service, &third);
    assert_eq!(info.file_name, "photo 3.avif");
    let (kept, elapsed) = match ahead.join() {
        Ok(answer) => answer,
        Err(panic) => panic!("the decode ahead panicked: {panic:?}"),
    };
    assert!(!kept, "the photo ahead was given up, not kept");
    assert!(
        elapsed < Duration::from_millis(1_200),
        "it did not wait for the worker: {elapsed:?}"
    );
    assert!(!service.prefetching());
    assert_eq!(
        service.neighbour_bytes(),
        PHOTO_BYTES,
        "only the photo just left is kept"
    );
    // The photo that was given up decodes like any other when it is asked for, on the same worker.
    let info = decode(&service, &second);
    assert_eq!(info.file_name, "photo 2.avif");
    // The codec of the photo given up was running alone: the worker was stopped and replaced (D24).
    assert_eq!(service.launches(), 2);
}

/// A request for the photo being decoded ahead waits for it; when a later request for another photo gives that
/// decode up, the request that waited is replaced too, and decodes nothing.
#[test]
fn a_request_that_waited_for_a_decode_ahead_given_up_is_replaced_and_decodes_nothing() {
    let (_directory, [first, second, third, _]) = album();
    let service = support::service(&["--fault", "stall-second"]);
    decode(&service, &first);
    let Some(prefetch) = service.plan_prefetch(&second) else {
        panic!("the photo ahead must be planned");
    };
    let ahead = std::thread::spawn(move || prefetch.run());
    std::thread::sleep(Duration::from_millis(200));
    let waiting = {
        let service = service.clone();
        std::thread::spawn(move || service.decode(service.begin(), &second))
    };
    std::thread::sleep(Duration::from_millis(200));
    assert!(!waiting.is_finished(), "the request waits for the decode ahead");
    decode(&service, &third);
    assert!(matches!(ahead.join(), Ok(false)));
    match waiting.join() {
        Ok(Err(ViewerError::Superseded)) => {}
        other => panic!("the request that waited: {other:?}"),
    }
    assert_eq!(
        service.decodes(),
        3,
        "photo 1, photo 2 ahead and photo 3: the request that waited asked nothing"
    );
    assert_eq!(
        service
            .current_image()
            .map(|image| (image.width(), image.height())),
        Some((256, 48))
    );
}

fn open_shell(cx: &mut TestAppContext, service: &ImageService) -> (AnyWindowHandle, Entity<Shell>) {
    let options = ShellOptions {
        images: Some(service.clone()),
        ..ShellOptions::default()
    };
    support::open_shell_with(cx, options)
}

/// The name of the photo that is ready, once the frames and the background work have settled.
fn ready(cx: &mut TestAppContext, window: AnyWindowHandle, shell: &Entity<Shell>) -> String {
    support::draw(cx, window);
    support::draw(cx, window);
    shell.read_with(cx, |shell, _| match shell.image() {
        ImageState::Ready(info) => info.file_name.clone(),
        other => format!("not ready: {other:?}"),
    })
}

/// From the chrome's side: the worker decodes each photo once, ahead of the move that shows it.
#[gpui::test]
fn the_shell_decodes_the_next_photo_ahead_and_keeps_the_one_it_leaves(cx: &mut TestAppContext) {
    let (_directory, [first, ..]) = album();
    let service = support::service(&[]);
    let (window, shell) = open_shell(cx, &service);
    shell.update(cx, |shell, cx| shell.open_path(first, cx));
    assert_eq!(ready(cx, window, &shell), "photo 1.avif");
    assert_eq!(service.decodes(), 2, "the photo, and the next one ahead");
    cx.dispatch_action(window, NextPhoto);
    assert_eq!(ready(cx, window, &shell), "photo 2.avif");
    assert_eq!(
        service.decodes(),
        3,
        "photo 2 was ready; photo 3 is decoded ahead"
    );
    cx.dispatch_action(window, NextPhoto);
    assert_eq!(ready(cx, window, &shell), "photo 3.avif");
    assert_eq!(service.decodes(), 4);
    // Back: the photo just left is kept, and the one behind it is decoded ahead in its turn.
    cx.dispatch_action(window, PreviousPhoto);
    assert_eq!(ready(cx, window, &shell), "photo 2.avif");
    assert_eq!(
        service.decodes(),
        5,
        "photo 2 was kept; photo 1, behind it, is decoded ahead"
    );
    cx.dispatch_action(window, PreviousPhoto);
    assert_eq!(ready(cx, window, &shell), "photo 1.avif");
    assert_eq!(
        service.decodes(),
        5,
        "photo 1 was ready, and nothing lies behind it"
    );
    assert!(service.neighbour_bytes() <= 2 * PHOTO_BYTES);
    assert_eq!(service.launches(), 1);
}

/// Without room for neighbours the shell behaves as before the lot: one decode per move.
#[gpui::test]
fn a_shell_without_room_for_neighbours_decodes_on_every_move(cx: &mut TestAppContext) {
    let (_directory, [first, ..]) = album();
    let service = support::service(&[]).with_neighbour_budget(0);
    let (window, shell) = open_shell(cx, &service);
    shell.update(cx, |shell, cx| shell.open_path(first, cx));
    assert_eq!(ready(cx, window, &shell), "photo 1.avif");
    cx.dispatch_action(window, NextPhoto);
    assert_eq!(ready(cx, window, &shell), "photo 2.avif");
    cx.dispatch_action(window, PreviousPhoto);
    assert_eq!(ready(cx, window, &shell), "photo 1.avif");
    assert_eq!((service.decodes(), service.neighbour_bytes()), (3, 0));
}
