use atlas_native_path_key::NativePathKey;
use serde::{Deserialize, Serialize};

use crate::enumerate::DirectFolderListing;
use crate::ids::{
    ContentContext, ContentItemId, ContentRevision, RequestGeneration, SessionId, SourceCapabilityId,
    SourceRef, ViewMode,
};

/// Item owned by a viewer session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionItem {
    pub item_id: ContentItemId,
    pub source: SourceRef,
    pub path_key: NativePathKey,
    pub file_name: Vec<u8>,
}

/// Semantic snapshot published to the chrome. No pixels or private paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerSnapshot {
    pub session_id: String,
    pub content_revision: u64,
    pub sequence: u64,
    pub context_kind: String,
    pub mode: ViewMode,
    pub requested_item_id: Option<String>,
    pub presented_item_id: Option<String>,
    pub total: Option<u64>,
    pub index: Option<u64>,
    pub order_ready: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub loading: LoadingState,
}

/// Visible loading phase. Unknown totals stay `None` rather than zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoadingState {
    Enumerating,
    Preparing,
    Ready,
    Error,
}

/// Navigation command resolved against the session order, never a JS window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigateCommand {
    Previous,
    Next,
    First,
    Last,
}

/// Whether a completed decode may become the presented image or only warm cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryDecision {
    Present,
    CacheOnly,
    Reject,
}

/// Session state machine error.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SessionError {
    #[error("session is closed")]
    Closed,
    #[error("content revision mismatch")]
    RevisionMismatch,
    #[error("folder listing is empty")]
    EmptyListing,
    #[error("opened item is missing from the listing")]
    OpenedItemMissing,
}

/// Viewer session: requested, prepared, and presented identities with a generation.
#[derive(Debug, Clone)]
pub struct ViewerSession {
    id: SessionId,
    context: ContentContext,
    mode: ViewMode,
    content_revision: ContentRevision,
    request_generation: RequestGeneration,
    sequence: u64,
    items: Vec<SessionItem>,
    order_ready: bool,
    requested: Option<ContentItemId>,
    prepared: Option<ContentItemId>,
    presented: Option<ContentItemId>,
    pending_steps: i64,
    closed: bool,
    wrap_navigation: bool,
    capability_id: SourceCapabilityId,
    /// Last Photo navigation sign: +1 forward, −1 backward, 0 after open / jump to an end.
    preload_direction: i8,
}

impl ViewerSession {
    /// Opens a session on a single file before folder order is known.
    #[must_use]
    pub fn open_file(item: SessionItem, capability_id: SourceCapabilityId) -> Self {
        let id = SessionId::new();
        let requested = item.item_id;
        Self {
            id,
            context: ContentContext::FolderSession { session_id: id },
            mode: ViewMode::Photo,
            content_revision: ContentRevision::zero(),
            request_generation: RequestGeneration::zero().next(),
            sequence: 1,
            items: vec![item],
            order_ready: false,
            requested: Some(requested),
            prepared: None,
            presented: None,
            pending_steps: 0,
            closed: false,
            wrap_navigation: false,
            capability_id,
            preload_direction: 0,
        }
    }

    /// Folder wrap: last→first / first→last. Off (default) keeps F1 clamp.
    pub const fn set_wrap_navigation(&mut self, wrap: bool) {
        if self.wrap_navigation == wrap {
            return;
        }
        self.wrap_navigation = wrap;
        self.sequence = self.sequence.saturating_add(1);
    }

    /// Current content revision that navigation commands must supply.
    #[must_use]
    pub const fn content_revision(&self) -> ContentRevision {
        self.content_revision
    }

    /// Session identifier.
    #[must_use]
    pub const fn id(&self) -> SessionId {
        self.id
    }

    /// Private capability used to resolve the opened file.
    #[must_use]
    pub const fn capability_id(&self) -> SourceCapabilityId {
        self.capability_id
    }

    /// Ordered session items. Empty only before `open_file`.
    #[must_use]
    pub const fn items(&self) -> &[SessionItem] {
        self.items.as_slice()
    }

