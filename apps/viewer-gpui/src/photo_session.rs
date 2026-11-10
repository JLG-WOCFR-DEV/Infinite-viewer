//! The photos beside the one that was opened (lot A5): previous and next in its folder.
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
use viewer_session::{
    DirectFolderListing, EnumerateError, EnumerationCancellation, NavigateCommand, SessionId, SessionItem,
    SourceCapabilityId, SourceRef, ViewerSession, enumerate_direct_folder, enumerate_direct_siblings,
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

/// The opened photo and, once listed, the photos of its folder.
#[derive(Debug, Clone)]
pub struct PhotoSession {
    session: ViewerSession,
}

impl PhotoSession {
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
            session: ViewerSession::open_file(item, capability_id),
        })
    }

    /// Tells this session from one opened later, whose listing must not be applied here.
    #[must_use]
    pub const fn id(&self) -> SessionId {
        self.session.id()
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
    /// arrived moved away from the opened one.
    pub fn apply_listing(&mut self, listing: DirectFolderListing) -> Option<PathBuf> {
        let before = self.requested_path();
        if let Err(error) = self.session.apply_direct_listing(listing) {
            tracing::warn!(target: "images", %error, "the folder listing cannot be applied");
            return None;
        }
        self.requested_path().filter(|path| Some(path) != before.as_ref())
    }

    /// Moves to another photo of the folder. Answers the photo to open, or `None` when there is nowhere to go
    /// (an end of the folder) or the folder is not listed yet: the move is then kept for
    /// [`Self::apply_listing`].
    pub fn navigate(&mut self, command: NavigateCommand) -> Option<PathBuf> {
        let before = self.requested_path();
        let revision = self.session.content_revision();
        if let Err(error) = self.session.navigate(revision, command) {
            tracing::warn!(target: "images", %error, "navigation refused");
            return None;
        }
        self.requested_path().filter(|path| Some(path) != before.as_ref())
    }

    /// The photo the session wants shown.
    #[must_use]
    pub fn requested_path(&self) -> Option<PathBuf> {
        let requested = self.session.requested_item_id()?;
        self.session
            .items()
            .iter()
            .find(|item| item.item_id == requested)
            .and_then(|item| item.path_key.to_path_buf().ok())
    }

    /// Where the requested photo stands in its folder, once the folder is listed.
    #[must_use]
    pub fn position(&self) -> Option<Position> {
        let snapshot = self.session.snapshot();
        Some(Position {
            index: snapshot.index?,
            total: snapshot.total?,
        })
    }

    #[must_use]
    pub fn can_go(&self, command: NavigateCommand) -> bool {
        let snapshot = self.session.snapshot();
        match command {
            NavigateCommand::Previous | NavigateCommand::First => snapshot.can_previous,
            NavigateCommand::Next | NavigateCommand::Last => snapshot.can_next,
        }
    }
}
