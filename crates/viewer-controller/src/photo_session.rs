//! The photos beside the one that was opened (lot A5): previous and next in its folder, or among the photos of
//! a catalogue source (lot A6).
//!
//! The state machine is `viewer-session`'s, written for the V1's Photo view and reused as it is: the opened file is
//! shown at once, its folder is listed afterwards and off the UI thread, and a navigation asked meanwhile is
//! resolved when the listing arrives. The order is the session's versioned policy: numbers are compared as
//! numbers, so `IMG_2` comes before `IMG_10`, and text byte by byte, so capitals come before small letters, which
//! the Finder does not do. Hidden files, folders and files that are not image candidates are left out.
//!
//! This module only maps that session to paths, which the decode worker takes.

use std::path::{Path, PathBuf};

use native_path_key::NativePathKey;
pub use viewer_session::NavigateCommand;
use viewer_session::{
    DirectFolderListing, EnumerateError, EnumerationCancellation, SessionItem, SourceCapabilityId,
    SourceRef, ViewerSession, enumerate_direct_folder, enumerate_direct_siblings,
};

/// Where the shown photo stands among its folder's photos, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub index: u64,
    pub total: u64,
}

impl Position {
    /// `3 / 57`.
    #[must_use]
    pub fn label(self) -> String {
        format!("{} / {}", self.index, self.total)
    }
}

/// The photos previous and next walk: the opened photo's folder, or a catalogue source's photos (lot A6).
#[derive(Debug, Clone)]
pub struct PhotoSession {
    photos: Photos,
}

#[derive(Debug, Clone)]
enum Photos {
    /// The opened photo and, once listed, the photos of its folder.
    Folder(Box<ViewerSession>),
    /// Photos in an order given once, as a catalogue source lists them, and the way of the last move among them:
    /// 1 forwards, −1 backwards, 0 before any.
    List {
        paths: Vec<PathBuf>,
        index: usize,
        direction: i8,
    },
}

