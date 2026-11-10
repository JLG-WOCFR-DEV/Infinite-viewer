//! Opening and browsing from the chrome's side (lot A5), without a window server and with the real decode worker:
//! the system's panel, a drop, a folder, previous and next, and a file that cannot be read.
//! Shared memory is POSIX only for now (`media-transport`), hence Unix only.
#![cfg(unix)]
#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use std::path::{Path, PathBuf};

use infinite_viewer_gpui::image_service::ImageState;
use infinite_viewer_gpui::keymap::{NextPhoto, OpenImage, PreviousPhoto};
use infinite_viewer_gpui::shell::{Shell, ShellOptions};
use ui_kit::AppContext as _;
use ui_kit::gpui;
use ui_kit::testing::{TestAppContext, TestWindowExt as _};
use ui_kit::{AnyWindowHandle, Entity, Role};

/// A folder with three photos, a file that only looks like one, and a note. The canonical path: macOS reaches its
/// temporary directory through a link.
fn album() -> (tempfile::TempDir, PathBuf) {
    let directory = match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("tempdir: {error}"),
    };
    let root = match directory.path().canonicalize() {
        Ok(root) => root,
        Err(error) => panic!("canonicalize: {error}"),
    };
    let fixture = support::avif_fixture(&root);
    for name in ["photo 2.avif", "photo 10.avif"] {
        if let Err(error) = std::fs::copy(&fixture, root.join(name)) {
            panic!("copy: {error}");
        }
    }
    if let Err(error) = std::fs::rename(&fixture, root.join("photo 1.avif")) {
        panic!("rename: {error}");
    }
    for (name, bytes) in [("photo 3.avif", &b"not an image"[..]), ("notes.txt", b"x")] {
        if let Err(error) = std::fs::write(root.join(name), bytes) {
            panic!("write: {error}");
        }
    }
    (directory, root)
}

fn open_shell(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Shell>) {
    let options = ShellOptions {
        images: Some(support::service(&[])),
        ..ShellOptions::default()
    };
    support::open_shell_with(cx, options)
}

/// The label of a status bar item or of the viewport's notice, once the frames have settled.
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

fn open(cx: &mut TestAppContext, shell: &Entity<Shell>, path: &Path) {
    let path = path.to_owned();
    shell.update(cx, |shell, cx| shell.open_path(path, cx));
}

#[gpui::test]
fn a_photo_opens_with_its_place_in_its_folder(cx: &mut TestAppContext) {
    let (_directory, root) = album();
    let (window, shell) = open_shell(cx);
    assert_eq!(
        label(cx, window, "status-position"),
        None,
        "no folder before an opening"
    );
    open(cx, &shell, &root.join("photo 2.avif"));
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("2 / 4"));
    assert_eq!(shown(cx, &shell), "photo 2.avif");
    let _ = cx.update_window(window, |_, window, _| {
        let viewport = window.find("viewport");
        assert_eq!(viewport.role(), Some(Role::Image));
        assert_eq!(viewport.label(), Some("Photo : photo 2.avif"));
    });
}

/// Next and previous follow the folder's order, where 2 comes before 10, and stop at its ends.
#[gpui::test]
fn next_and_previous_walk_the_folder_and_stop_at_its_ends(cx: &mut TestAppContext) {
    let (_directory, root) = album();
    let (window, shell) = open_shell(cx);
    open(cx, &shell, &root.join("photo 1.avif"));
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("1 / 4"));
    cx.dispatch_action(window, PreviousPhoto);
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("1 / 4"));
    assert_eq!(shown(cx, &shell), "photo 1.avif", "nothing before the first");

    cx.dispatch_action(window, NextPhoto);
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("2 / 4"));
    assert_eq!(shown(cx, &shell), "photo 2.avif");
    // The arrow keys are the V1's shortcuts for the same commands.
    cx.simulate_keystrokes(window, "right right");
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("4 / 4"));
    assert_eq!(shown(cx, &shell), "photo 10.avif");
    cx.dispatch_action(window, NextPhoto);
    assert_eq!(shown(cx, &shell), "photo 10.avif", "nothing after the last");
    cx.simulate_keystrokes(window, "left");
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("3 / 4"));
}

