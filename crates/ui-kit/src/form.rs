//! Form controls with mandatory accessible names: switches and sliders.

use gpui_kit::component::slider::{Slider as ComponentSlider, SliderState};
use gpui_kit::component::switch::Switch as ComponentSwitch;
use gpui_kit::{AnyElement, App, AppContext as _, ElementId, Entity, IntoElement, SharedString, Window};

/// An on/off switch whose visible label is its accessible name. Built with [`switch`].
#[must_use = "a switch does nothing until it is added to an element tree"]
pub struct Switch {
    inner: ComponentSwitch,
}

/// A switch in state `checked`. Assistive technology announces it with its state.
pub fn switch(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Switch {
    let label = label.into();
    Switch {
        inner: ComponentSwitch::new(id)
            .label(label.clone())
            .accessibility_label(label)
            .checked(checked),
    }
}

impl Switch {
    /// Called with the new state when the switch is toggled.
    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self
            .inner
            .on_click(move |checked: &bool, window, cx| handler(*checked, window, cx));
        self
    }
}

impl IntoElement for Switch {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        self.inner.into_any_element()
    }
}

/// The value and range of a slider. Create it once and keep it in the owning view.
#[derive(Clone)]
pub struct SliderModel {
    inner: Entity<SliderState>,
}

impl SliderModel {
    pub fn new(min: f32, max: f32, step: f32, value: f32, cx: &mut App) -> Self {
        Self {
            inner: cx.new(|_| {
                SliderState::new()
                    .min(min)
                    .max(max)
                    .step(step)
                    .default_value(value)
            }),
        }
    }

    #[must_use]
    pub fn value(&self, cx: &App) -> f32 {
        self.inner.read(cx).value().start()
    }
}

/// A horizontal slider over `model`, named `label` for assistive technology.
#[must_use]
pub fn slider(label: impl Into<SharedString>, model: &SliderModel) -> AnyElement {
    ComponentSlider::new(&model.inner)
        .accessibility_label(label)
        .into_any_element()
}