    /// Currently requested item identity.
    #[must_use]
    pub const fn requested_item_id(&self) -> Option<ContentItemId> {
        self.requested
    }

    /// Preload window: current first, then more items in the last navigation direction.
    ///
    /// Neutral (open / Home / End): current, ±1, then +2…+4 and −2. After Next: four ahead
    /// then one behind. After Previous: four behind then one ahead. Off-direction jobs
    /// drop out so the worker can cancel them.
    #[must_use]
    pub fn preload_item_ids(&self) -> Vec<ContentItemId> {
        let Some(index) = self.requested_index() else {
            return Vec::new();
        };
        preload_offsets(self.preload_direction)
            .iter()
            .copied()
            .filter_map(|delta| {
                let candidate = if delta == 0 {
                    Some(index)
                } else {
                    self.offset_index(index, delta)
                };
                candidate
                    .and_then(|value| self.items.get(value))
                    .map(|item| item.item_id)
            })
            .fold(Vec::new(), |mut ordered, item_id| {
                if !ordered.contains(&item_id) {
                    ordered.push(item_id);
                }
                ordered
            })
    }

    /// Current request generation. Worker results must match this to become presented.
    #[must_use]
    pub const fn request_generation(&self) -> RequestGeneration {
        self.request_generation
    }

    /// Applies a completed direct listing. Pending navigation is resolved against the new order.
    ///
    /// # Errors
    ///
    /// Returns an error when the session is closed, the listing is empty, or the opened file is
    /// absent after merging.
    pub fn apply_direct_listing(&mut self, listing: DirectFolderListing) -> Result<(), SessionError> {
        self.ensure_open()?;
        if listing.entries.is_empty() {
            return Err(SessionError::EmptyListing);
        }
        let opened_key = self
            .items
            .first()
            .map(|item| item.path_key.clone())
            .ok_or(SessionError::OpenedItemMissing)?;
        let DirectFolderListing {
            folder_path_key: _,
            entries,
        } = listing;
        let mut items: Vec<SessionItem> = entries
            .into_iter()
            .map(|entry| SessionItem {
                item_id: entry.item_id,
                source: SourceRef::SessionCapability {
                    capability_id: self.capability_id,
                },
                path_key: entry.path_key,
                file_name: entry.file_name,
            })
            .collect();
        if let Some(opened) = items.iter_mut().find(|item| item.path_key == opened_key)
            && let Some(existing) = self.items.first()
        {
            opened.item_id = existing.item_id;
        }
        let opened_index = items
            .iter()
            .position(|item| item.path_key == opened_key)
            .ok_or(SessionError::OpenedItemMissing)?;
        let target_index = resolve_listing_target(
            opened_index,
            self.pending_steps,
            items.len(),
            self.wrap_navigation,
        );
        let requested = items.get(target_index).map(|item| item.item_id);
        self.items = items;
        self.order_ready = true;
        self.pending_steps = 0;
        self.requested = requested;
        self.content_revision = self.content_revision.next();
        self.request_generation = self.request_generation.next();
        self.sequence = self.sequence.saturating_add(1);
        self.bump_context();
        Ok(())
    }

    /// Records a navigation intention. The target is computed from the requested item, not the
    /// presented one.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError::Closed`] or [`SessionError::RevisionMismatch`].
    pub fn navigate(
        &mut self,
        expected: ContentRevision,
        command: NavigateCommand,
    ) -> Result<RequestGeneration, SessionError> {
        self.ensure_open()?;
        if expected != self.content_revision {
            return Err(SessionError::RevisionMismatch);
        }
        self.preload_direction = navigation_direction(command);
        if !self.order_ready {
            self.pending_steps = match command {
                NavigateCommand::Previous => self.pending_steps.saturating_sub(1),
                NavigateCommand::Next => self.pending_steps.saturating_add(1),
                NavigateCommand::First => PENDING_FIRST,
                NavigateCommand::Last => PENDING_LAST,
            };
            self.request_generation = self.request_generation.next();
            self.sequence = self.sequence.saturating_add(1);
            return Ok(self.request_generation);
        }
        let Some(current_index) = self.requested_index() else {
            return Err(SessionError::OpenedItemMissing);
        };
        let last = self.items.len().saturating_sub(1);
        let wrap = self.wrap_navigation && last > 0;
        let next_index = match command {
            NavigateCommand::Previous if wrap && current_index == 0 => last,
            NavigateCommand::Previous => current_index.saturating_sub(1),
            NavigateCommand::Next if wrap && current_index == last => 0,
            NavigateCommand::Next => current_index.saturating_add(1).min(last),
            NavigateCommand::First => 0,
            NavigateCommand::Last => last,
        };
        self.select_index(expected, next_index)
    }

