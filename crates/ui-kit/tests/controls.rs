//! Accessible constructors: every control carries its name, toggles report their state, and text has an
//! accessibility identity.

#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Context, IntoElement, Render, TestAppContext, Window, div};
use ui_kit::{ButtonStyle, button, icon_button, text, text_with_id, toggle_button};

struct Toolbar {
    clicks: Rc<Cell<u32>>,
    grid: bool,
}

impl Render for Toolbar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let clicks = self.clicks.clone();
        div()
            .flex()
            .gap_2()
            .child(
                button("validate", "Valider")
                    .style(ButtonStyle::Primary)
                    .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
            )
            .child(icon_button("palette", "⌘", "Palette de commandes").style(ButtonStyle::Quiet))
            .child(
                toggle_button("grid", "Grille", self.grid)
                    .compact()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.grid = !this.grid;
                        cx.notify();
                    })),
            )
            .child(button("disabled", "Indisponible").disabled(true))
            .child(text_with_id("count", "12 images"))
    }
}

#[gpui_kit::test]
fn controls_expose_names_and_toggle_state(cx: &mut TestAppContext) {
    let clicks = Rc::new(Cell::new(0));
    let shared = clicks.clone();
    let (window, toolbar) = support::open(cx, move |_, _| Toolbar {
        clicks: shared,
        grid: false,
    });
    let checked = cx.update_window(window, |_, window, cx| {
        assert!(window.try_find_by_label("Valider").is_some(), "labelled button");
        assert!(
            window.try_find_by_label("Palette de commandes").is_some(),
            "an icon button is named by its accessible label, not its glyph"
        );
        assert!(window.try_find_by_label("⌘").is_none());
        assert_eq!(window.find_by_label("Indisponible").disabled(), Some(true));
        window.click("validate", cx);
        window.click("grid", cx);
    });
    assert!(checked.is_ok());
    support::draw(cx, window);
    assert_eq!(clicks.get(), 1);
    assert!(toolbar.read_with(cx, |toolbar, _| toolbar.grid));
    let toggled = cx.update_window(window, |_, window, _| window.find("grid").checked());
    assert_eq!(
        toggled.ok().flatten(),
        Some(true),
        "the toggle reports its on state"
    );
}

#[test]
fn text_always_has_an_accessibility_identity() {
    let first = text("Bibliothèque");
    let second = text("Bibliothèque");
    assert!(first.id().is_some() && second.id().is_some());
    assert_ne!(first.id(), second.id(), "two call sites get two identities");
    let fixed = text_with_id("status-count", "12 images");
    assert_eq!(
        fixed.id(),
        Some(&gpui_kit::ElementId::Name("status-count".into()))
    );
    assert_eq!(fixed.text().as_ref(), "12 images");
}