impl PhotoSession {
    #[must_use]
    pub fn len(&self) -> usize {
        match &self.photos {
            Photos::Folder(folder) => folder.items().len(),
            Photos::List { paths, .. } => paths.len(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// A session on `path` alone: its folder is not known yet. `None` when `path` is not absolute or cannot be
    /// keyed; the file can still be decoded, it only has no neighbours.
    #[must_use]
    pub fn open(path: &Path) -> Option<Self> {
        let path_key = NativePathKey::from_absolute_path(path).ok()?;
        let file_name = path_key.file_name_payload().ok()?.to_vec();
        let capability_id = SourceCapabilityId::new();
        let item = SessionItem {
            item_id: viewer_session::ContentItemId::new(),
            source: SourceRef::SessionCapability { capability_id },
            path_key,
            file_name,
        };
        Some(Self {
            photos: Photos::Folder(Box::new(ViewerSession::open_file(item, capability_id))),
        })
    }

    /// A session on `paths` in the order given, on its first photo. `None` when there is none.
    #[must_use]
    pub fn of_list(paths: Vec<PathBuf>) -> Option<Self> {
        (!paths.is_empty()).then_some(Self {
            photos: Photos::List {
                paths,
                index: 0,
                direction: 0,
            },
        })
    }

    /// The folder's photos, read from the disk. **Blocks**: call it off the UI thread.
    ///
    /// # Errors
    ///
    /// Returns an [`EnumerateError`] when `opened` is not an absolute file or its folder cannot be listed.
    pub fn list(opened: &Path) -> Result<DirectFolderListing, EnumerateError> {
        enumerate_direct_siblings(opened, false, &EnumerationCancellation::default())
    }

    /// The first photo of `folder` in the session's order, or `None` when it holds none. **Blocks**.
    ///
    /// # Errors
    ///
    /// Returns an [`EnumerateError`] when the folder cannot be listed.
    pub fn first_in_folder(folder: &Path) -> Result<Option<PathBuf>, EnumerateError> {
        let listing = enumerate_direct_folder(folder, false, &EnumerationCancellation::default())?;
        Ok(listing
            .entries
            .first()
            .and_then(|entry| entry.path_key.to_path_buf().ok()))
    }

    /// Applies the folder's listing. Answers the photo to open when a navigation asked before the listing
    /// arrived moved away from the opened one. A list of photos has no listing to wait for.
    pub fn apply_listing(&mut self, listing: DirectFolderListing) -> Option<PathBuf> {
        let before = self.requested_path();
        let Photos::Folder(session) = &mut self.photos else {
            return None;
        };
        if let Err(error) = session.apply_direct_listing(listing) {
            tracing::warn!(target: "images", %error, "the folder listing cannot be applied");
            return None;
        }
        self.requested_path().filter(|path| Some(path) != before.as_ref())
    }

    /// Moves to another photo. Answers the photo to open, or `None` when there is nowhere to go (an end of the
    /// photos) or the folder is not listed yet: the move is then kept for [`Self::apply_listing`].
    pub fn navigate(&mut self, command: NavigateCommand) -> Option<PathBuf> {
        let before = self.requested_path();
        match &mut self.photos {
            Photos::Folder(session) => {
                let revision = session.content_revision();
                if let Err(error) = session.navigate(revision, command) {
                    tracing::warn!(target: "images", %error, "navigation refused");
                    return None;
                }
            }
            Photos::List {
                paths,
                index,
                direction,
            } => {
                let last = paths.len().saturating_sub(1);
                *direction = match command {
                    NavigateCommand::Previous => -1,
                    NavigateCommand::Next => 1,
                    NavigateCommand::First | NavigateCommand::Last => 0,
                };
                *index = match command {
                    NavigateCommand::Previous => index.saturating_sub(1),
                    NavigateCommand::Next => index.saturating_add(1).min(last),
                    NavigateCommand::First => 0,
                    NavigateCommand::Last => last,
                };
            }
        }
        self.requested_path().filter(|path| Some(path) != before.as_ref())
    }

    #[must_use]
    pub fn path_at(&self, index: usize) -> Option<PathBuf> {
        match &self.photos {
            Photos::Folder(session) => session.items().get(index)?.path_key.to_path_buf().ok(),
            Photos::List { paths, .. } => paths.get(index).cloned(),
        }
    }

    pub fn select_index(&mut self, target: usize) -> Option<PathBuf> {
        let path = self.path_at(target)?;
        if self.requested_path().as_ref() == Some(&path) {
            return None;
        }
        match &mut self.photos {
            Photos::Folder(session) => {
                session.select_index(session.content_revision(), target).ok()?;
            }
            Photos::List { index, direction, .. } => {
                *direction = if target > *index { 1 } else { -1 };
                *index = target;
            }
        }
        Some(path)
    }

    /// The photo the session wants shown.
    #[must_use]
    pub fn requested_path(&self) -> Option<PathBuf> {
        match &self.photos {
            Photos::Folder(session) => {
                let requested = session.requested_item_id()?;
                session
                    .items()
                    .iter()
                    .find(|item| item.item_id == requested)
                    .and_then(|item| item.path_key.to_path_buf().ok())
            }
            Photos::List { paths, index, .. } => paths.get(*index).cloned(),
        }
    }

    /// The photo to decode ahead: the one a move in the last direction would show, the next one before any move,
    /// or the one on the other side at an end of the photos. `None` for a photo alone, or a folder not listed yet.
    #[must_use]
    pub fn prefetch_path(&self) -> Option<PathBuf> {
        match &self.photos {
            Photos::Folder(session) => {
                // The session's preload window starts with the requested photo, then goes the way of the last move.
                let requested = session.requested_item_id()?;
                let ahead = session
                    .preload_item_ids()
                    .into_iter()
                    .find(|item_id| *item_id != requested)?;
                session
                    .items()
                    .iter()
                    .find(|item| item.item_id == ahead)
                    .and_then(|item| item.path_key.to_path_buf().ok())
            }
            Photos::List {
                paths,
                index,
                direction,
            } => {
                let forwards = index.checked_add(1).filter(|next| *next < paths.len());
                let backwards = index.checked_sub(1);
                let ahead = if *direction < 0 {
                    backwards.or(forwards)
                } else {
                    forwards.or(backwards)
                };
                ahead.and_then(|ahead| paths.get(ahead)).cloned()
            }
        }
    }

    /// Where the requested photo stands among the photos; for a folder, once it is listed.
    #[must_use]
    pub fn position(&self) -> Option<Position> {
        match &self.photos {
            Photos::Folder(session) => {
                let snapshot = session.snapshot();
                Some(Position {
                    index: snapshot.index?,
                    total: snapshot.total?,
                })
            }
            Photos::List { paths, index, .. } => Some(Position {
                index: u64::try_from(index.saturating_add(1)).ok()?,
                total: u64::try_from(paths.len()).ok()?,
            }),
        }
    }

    #[must_use]
    pub fn can_go(&self, command: NavigateCommand) -> bool {
        let (previous, next) = match &self.photos {
            Photos::Folder(session) => {
                let snapshot = session.snapshot();
                (snapshot.can_previous, snapshot.can_next)
            }
            Photos::List { paths, index, .. } => (*index > 0, index.saturating_add(1) < paths.len()),
        };
        match command {
            NavigateCommand::Previous | NavigateCommand::First => previous,
            NavigateCommand::Next | NavigateCommand::Last => next,
        }
    }
}