/// A file that cannot be decoded says so where the photo would be, with an accessible name, and the folder can
/// still be walked from it.
#[gpui::test]
fn a_file_that_cannot_be_read_says_so_in_the_viewport(cx: &mut TestAppContext) {
    let (_directory, root) = album();
    let (window, shell) = open_shell(cx);
    open(cx, &shell, &root.join("photo 2.avif"));
    assert_eq!(label(cx, window, "viewport-error"), None);
    cx.dispatch_action(window, NextPhoto);
    assert_eq!(
        label(cx, window, "viewport-error").as_deref(),
        Some("Ce fichier ne peut pas être décodé. Le journal de diagnostic donne le détail.")
    );
    assert_eq!(shown(cx, &shell), "failed: photo 3.avif");
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("3 / 4"));
    let _ = cx.update_window(window, |_, window, _| {
        assert_eq!(
            window.find("viewport").label(),
            Some("Photo illisible : photo 3.avif")
        );
        assert_eq!(window.find("viewport-error").role(), Some(Role::Label));
    });
    assert!(
        shell.read_with(cx, |shell, _| shell.images().current_image().is_none()),
        "the unreadable file keeps no pixels of the photo before it"
    );
    cx.dispatch_action(window, NextPhoto);
    assert_eq!(label(cx, window, "viewport-error"), None);
    assert_eq!(shown(cx, &shell), "photo 10.avif");
}

/// ⌘O asks the system's panel, and a cancelled panel changes nothing.
#[gpui::test]
fn the_open_command_asks_for_a_file_and_opens_the_answer(cx: &mut TestAppContext) {
    let (_directory, root) = album();
    let (window, shell) = open_shell(cx);
    cx.dispatch_action(window, OpenImage);
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && options.directories && !options.multiple);
        None
    });
    assert_eq!(label(cx, window, "status-position"), None);
    assert_eq!(shown(cx, &shell), "idle");

    cx.simulate_keystrokes(window, "cmd-o");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths(), "the V1's shortcut opens the panel too");
    let chosen = root.join("photo 10.avif");
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("4 / 4"));
    assert_eq!(shown(cx, &shell), "photo 10.avif");
}

/// A folder opens on its first photo; an empty one, or one that is gone, says so.
#[gpui::test]
fn a_folder_opens_on_its_first_photo_or_says_why_not(cx: &mut TestAppContext) {
    let (_directory, root) = album();
    let (window, shell) = open_shell(cx);
    open(cx, &shell, &root);
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("1 / 4"));
    assert_eq!(shown(cx, &shell), "photo 1.avif");

    let empty = root.join("empty");
    if let Err(error) = std::fs::create_dir(&empty) {
        panic!("{error}");
    }
    open(cx, &shell, &empty);
    assert_eq!(
        label(cx, window, "viewport-error").as_deref(),
        Some("Ce dossier ne contient aucune image.")
    );
    assert_eq!(label(cx, window, "status-position"), None);
    assert!(
        shell.read_with(cx, |shell, _| shell.images().current_image().is_none()),
        "the photo of the folder opened before is no longer the current image"
    );
}

/// A move asked while the folder is still being listed is resolved once it is known.
#[gpui::test]
fn a_move_asked_at_once_is_resolved_when_the_folder_is_listed(cx: &mut TestAppContext) {
    let (_directory, root) = album();
    let (window, shell) = open_shell(cx);
    let path = root.join("photo 1.avif");
    shell.update(cx, |shell, cx| {
        shell.open_path(path, cx);
        shell.go(viewer_session::NavigateCommand::Next, cx);
    });
    assert_eq!(label(cx, window, "status-position").as_deref(), Some("2 / 4"));
    assert_eq!(shown(cx, &shell), "photo 2.avif");
}