    /// Selects a photo in the currently listed order.
    ///
    /// # Errors
    /// Returns a session error for a closed, stale or unavailable listing or index.
    pub fn select_index(
        &mut self,
        expected: ContentRevision,
        index: usize,
    ) -> Result<RequestGeneration, SessionError> {
        self.ensure_open()?;
        if expected != self.content_revision {
            return Err(SessionError::RevisionMismatch);
        }
        if !self.order_ready {
            return Err(SessionError::OpenedItemMissing);
        }
        let item = self.items.get(index).ok_or(SessionError::OpenedItemMissing)?;
        self.requested = Some(item.item_id);
        self.request_generation = self.request_generation.next();
        self.sequence = self.sequence.saturating_add(1);
        Ok(self.request_generation)
    }

    /// Decides whether a completed decode may replace the presented image.
    #[must_use]
    pub fn decide_delivery(&self, item_id: ContentItemId, generation: RequestGeneration) -> DeliveryDecision {
        if self.closed {
            return DeliveryDecision::Reject;
        }
        if generation == self.request_generation && self.requested == Some(item_id) {
            return DeliveryDecision::Present;
        }
        if self.items.iter().any(|item| item.item_id == item_id) {
            return DeliveryDecision::CacheOnly;
        }
        DeliveryDecision::Reject
    }

    /// Marks an item prepared. Presentation still requires [`Self::present`].
    pub fn mark_prepared(&mut self, item_id: ContentItemId, generation: RequestGeneration) {
        if self.decide_delivery(item_id, generation) == DeliveryDecision::Present {
            self.prepared = Some(item_id);
            self.sequence = self.sequence.saturating_add(1);
        }
    }

    /// Marks the matching requested item presented. Stale generations never take over.
    pub fn present(&mut self, item_id: ContentItemId, generation: RequestGeneration) -> DeliveryDecision {
        let decision = self.decide_delivery(item_id, generation);
        if decision == DeliveryDecision::Present {
            self.prepared = Some(item_id);
            self.presented = Some(item_id);
            self.sequence = self.sequence.saturating_add(1);
        }
        decision
    }

    /// Closes the session so later results cannot mutate it.
    pub const fn close(&mut self) {
        self.closed = true;
        self.sequence = self.sequence.saturating_add(1);
    }

    /// Returns a chrome-safe snapshot.
    #[must_use]
    pub fn snapshot(&self) -> ViewerSnapshot {
        let requested_index = self.requested_index();
        let last = self.items.len().saturating_sub(1);
        let wrap = self.wrap_navigation && self.items.len() > 1;
        let can_previous = self.order_ready && requested_index.is_some_and(|index| wrap || index > 0);
        let can_next = self.order_ready && requested_index.is_some_and(|index| wrap || index < last);
        let loading = if self.closed {
            LoadingState::Error
        } else if !self.order_ready {
            LoadingState::Enumerating
        } else if self.presented != self.requested {
            LoadingState::Preparing
        } else {
            LoadingState::Ready
        };
        ViewerSnapshot {
            session_id: self.id.to_string(),
            content_revision: self.content_revision.get(),
            sequence: self.sequence,
            context_kind: match self.context {
                ContentContext::FolderSession { .. } => "folder".to_owned(),
                ContentContext::SourceQuery { .. } => "sources".to_owned(),
                ContentContext::ExplicitSelection { .. } => "selection".to_owned(),
                ContentContext::Board { .. } => "board".to_owned(),
            },
            mode: self.mode,
            requested_item_id: self.requested.map(|item| item.to_string()),
            presented_item_id: self.presented.map(|item| item.to_string()),
            total: self
                .order_ready
                .then_some(u64::try_from(self.items.len()).unwrap_or(u64::MAX)),
            index: if self.order_ready {
                requested_index.and_then(one_based_index)
            } else {
                None
            },
            order_ready: self.order_ready,
            can_previous,
            can_next,
            loading,
        }
    }

