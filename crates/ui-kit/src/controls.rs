//! Controls that cannot be built without an accessible name. They wrap GPUI Component's button so its types stay
//! out of application signatures (ADR 0035).

use gpui_kit::component::button::{Button as ComponentButton, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{AnyElement, App, ClickEvent, ElementId, IntoElement, SharedString, Window};

/// Visual weight of a button. Pastel yellow is never a button colour: it marks the active or toggled-on state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonStyle {
    /// Neutral bordered button.
    #[default]
    Standard,
    /// The single most important action of a surface: neutral, high contrast.
    Primary,
    /// Toolbar and inline actions: no background until hovered.
    Quiet,
}

/// A push or toggle button. Built with [`button`] or [`toggle_button`].
#[must_use = "a button does nothing until it is added to an element tree"]
pub struct Button {
    inner: ComponentButton,
}

/// A button with a visible label, which is also its accessible name.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button {
        inner: ComponentButton::new(id)
            .label(label.clone())
            .accessibility_label(label),
    }
}

/// A button whose visible content is not text (an icon or glyph). `accessible_label` names it for assistive
/// technology and becomes its tooltip.
pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: impl Into<SharedString>,
    accessible_label: impl Into<SharedString>,
) -> Button {
    let accessible_label = accessible_label.into();
    Button {
        inner: ComponentButton::new(id)
            .label(glyph)
            .accessibility_label(accessible_label.clone())
            .tooltip(accessible_label),
    }
}

/// A two-state button. Assistive technology announces it as a toggle with its on/off state.
pub fn toggle_button(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Button {
    let mut toggle = button(id, label);
    toggle.inner = toggle.inner.toggled(on).selected(on);
    toggle
}

impl Button {
    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.inner = match style {
            ButtonStyle::Standard => self.inner.outline(),
            ButtonStyle::Primary => self.inner.primary(),
            ButtonStyle::Quiet => self.inner.ghost(),
        };
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_click(handler);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.inner = self.inner.disabled(disabled);
        self
    }

    /// Compact density, for toolbars.
    pub fn compact(mut self) -> Self {
        self.inner = self.inner.small().compact();
        self
    }

    /// Additional description announced after the name, shown as a tooltip.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.inner = self.inner.tooltip(tooltip);
        self
    }

    /// The shortcut that triggers the same action, announced by assistive technology.
    pub fn shortcut_hint(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.inner = self.inner.tooltip(shortcut);
        self
    }
}

impl IntoElement for Button {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        self.inner.into_any_element()
    }
}
