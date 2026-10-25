//! Single-line text fields. A field cannot be built without an accessible name, and its state hides GPUI
//! Component's input types from application signatures (ADR 0035).
//!
//! Known gap (phase 0 chrome spike, gap 3): GPUI Component gives the accessibility node to the field's frame, while
//! keyboard focus lands on the inner text element, which has none. `VoiceOver` then reports the window as focused.
//! The fix belongs upstream; the macOS `--dump-ax` probe (lot P1.8) is the only check that sees it, because the
//! headless test platform builds no `AccessKit` tree.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, ElementInputHandler, Entity, FocusHandle,
    Focusable as _, IntoElement, Pixels, SharedString, Subscription, Window,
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
}

impl TextFieldState {
    /// An empty field. `placeholder` is shown while it is empty; Escape clears it.
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        Self {
            inner: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .clean_on_escape()
            }),
        }
    }

    /// A field holding `value`.
    pub fn with_value(value: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let value = value.into();
        Self {
            inner: cx.new(|cx| InputState::new(window, cx).default_value(value)),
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
#[must_use = "a field does nothing until it is added to an element tree"]
pub struct TextField {
    inner: Input,
}

/// A text field over `state`. `id` is a test contract; `label` is its accessible name, announced even while a
/// placeholder or a value is shown.
pub fn text_field(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    state: &TextFieldState,
) -> TextField {
    TextField {
        inner: Input::new(&state.inner).id(id).aria_label(label),
    }
}

impl TextField {
    /// Compact density, for toolbars.
    pub fn compact(mut self) -> Self {
        self.inner = self.inner.small();
        self
    }

    /// Shows a clear button while the field has text.
    pub fn clearable(mut self) -> Self {
        self.inner = self.inner.cleanable(true);
        self
    }
}

impl IntoElement for TextField {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        self.inner.into_any_element()
    }
}