    fn requested_index(&self) -> Option<usize> {
        let requested = self.requested?;
        self.items.iter().position(|item| item.item_id == requested)
    }

    fn offset_index(&self, index: usize, delta: isize) -> Option<usize> {
        offset_index(index, delta, self.items.len(), self.wrap_navigation)
    }

    const fn ensure_open(&self) -> Result<(), SessionError> {
        if self.closed {
            Err(SessionError::Closed)
        } else {
            Ok(())
        }
    }

    const fn bump_context(&mut self) {
        self.context = ContentContext::FolderSession { session_id: self.id };
    }
}

const PENDING_FIRST: i64 = i64::MIN / 2;
const PENDING_LAST: i64 = i64::MAX / 2;

fn one_based_index(index: usize) -> Option<u64> {
    u64::try_from(index.saturating_add(1)).ok()
}

const fn navigation_direction(command: NavigateCommand) -> i8 {
    match command {
        NavigateCommand::Next | NavigateCommand::Last => 1,
        NavigateCommand::Previous | NavigateCommand::First => -1,
    }
}

/// Offsets relative to the requested index. 0 is the current photo and is always first.
#[must_use]
pub const fn preload_offsets(direction: i8) -> &'static [isize] {
    match direction {
        1..=i8::MAX => &[0, 1, 2, 3, 4, -1],
        i8::MIN..=-1 => &[0, -1, -2, -3, -4, 1],
        0 => &[0, 1, -1, 2, 3, 4, -2],
    }
}

fn offset_index(index: usize, delta: isize, len: usize, wrap: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if wrap {
        let len_i = i128::try_from(len).ok()?;
        let raw = i128::try_from(index).ok()? + i128::try_from(delta).ok()?;
        usize::try_from(raw.rem_euclid(len_i)).ok()
    } else {
        let candidate = isize::try_from(index).ok()?.checked_add(delta)?;
        usize::try_from(candidate).ok().filter(|value| *value < len)
    }
}

