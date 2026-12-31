//! The interface without a window: what Rune shows, and what a press or a key does to the Blood session.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rune::a11y::Role;
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use super::{Session, State, direct_path, file_name, spec};

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../desktop/src-tauri/resources/sample-library")
        .canonicalize()
        .expect("the sample library")
}

fn app() -> Runtime<State> {
    let mut app = App::new(spec()).headless_runtime((1200.0, 780.0), Env::new(true, 2.0));
    app.frame(0.0);
    app
}

/// Runs frames until `done`, as background answers land.
fn settle(app: &mut Runtime<State>, done: impl Fn(&State) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(&app.state) {
        assert!(Instant::now() < deadline, "nothing came: {}", app.state.status());
        std::thread::sleep(Duration::from_millis(5));
        app.frame(1.0 / 60.0);
    }
    app.frame(1.0 / 60.0);
}

fn press(app: &mut Runtime<State>, key: &str) {
    let (x, y) = app.find(key).expect("the control is on screen");
    app.pointer_down(x, y);
    app.pointer_up(x, y);
    app.frame(1.0 / 60.0);
}

fn position(app: &Runtime<State>) -> Option<String> {
    app.state.session.as_ref().and_then(Session::position)
}

#[test]
fn the_folder_is_listed_and_the_controls_and_keys_walk_it() {
    let mut photos: Vec<PathBuf> = Session::siblings(&samples().join("01-horizon.png")).unwrap();
    let mut app = app();
    app.state.open(photos[0].clone());
    settle(&mut app, |s| {
        s.session
            .as_ref()
            .is_some_and(|session| session.position().is_some())
    });
    let total = photos.len();
    assert!(total > 2, "the sample library has several photos");
    assert_eq!(position(&app), Some(format!("1 / {total}")));

    press(&mut app, "next");
    assert_eq!(position(&app), Some(format!("2 / {total}")));
    assert_eq!(app.state.name(), file_name(&photos[1]));
    app.key(KeyEvent {
        key: Key::End,
        mods: Mods::default(),
    });
    app.frame(1.0 / 60.0);
    assert_eq!(app.state.name(), file_name(&photos.pop().unwrap()));
    // The end of the folder: the control is off, and the key goes nowhere.
    press(&mut app, "next");
    app.key(KeyEvent {
        key: Key::Right,
        mods: Mods::default(),
    });
    app.frame(1.0 / 60.0);
    assert_eq!(position(&app), Some(format!("{total} / {total}")));
}

#[test]
fn a_screen_reader_finds_the_controls_and_the_photo() {
    let app = app();
    let tree = app.accessibility_tree();
    let named = |role: Role, label: &str| {
        tree.nodes
            .iter()
            .any(|(_, node)| node.role() == role && node.label() == Some(label))
    };
    assert!(named(Role::Button, "Ouvrir une photo"));
    assert!(named(Role::Button, "Photo précédente"));
    assert!(named(Role::Button, "Photo suivante"));
    assert!(named(Role::Image, "Aucune photo"));
}

#[test]
fn the_viewport_takes_the_room_between_the_bars() {
    let app = app();
    let slots = app.native_views();
    assert_eq!(slots.len(), 1);
    // In pixels, at the scale of 2 the test asks for.
    assert_eq!(
        slots[0].rect,
        [0.0, 45.0, 1200.0, 780.0 - 45.0 - 29.0].map(|side| side * 2.0)
    );
}

/// Needs the decode worker: `cargo build -p infinite-viewer-decode-worker` in the v2 workspace.
#[test]
fn a_photo_is_decoded_by_the_worker_process() {
    let mut app = app();
    app.state.open(samples().join("01-horizon.png"));
    settle(&mut app, |s| s.info.is_some() || s.error.is_some());
    assert_eq!(app.state.error, None);
    assert!(
        app.state.status().contains("PNG 8 bits"),
        "{}",
        app.state.status()
    );
}

#[test]
fn a_photo_named_through_the_parent_folder_still_finds_its_neighbours() {
    let opened = direct_path(&samples().join("../sample-library/02-portrait.png")).unwrap();
    assert_eq!(opened, samples().join("02-portrait.png"));
    let mut session = Session::open(opened.clone());
    session.list(Session::siblings(&opened).unwrap());
    assert_eq!(session.position().as_deref(), Some("2 / 3"));
}
