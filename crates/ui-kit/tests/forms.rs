//! Form controls (phase 0 chrome spike, tests 6 and 7): switches and sliders expose their name and state, and a
//! text field accepts dead keys and IME composition through the platform text-input protocol.

#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use gpui_kit::prelude::*;
use gpui_kit::test::{TestInput, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Context, IntoElement, Render, Role, TestAppContext, Window, div};
use ui_kit::{SliderModel, TextFieldState, slider, switch, text_field};

struct Inspector {
    pixel_grid: bool,
    rating: SliderModel,
    exposure: SliderModel,
    note: TextFieldState,
}

impl Render for Inspector {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let inspector = cx.entity();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .w_64()
            .child(
                switch("inspector-grid", "Grille de pixels", self.pixel_grid).on_change(
                    move |checked, _, cx| {
                        inspector.update(cx, |inspector, cx| {
                            inspector.pixel_grid = checked;
                            cx.notify();
                        });
                    },
                ),
            )
            .child(slider("Note en étoiles", &self.rating))
            .child(slider("Exposition", &self.exposure))
            .child(text_field("inspector-note", "Note", &self.note))
    }
}

fn open(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<Inspector>) {
    support::open(cx, |window, cx| Inspector {
        pixel_grid: false,
        rating: SliderModel::new(0.0, 5.0, 1.0, 3.0, cx),
        exposure: SliderModel::new(-3.0, 3.0, 0.1, 0.0, cx),
        note: TextFieldState::new("Note (accents, 日本語…)", window, cx),
    })
}

#[gpui_kit::test]
fn switches_and_sliders_expose_name_and_state(cx: &mut TestAppContext) {
    let (window, inspector) = open(cx);
    let checked = cx.update_window(window, |_, window, cx| {
        assert_eq!(window.find("inspector-grid").checked(), Some(false));
        assert_eq!(window.find("inspector-grid").label(), Some("Grille de pixels"));
        window.click("inspector-grid", cx);
        assert_eq!(window.find_all_by_role(Role::Slider).len(), 2);
        assert_eq!(window.find_by_label("Note en étoiles").role(), Some(Role::Slider));
        assert_eq!(window.find_by_label("Exposition").role(), Some(Role::Slider));
    });
    assert!(checked.is_ok());
    support::draw(cx, window);
    inspector.read_with(cx, |inspector, cx| {
        assert!(inspector.pixel_grid);
        assert!((inspector.rating.value(cx) - 3.0).abs() < f32::EPSILON);
    });
    let toggled = cx.update_window(window, |_, window, _| window.find("inspector-grid").checked());
    assert_eq!(toggled.ok().flatten(), Some(true));
}

#[gpui_kit::test]
fn dead_keys_and_ime_composition_reach_the_field(cx: &mut TestAppContext) {
    let (window, inspector) = open(cx);
    let composed = cx.update_window(window, |_, window, cx| {
        window.click("inspector-note", cx);
        let note = inspector.read(cx).note.clone();
        assert_eq!(window.find("inspector-note").label(), Some("Note"));
        assert_eq!(window.find("inspector-note").role(), Some(Role::TextInput));
        let handler = note.input_handler(window.find("inspector-note").bounds());
        let mut input = TestInput::new(handler, window);
        // Dead key: Option-E shows a marked "´", the next key commits "é".
        input.compose_text(None, "´", Some(1..1), cx);
        assert_eq!(input.marked_text_range(cx), Some(0..1));
        input.commit_text("é", cx);
        assert_eq!(input.marked_text_range(cx), None);
        // Japanese (Kotoeri romaji): marked kana, then the chosen candidate.
        input.compose_text(None, "にほん", Some(3..3), cx);
        assert_eq!(input.marked_text_range(cx), Some(1..4));
        input.compose_text(None, "日本", Some(2..2), cx);
        input.commit_text("日本", cx);
        drop(input);
        assert_eq!(window.find("inspector-note").value(), Some("é日本"));
        note.value(cx)
    });
    assert_eq!(composed.ok().as_deref(), Some("é日本"));
}