fn resolve_listing_target(opened_index: usize, pending_steps: i64, len: usize, wrap: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let last = len.saturating_sub(1);
    if pending_steps <= PENDING_FIRST {
        return 0;
    }
    if pending_steps >= PENDING_LAST {
        return last;
    }
    let opened = i64::try_from(opened_index).unwrap_or(0);
    if wrap && len > 1 {
        let len_i = i64::try_from(len).unwrap_or(1);
        usize::try_from(opened.saturating_add(pending_steps).rem_euclid(len_i)).unwrap_or(0)
    } else {
        let last_i = i64::try_from(last).unwrap_or(i64::MAX);
        usize::try_from(opened.saturating_add(pending_steps).clamp(0, last_i)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use atlas_native_path_key::NativePathKey;
    use std::path::Path;

    use super::{
        DeliveryDecision, LoadingState, NavigateCommand, SessionError, SessionItem, ViewerSession,
        preload_offsets,
    };
    use crate::enumerate::{EnumerationCancellation, enumerate_direct_siblings};
    use crate::ids::{ContentItemId, SourceCapabilityId, SourceRef};

    fn item(name: &str) -> Result<SessionItem, atlas_native_path_key::NativePathKeyError> {
        let relative = NativePathKey::from_relative_path(Path::new(name))?;
        Ok(SessionItem {
            item_id: ContentItemId::new(),
            source: SourceRef::SessionCapability {
                capability_id: SourceCapabilityId::new(),
            },
            path_key: relative,
            file_name: name.as_bytes().to_vec(),
        })
    }

    fn listing_from_names(names: &[&str], opened: &str) -> Result<crate::DirectFolderListing, SessionError> {
        let entries = names
            .iter()
            .map(|name| {
                Ok(crate::FolderEntry {
                    item_id: ContentItemId::new(),
                    path_key: NativePathKey::from_relative_path(Path::new(name))
                        .map_err(|_| SessionError::OpenedItemMissing)?,
                    file_name: name.as_bytes().to_vec(),
                    opened: *name == opened,
                })
            })
            .collect::<Result<Vec<_>, SessionError>>()?;
        Ok(crate::DirectFolderListing {
            folder_path_key: NativePathKey::from_relative_path(Path::new("folder"))
                .map_err(|_| SessionError::OpenedItemMissing)?,
            entries,
        })
    }

    #[test]
    fn late_result_cannot_replace_a_newer_request() -> Result<(), SessionError> {
        let first = item("a.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let capability = SourceCapabilityId::new();
        let mut session = ViewerSession::open_file(first.clone(), capability);
        session.apply_direct_listing(listing_from_names(&["a.jpg", "b.jpg", "c.jpg"], "a.jpg")?)?;
        let generation_a = session.request_generation();
        session.navigate(session.content_revision(), NavigateCommand::Next)?;
        let generation_b = session.request_generation();
        assert_eq!(
            session.decide_delivery(first.item_id, generation_a),
            DeliveryDecision::CacheOnly
        );
        let b_id = session.requested.ok_or(SessionError::OpenedItemMissing)?;
        assert_eq!(session.present(b_id, generation_b), DeliveryDecision::Present);
        assert_eq!(
            session.decide_delivery(first.item_id, generation_a),
            DeliveryDecision::CacheOnly
        );
        assert_eq!(session.snapshot().presented_item_id, Some(b_id.to_string()));
        Ok(())
    }

    #[test]
    fn one_hundred_next_presses_use_the_intention_not_the_presented_item() -> Result<(), SessionError> {
        let names: Vec<String> = (0..120).map(|index| format!("{index}.jpg")).collect();
        let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let first = item("0.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first, SourceCapabilityId::new());
        session.apply_direct_listing(listing_from_names(&name_refs, "0.jpg")?)?;
        let revision = session.content_revision();
        for _ in 0..100 {
            session.navigate(revision, NavigateCommand::Next)?;
        }
        assert_eq!(
            session.snapshot().requested_item_id,
            session.items.get(100).map(|item| item.item_id.to_string())
        );
        session.navigate(revision, NavigateCommand::Last)?;
        assert!(!session.snapshot().can_next);
        assert!(session.snapshot().can_previous);
        Ok(())
    }

    #[test]
    fn close_rejects_late_updates_from_a_previous_session() -> Result<(), SessionError> {
        let first = item("a.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first.clone(), SourceCapabilityId::new());
        let generation = session.request_generation();
        session.close();
        assert_eq!(
            session.decide_delivery(first.item_id, generation),
            DeliveryDecision::Reject
        );
        assert!(matches!(
            session.navigate(session.content_revision(), NavigateCommand::Next),
            Err(SessionError::Closed)
        ));
        Ok(())
    }

    #[test]
    fn snapshot_keeps_unknown_totals_none_while_enumerating() -> Result<(), SessionError> {
        let first = item("a.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let session = ViewerSession::open_file(first, SourceCapabilityId::new());
        let snapshot = session.snapshot();
        assert!(!snapshot.order_ready);
        assert_eq!(snapshot.total, None);
        assert_eq!(snapshot.loading, LoadingState::Enumerating);
        assert_eq!(snapshot.context_kind, "folder");
        Ok(())
    }

    #[test]
    fn filesystem_listing_feeds_the_session_order() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let root_path = root.path().canonicalize()?;
        std::fs::write(root_path.join("2.jpg"), b"x")?;
        std::fs::write(root_path.join("10.jpg"), b"x")?;
        std::fs::create_dir(root_path.join("nested"))?;
        std::fs::write(root_path.join("nested").join("hidden.jpg"), b"x")?;
        let opened = root_path.join("2.jpg");
        let listing = enumerate_direct_siblings(&opened, false, &EnumerationCancellation::default())?;
        let opened_item = SessionItem {
            item_id: ContentItemId::new(),
            source: SourceRef::SessionCapability {
                capability_id: SourceCapabilityId::new(),
            },
            path_key: atlas_native_path_key::NativePathKey::from_absolute_path(&opened)?,
            file_name: b"2.jpg".to_vec(),
        };
        let mut session = ViewerSession::open_file(opened_item, SourceCapabilityId::new());
        session.apply_direct_listing(listing)?;
        let snapshot = session.snapshot();
        assert_eq!(snapshot.total, Some(2));
        assert!(snapshot.can_next);
        assert!(!snapshot.can_previous);
        let preload = session.preload_item_ids();
        assert_eq!(preload.len(), 2);
        assert_eq!(
            preload[0],
            session
                .requested_item_id()
                .ok_or(SessionError::OpenedItemMissing)?
        );
        Ok(())
    }

    #[test]
    fn preload_offsets_bias_the_window_toward_the_last_move() {
        assert_eq!(preload_offsets(0), &[0, 1, -1, 2, 3, 4, -2]);
        assert_eq!(preload_offsets(1), &[0, 1, 2, 3, 4, -1]);
        assert_eq!(preload_offsets(-1), &[0, -1, -2, -3, -4, 1]);
    }

    #[test]
    fn preload_window_is_current_then_neighbors_then_lookahead() -> Result<(), SessionError> {
        let names: Vec<String> = (0..8).map(|index| format!("{index}.jpg")).collect();
        let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let first = item("3.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first, SourceCapabilityId::new());
        session.apply_direct_listing(listing_from_names(&name_refs, "3.jpg")?)?;
        let ids: Vec<ContentItemId> = session.items().iter().map(|item| item.item_id).collect();
        assert_eq!(
            session.preload_item_ids(),
            vec![ids[3], ids[4], ids[2], ids[5], ids[6], ids[7], ids[1]]
        );
        let revision = session.content_revision();
        session.navigate(revision, NavigateCommand::Next)?;
        assert_eq!(
            session.preload_item_ids(),
            vec![ids[4], ids[5], ids[6], ids[7], ids[3]]
        );
        session.navigate(revision, NavigateCommand::Previous)?;
        session.navigate(revision, NavigateCommand::Previous)?;
        assert_eq!(session.preload_item_ids(), vec![ids[2], ids[1], ids[0], ids[3]]);
        Ok(())
    }

    #[test]
    fn wrap_off_clamps_at_the_folder_edges() -> Result<(), SessionError> {
        let first = item("a.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first, SourceCapabilityId::new());
        session.apply_direct_listing(listing_from_names(&["a.jpg", "b.jpg", "c.jpg"], "a.jpg")?)?;
        let revision = session.content_revision();
        session.navigate(revision, NavigateCommand::Last)?;
        let last_id = session.requested.ok_or(SessionError::OpenedItemMissing)?;
        session.navigate(revision, NavigateCommand::Next)?;
        assert_eq!(session.requested, Some(last_id));
        assert!(!session.snapshot().can_next);
        assert!(session.snapshot().can_previous);
        assert_eq!(session.snapshot().index, Some(3));
        session.navigate(revision, NavigateCommand::First)?;
        let first_id = session.requested.ok_or(SessionError::OpenedItemMissing)?;
        session.navigate(revision, NavigateCommand::Previous)?;
        assert_eq!(session.requested, Some(first_id));
        assert!(!session.snapshot().can_previous);
        assert_eq!(session.snapshot().index, Some(1));
        Ok(())
    }

    #[test]
    fn wrap_on_cycles_last_to_first_and_first_to_last() -> Result<(), SessionError> {
        let first = item("a.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first, SourceCapabilityId::new());
        session.apply_direct_listing(listing_from_names(&["a.jpg", "b.jpg", "c.jpg"], "a.jpg")?)?;
        session.set_wrap_navigation(true);
        let revision = session.content_revision();
        let ids: Vec<ContentItemId> = session.items().iter().map(|item| item.item_id).collect();
        session.navigate(revision, NavigateCommand::Last)?;
        assert!(session.snapshot().can_next);
        assert!(session.snapshot().can_previous);
        session.navigate(revision, NavigateCommand::Next)?;
        assert_eq!(session.requested, Some(ids[0]));
        assert_eq!(session.snapshot().index, Some(1));
        session.navigate(revision, NavigateCommand::Previous)?;
        assert_eq!(session.requested, Some(ids[2]));
        assert_eq!(session.snapshot().index, Some(3));
        session.navigate(revision, NavigateCommand::First)?;
        assert_eq!(session.requested, Some(ids[0]));
        session.navigate(revision, NavigateCommand::Last)?;
        assert_eq!(session.requested, Some(ids[2]));
        Ok(())
    }

    #[test]
    fn wrap_does_not_cycle_a_single_item() -> Result<(), SessionError> {
        let first = item("solo.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first, SourceCapabilityId::new());
        session.apply_direct_listing(listing_from_names(&["solo.jpg"], "solo.jpg")?)?;
        session.set_wrap_navigation(true);
        let snapshot = session.snapshot();
        assert!(!snapshot.can_previous);
        assert!(!snapshot.can_next);
        assert_eq!(snapshot.index, Some(1));
        assert_eq!(snapshot.total, Some(1));
        Ok(())
    }

    #[test]
    fn wrap_pending_steps_modulo_the_listing_when_it_arrives() -> Result<(), SessionError> {
        let first = item("a.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first, SourceCapabilityId::new());
        session.set_wrap_navigation(true);
        let revision = session.content_revision();
        session.navigate(revision, NavigateCommand::Next)?;
        session.navigate(revision, NavigateCommand::Next)?;
        session.navigate(revision, NavigateCommand::Next)?;
        session.apply_direct_listing(listing_from_names(&["a.jpg", "b.jpg", "c.jpg"], "a.jpg")?)?;
        assert_eq!(session.snapshot().index, Some(1));
        Ok(())
    }

    #[test]
    fn pending_first_and_last_ignore_wrap() -> Result<(), SessionError> {
        let first = item("b.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first, SourceCapabilityId::new());
        session.set_wrap_navigation(true);
        let revision = session.content_revision();
        session.navigate(revision, NavigateCommand::Next)?;
        session.navigate(revision, NavigateCommand::First)?;
        session.apply_direct_listing(listing_from_names(&["a.jpg", "b.jpg", "c.jpg"], "b.jpg")?)?;
        assert_eq!(session.snapshot().index, Some(1));

        let first = item("b.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first, SourceCapabilityId::new());
        session.set_wrap_navigation(true);
        let revision = session.content_revision();
        session.navigate(revision, NavigateCommand::Previous)?;
        session.navigate(revision, NavigateCommand::Last)?;
        session.apply_direct_listing(listing_from_names(&["a.jpg", "b.jpg", "c.jpg"], "b.jpg")?)?;
        assert_eq!(session.snapshot().index, Some(3));
        Ok(())
    }

    #[test]
    fn wrap_preload_includes_neighbors_across_the_folder_edge() -> Result<(), SessionError> {
        let names: Vec<String> = (0..8).map(|index| format!("{index}.jpg")).collect();
        let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let first = item("0.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let mut session = ViewerSession::open_file(first, SourceCapabilityId::new());
        session.apply_direct_listing(listing_from_names(&name_refs, "0.jpg")?)?;
        session.set_wrap_navigation(true);
        let ids: Vec<ContentItemId> = session.items().iter().map(|item| item.item_id).collect();
        assert_eq!(
            session.preload_item_ids(),
            vec![ids[0], ids[1], ids[7], ids[2], ids[3], ids[4], ids[6]]
        );
        Ok(())
    }

    #[test]
    fn snapshot_index_stays_none_while_enumerating() -> Result<(), SessionError> {
        let first = item("a.jpg").map_err(|_| SessionError::OpenedItemMissing)?;
        let session = ViewerSession::open_file(first, SourceCapabilityId::new());
        assert_eq!(session.snapshot().index, None);
        assert_eq!(session.snapshot().total, None);
        Ok(())
    }
}
