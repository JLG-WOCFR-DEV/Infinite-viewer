//! The photos beside the opened one (lot A5): which files count, in what order, and where navigation goes.

use std::error::Error;
use std::path::{Path, PathBuf};

use infinite_viewer_gpui::photo_session::{PhotoSession, Position};
use viewer_session::NavigateCommand;

type TestResult = Result<(), Box<dyn Error>>;

/// A folder as a camera and a person leave it: numbered photos, a note, a hidden file and a subfolder.
fn folder() -> Result<(tempfile::TempDir, PathBuf), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    // The canonical path: macOS reaches its temporary directory through a link.
    let root = directory.path().canonicalize()?;
    for name in [
        "IMG_10.jpg",
        "IMG_2.jpg",
        "IMG_1.JPG",
        "img_3.heic",
        "notes.txt",
        ".hidden.png",
        "scan.tiff",
    ] {
        std::fs::write(root.join(name), b"x")?;
    }
    std::fs::create_dir(root.join("sub.jpg"))?;
    Ok((directory, root))
}

fn name(path: Option<PathBuf>) -> String {
    path.and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

fn listed(root: &Path, opened: &str) -> Result<PhotoSession, Box<dyn Error>> {
    let path = root.join(opened);
    let mut session = PhotoSession::open(&path).ok_or("an absolute path")?;
    session.apply_listing(PhotoSession::list(&path)?);
    Ok(session)
}

#[test]
fn photos_are_in_natural_order_without_notes_hidden_files_or_folders() -> TestResult {
    let (_directory, root) = folder()?;
    let mut session = listed(&root, "IMG_1.JPG")?;
    assert_eq!(session.position(), Some(Position { index: 1, total: 5 }));
    let mut names = vec![name(session.requested_path())];
    while let Some(next) = session.navigate(NavigateCommand::Next) {
        names.push(name(Some(next)));
    }
    // 2 before 10. Capitals come before small letters: the V1's order policy compares text byte by byte, which
    // the Finder does not. The note, the hidden file and the folder are not photos.
    assert_eq!(
        names,
        ["IMG_1.JPG", "IMG_2.jpg", "IMG_10.jpg", "img_3.heic", "scan.tiff"]
    );
    assert_eq!(session.position().map(Position::label).as_deref(), Some("5 / 5"));
    Ok(())
}

#[test]
fn navigation_stops_at_both_ends() -> TestResult {
    let (_directory, root) = folder()?;
    let mut session = listed(&root, "IMG_2.jpg")?;
    assert_eq!(session.position(), Some(Position { index: 2, total: 5 }));
    assert!(session.can_go(NavigateCommand::Previous) && session.can_go(NavigateCommand::Next));
    assert_eq!(name(session.navigate(NavigateCommand::Previous)), "IMG_1.JPG");
    assert!(!session.can_go(NavigateCommand::Previous));
    assert_eq!(
        session.navigate(NavigateCommand::Previous),
        None,
        "nothing before the first"
    );
    assert_eq!(name(session.navigate(NavigateCommand::Last)), "scan.tiff");
    assert_eq!(
        session.navigate(NavigateCommand::Next),
        None,
        "nothing after the last"
    );
    assert_eq!(name(session.navigate(NavigateCommand::First)), "IMG_1.JPG");
    Ok(())
}

/// The opened photo is shown before its folder is listed. A move asked meanwhile opens nothing yet, and is
/// resolved against the folder's order when the listing arrives.
#[test]
fn a_move_asked_before_the_listing_is_resolved_by_it() -> TestResult {
    let (_directory, root) = folder()?;
    let path = root.join("IMG_2.jpg");
    let mut session = PhotoSession::open(&path).ok_or("an absolute path")?;
    assert_eq!(name(session.requested_path()), "IMG_2.jpg");
    assert_eq!(session.position(), None, "the folder is not listed yet");
    assert_eq!(session.navigate(NavigateCommand::Next), None);
    assert_eq!(session.navigate(NavigateCommand::Next), None);
    let moved = session.apply_listing(PhotoSession::list(&path)?);
    assert_eq!(name(moved), "img_3.heic", "two photos after IMG_2");
    assert_eq!(session.position(), Some(Position { index: 4, total: 5 }));

    // Without a move, the listing changes nothing to open.
    let mut still = PhotoSession::open(&path).ok_or("an absolute path")?;
    assert_eq!(still.apply_listing(PhotoSession::list(&path)?), None);
    assert_eq!(still.position(), Some(Position { index: 2, total: 5 }));
    Ok(())
}

/// A file opened on purpose is kept even when its name is no image candidate: the decoder then says what it is.
#[test]
fn the_opened_file_is_kept_whatever_its_name() -> TestResult {
    let (_directory, root) = folder()?;
    let session = listed(&root, "notes.txt")?;
    assert_eq!(name(session.requested_path()), "notes.txt");
    assert_eq!(session.position().map(|position| position.total), Some(6));
    Ok(())
}

#[test]
fn a_folder_opens_on_its_first_photo() -> TestResult {
    let (_directory, root) = folder()?;
    assert_eq!(name(PhotoSession::first_in_folder(&root)?), "IMG_1.JPG");
    let empty = tempfile::tempdir()?;
    std::fs::write(empty.path().join("notes.txt"), b"x")?;
    assert_eq!(
        PhotoSession::first_in_folder(&empty.path().canonicalize()?)?,
        None
    );
    assert!(PhotoSession::first_in_folder(&root.join("missing")).is_err());
    Ok(())
}

#[test]
fn a_path_that_is_not_absolute_has_no_session_and_a_folder_is_not_a_photo() -> TestResult {
    assert!(PhotoSession::open(Path::new("relative.jpg")).is_none());
    let (_directory, root) = folder()?;
    assert!(
        PhotoSession::list(&root).is_err(),
        "a folder is not an opened file"
    );
    assert!(PhotoSession::list(&root.join("missing.jpg")).is_err());
    Ok(())
}

/// The photo to decode ahead is the one the last move points at, the next one before any move, and the one on
/// the other side at an end of the photos.
#[test]
fn the_photo_to_decode_ahead_follows_the_way_of_the_last_move() -> TestResult {
    let (_directory, root) = folder()?;
    // A folder whose listing has not arrived holds one photo: nothing lies ahead.
    let alone = PhotoSession::open(&root.join("IMG_2.jpg")).ok_or("an absolute path")?;
    assert_eq!(alone.prefetch_path(), None);
    let mut session = listed(&root, "IMG_2.jpg")?;
    assert_eq!(
        name(session.prefetch_path()),
        "IMG_10.jpg",
        "the next one, before any move"
    );
    session.navigate(NavigateCommand::Previous);
    assert_eq!(name(session.requested_path()), "IMG_1.JPG");
    assert_eq!(
        name(session.prefetch_path()),
        "IMG_2.jpg",
        "nothing lies before the first"
    );
    session.navigate(NavigateCommand::Next);
    session.navigate(NavigateCommand::Next);
    assert_eq!(name(session.requested_path()), "IMG_10.jpg");
    assert_eq!(
        name(session.prefetch_path()),
        "img_3.heic",
        "forwards after a move forwards"
    );
    session.navigate(NavigateCommand::Previous);
    assert_eq!(
        name(session.prefetch_path()),
        "IMG_1.JPG",
        "backwards after a move backwards"
    );

    // A list of photos, as a catalogue source gives it.
    let paths: Vec<PathBuf> = ["a.jpg", "b.jpg", "c.jpg"]
        .iter()
        .map(|name| root.join(name))
        .collect();
    let mut list = PhotoSession::of_list(paths).ok_or("three photos")?;
    assert_eq!(name(list.prefetch_path()), "b.jpg");
    list.navigate(NavigateCommand::Next);
    assert_eq!(name(list.prefetch_path()), "c.jpg");
    list.navigate(NavigateCommand::Next);
    assert_eq!(
        name(list.prefetch_path()),
        "b.jpg",
        "at the last photo, the one before it"
    );
    list.navigate(NavigateCommand::Previous);
    assert_eq!(name(list.prefetch_path()), "a.jpg");
    list.navigate(NavigateCommand::First);
    assert_eq!(name(list.prefetch_path()), "b.jpg");
    let one = PhotoSession::of_list(vec![root.join("a.jpg")]).ok_or("one photo")?;
    assert_eq!(one.prefetch_path(), None);
    Ok(())
}
