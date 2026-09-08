use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! uuid_id {
    ($name:ident, $doc:expr) => {
        #[doc = $doc]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub struct $name(Uuid);

        impl $name {
            /// Creates a fresh random identity.
            #[must_use]
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            /// Wraps an existing UUID.
            #[must_use]
            pub const fn from_uuid(value: Uuid) -> Self {
                Self(value)
            }

            /// Returns the inner UUID.
            #[must_use]
            pub const fn as_uuid(self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(formatter)
            }
        }
    };
}

uuid_id!(
    SessionId,
    "Opaque identifier of a viewer session. Never a filesystem path."
);
uuid_id!(
    ContentItemId,
    "Navigable item inside a content context. Distinct from a media resource or board node."
);
uuid_id!(
    MediaResourceId,
    "Decodable media resource used to reuse validated previews and textures."
);
uuid_id!(
    SourceCapabilityId,
    "Private native capability that resolves a file or folder. Never a WebView-supplied path."
);
uuid_id!(
    BoardNodeId,
    "Independent occurrence of a media item inside a board document."
);
uuid_id!(QueryId, "Identifier of an explicit multi-source query.");
uuid_id!(SelectionId, "Identifier of an explicit multi-file selection.");

/// Monotonic content revision for a session. Navigation commands must supply the expected value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub struct ContentRevision(u64);

impl ContentRevision {
    /// Creates revision `0`.
    #[must_use]
    pub const fn zero() -> Self {
        Self(0)
    }

    /// Reconstructs a revision received from a chrome snapshot.
    #[must_use]
    pub const fn from_raw(value: u64) -> Self {
        Self(value)
    }

    /// Returns the integer value.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Returns the next revision.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Identifies a presentation request. Stale worker results must carry a matching generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RequestGeneration(u64);

impl RequestGeneration {
    /// Creates generation `0`.
    #[must_use]
    pub const fn zero() -> Self {
        Self(0)
    }

    /// Returns the integer value.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Returns the next generation.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Durable or session-scoped source identity. A temporary open is never a fake catalogue row.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SourceRef {
    /// Catalogue location already persisted.
    CatalogLocation { location_id: Uuid },
    /// Temporary native capability that never implies a `SQLite` location.
    SessionCapability { capability_id: SourceCapabilityId },
}

/// Content context independent of visible layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContentContext {
    /// Direct children of one opened folder.
    FolderSession { session_id: SessionId },
    /// One or more chosen sources with an explicit query.
    SourceQuery { query_id: QueryId },
    /// Explicit file set; neighbours of those files are not implied.
    ExplicitSelection { selection_id: SelectionId },
    /// Board occurrences with their own navigation order.
    Board { board_id: Uuid },
}

/// Visible product mode. Compare remains a sub-path of Photo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewMode {
    Photo,
    Grid,
    Moodboard,
}

#[cfg(test)]
mod tests {
    use super::{ContentContext, SessionId, SourceRef};

    #[test]
    fn session_and_capability_identities_are_not_paths() {
        let left = SessionId::new();
        let right = SessionId::new();
        assert_ne!(left, right);
        assert!(!left.to_string().contains('/'));
        let capability = SourceRef::SessionCapability {
            capability_id: super::SourceCapabilityId::new(),
        };
        assert!(matches!(capability, SourceRef::SessionCapability { .. }));
        let context = ContentContext::FolderSession { session_id: left };
        assert!(matches!(context, ContentContext::FolderSession { .. }));
    }
}
