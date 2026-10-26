//! Single-line text fields. A field cannot be built without an accessible name, and its state hides GPUI
//! Component's input types from application signatures (ADR 0035).
//!
//! GPUI announces as focused the accessibility node of the element that tracks the focused handle. GPUI Component
//! gives its node to the field's frame, which tracks a handle of its own, while keyboard focus lands on the inner
//! editor, which has no node: `VoiceOver` announced the window (phase 0 chrome spike, gap 3). Here the field is a
//! container that owns the node (role, name, value, placeholder, `Focus` and `SetValue` actions) and tracks the
//! editor's handle; GPUI Component's frame is presentational. The macOS `--dump-ax-focus` walk checks it: the
//! headless test layer reads a frame's focus from its descendants and cannot see the gap.

use gpui_kit::TestSupportExt as _;
use gpui_kit::base::RoleOverride;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::gpui::accesskit::ActionData;
use gpui_kit::prelude::*;
use gpui_kit::{
    AccessibleAction, App, Bounds, Context, ElementId, ElementInputHandler, Entity, FocusHandle,
    Focusable as _, IntoElement, Pixels, Role, SharedString, Subscription, Window, div,
};

/// What happened to a field, for its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    /// The text changed.
    Changed,
    /// Return was pressed.
    Submitted,
    Focused,
    Blurred,
}

/// Text, selection and IME composition of one field. Create it once and keep it in the owning view.
#[derive(Clone)]
pub struct TextFieldState {
    inner: Entity<InputState>,
    placeholder: Option<SharedString>,
}

impl TextFieldState {
    /// An empty field. `placeholder` is shown while it is empty; Escape clears it.
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        Self {
            inner: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder.clone())
                    .clean_on_escape()
            }),
            placeholder: Some(placeholder).filter(|placeholder| !placeholder.is_empty()),
        }
    }

    /// A field holding `value`.
    pub fn with_value(value: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let value = value.into();
        Self {
            inner: cx.new(|cx| InputState::new(window, cx).default_value(value)),
            placeholder: None,
        }
    }

    #[must_use]
    pub fn value(&self, cx: &App) -> SharedString {
        self.inner.read(cx).value()
    }

    pub fn set_value(&self, value: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        let value = value.into();
        self.inner
            .update(cx, |state, cx| state.set_value(value, window, cx));
    }

    /// Moves keyboard focus into the field.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.inner.update(cx, |state, cx| state.focus(window, cx));
    }

    #[must_use]
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.inner.read(cx).focus_handle(cx)
    }

    /// Calls `on_event` on the owning view for every [`TextFieldEvent`]. Keep the subscription in the view.
    pub fn subscribe<V: 'static>(
        &self,
        window: &Window,
        cx: &mut Context<'_, V>,
        on_event: impl Fn(&mut V, TextFieldEvent, &mut Window, &mut Context<'_, V>) + 'static,
    ) -> Subscription {
        cx.subscribe_in(
            &self.inner,
            window,
            move |view, _, event: &InputEvent, window, cx| {
                let event = match event {
                    InputEvent::Change => TextFieldEvent::Changed,
                    InputEvent::PressEnter { .. } => TextFieldEvent::Submitted,
                    InputEvent::Focus => TextFieldEvent::Focused,
                    InputEvent::Blur => TextFieldEvent::Blurred,
                };
                on_event(view, event, window, cx);
            },
        )
    }

    /// The platform text-input handler of the field, for IME tests that drive composition directly.
    #[doc(hidden)]
    #[must_use]
    pub fn input_handler(&self, bounds: Bounds<Pixels>) -> ElementInputHandler<InputState> {
        ElementInputHandler::new(bounds, self.inner.clone())
    }
}

/// A single-line text field. Built with [`text_field`].
#[derive(IntoElement)]
#[must_use = "a field does nothing until it is added to an element tree"]
pub struct TextField {
    id: ElementId,
    label: SharedString,
    state: TextFieldState,
    compact: bool,
    clearable: bool,
}

/// A text field over `state`. `id` is a test contract; `label` is its accessible name, announced even while a
/// placeholder or a value is shown.
pub fn text_field(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    state: &TextFieldState,
) -> TextField {
    TextField {
        id: id.into(),
        label: label.into(),
        state: state.clone(),
        compact: false,
        clearable: false,
    }
}

impl TextField {
    /// Compact density, for toolbars.
    pub const fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// Shows a clear button while the field has text.
    pub const fn clearable(mut self) -> Self {
        self.clearable = true;
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut input = Input::new(&self.state.inner).role(RoleOverride::Presentational);
        if self.compact {
            input = input.small();
        }
        if self.clearable {
            input = input.cleanable(true);
        }
        let (on_focus, on_set_value) = (self.state.clone(), self.state.clone());
        div()
            .id(self.id)
            .role(Role::TextInput)
            .aria_label(self.label)
            .aria_value(self.state.value(cx))
            .when_some(self.state.placeholder.clone(), |this, placeholder| {
                this.aria_placeholder(placeholder)
            })
            .track_focus(&self.state.focus_handle(cx))
            .on_a11y_action(AccessibleAction::Focus, move |_, window, cx| {
                on_focus.focus(window, cx);
            })
            .on_a11y_action(AccessibleAction::SetValue, move |data, window, cx| {
                if let Some(ActionData::Value(value)) = data {
                    on_set_value.set_value(value.to_string(), window, cx);
                }
            })
            .child(input)
            .test_support()
    }
}
