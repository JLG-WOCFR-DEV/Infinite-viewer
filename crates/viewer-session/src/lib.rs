//! Pure viewer session: identities, natural order, navigation, and direct-folder enumeration.
//!
//! This crate has no camera, renderer, React, or catalogue dependency. Temporary filesystem
//! sessions resolve native paths without inventing catalogue location keys.

mod enumerate;
mod ids;
mod order;
mod session;

pub use enumerate::{
    DirectFolderListing, EnumerateError, EnumerationCancellation, FolderEntry, enumerate_direct_folder,
    enumerate_direct_siblings, image_candidate_media_type, path_is_image_candidate,
};
pub use ids::{
    BoardNodeId, ContentContext, ContentItemId, ContentRevision, MediaResourceId, QueryId, RequestGeneration,
    SelectionId, SessionId, SourceCapabilityId, SourceRef, ViewMode,
};
pub use order::{NATURAL_ORDER_POLICY_VERSION, cmp_natural_file_names};
pub use session::{
    DeliveryDecision, LoadingState, NavigateCommand, SessionError, SessionItem, ViewerSession,
    ViewerSnapshot, preload_offsets,
};
