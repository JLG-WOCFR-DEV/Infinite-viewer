//! Accessible text. A plain string child is drawn but has no accessibility node, so screen readers (`VoiceOver`,
//! Narrator, Orca) skip it (phase 0 chrome spike, gap 2). Visible text goes through these helpers instead
//! (AGENTS.md, v2).

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::panic::Location;

use gpui_kit::{ElementId, SharedString, Text};

/// Text with an accessibility node (`Role::Label`). Its ID derives from the call site, like GPUI's `text!`: give
/// texts rendered in a loop distinct IDs with [`text_with_id`].
#[must_use]
#[track_caller]
pub fn text(content: impl Into<SharedString>) -> Text {
    let location = Location::caller();
    let mut hasher = DefaultHasher::new();
    (location.file(), location.line(), location.column()).hash(&mut hasher);
    Text::new(ElementId::Integer(hasher.finish()), content.into())
}

/// Text with an accessibility node and an explicit ID: a public test contract, like `data-testid` in V1.
#[must_use]
pub fn text_with_id(id: impl Into<ElementId>, content: impl Into<SharedString>) -> Text {
    Text::new(id.into(), content.into())
}

/// Text that assistive technology must not announce, for purely decorative glyphs. Use sparingly.
#[must_use]
pub const fn decorative_text(content: SharedString) -> Text {
    Text::new_inaccessible(content)
}
