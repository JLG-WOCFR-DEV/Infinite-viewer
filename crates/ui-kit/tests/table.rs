//! The accessible table: grid semantics, virtualisation, keyboard selection, click selection and Tab-out (phase 0
//! chrome spike, gap 1).

#![allow(
    clippy::panic,
    reason = "GPUI test functions report failure by panicking; helpers turn missing state into a failure"
)]

mod support;

use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    Context, ElementId, Entity, FocusHandle, Focusable as _, IntoElement, Render, Role, SharedString,
    TestAppContext, TestSupportExt as _, Window, div,
};
use ui_kit::{Table, TableColumn, TableEvent, TableSource};

const ROWS: usize = 100_000;

struct Library {
    columns: Vec<TableColumn>,
    rows: usize,
}

impl TableSource for Library {
    fn columns(&self) -> &[TableColumn] {
        &self.columns
    }

    fn row_count(&self) -> usize {
        self.rows
    }

    fn cell_text(&self, row: usize, column: usize) -> SharedString {
        match column {
            0 => format!("IMG_{row:06}.heic").into(),
            1 => "HEIC".into(),
            _ => format!("{} Mo", 2 + row % 9).into(),
        }
    }
}

struct Harness {
    table: Entity<Table<Library>>,
    after: FocusHandle,
    events: Vec<TableEvent>,
}

impl Harness {
    fn new(cx: &mut Context<'_, Self>) -> Self {
        let source = Library {
            columns: vec![
                TableColumn::new("Nom", 240.0),
                TableColumn::new("Format", 80.0),
                TableColumn::new("Taille", 80.0),
            ],
            rows: ROWS,
        };
        let table = cx.new(|cx| Table::new("library", "Bibliothèque", source, cx));
        cx.subscribe(&table, |this, _, event: &TableEvent, _| this.events.push(*event))
            .detach();
        Self {
            table,
            after: cx.focus_handle().tab_stop(true),
            events: Vec::new(),
        }
    }
}

impl Render for Harness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().h_96().child(self.table.clone()))
            .child(
                div()
                    .id("after-table")
                    .test_support()
                    .track_focus(&self.after)
                    .h_8(),
            )
    }
}

fn open(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, Entity<Harness>) {
    support::open(cx, |_, cx| Harness::new(cx))
}

fn focus_table(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, harness: &Entity<Harness>) {
    let harness = harness.clone();
    let focused = cx.update_window(window, move |_, window, cx| {
        let handle = harness.read(cx).table.focus_handle(cx);
        window.focus(&handle, cx);
    });
    assert!(focused.is_ok());
    support::draw(cx, window);
}

fn press(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, key: &'static str) {
    let pressed = cx.update_window(window, move |_, window, cx| window.press(key, cx));
    assert!(pressed.is_ok());
    support::draw(cx, window);
}

fn selected(cx: &TestAppContext, harness: &Entity<Harness>) -> Option<usize> {
    harness.read_with(cx, |harness, cx| harness.table.read(cx).selected())
}

#[gpui_kit::test]
fn grid_exposes_its_name_counts_and_headers(cx: &mut TestAppContext) {
    let (window, _harness) = open(cx);
    let checked = cx.update_window(window, |_, window, _| {
        let grids = window.find_all_by_role(Role::Grid);
        assert_eq!(grids.len(), 1);
        assert_eq!(grids[0].label(), Some("Bibliothèque"));
        let headers: Vec<_> = window
            .find_all_by_role(Role::ColumnHeader)
            .iter()
            .map(|header| header.label().map(str::to_owned))
            .collect();
        assert_eq!(
            headers,
            [
                Some("Nom".to_owned()),
                Some("Format".to_owned()),
                Some("Taille".to_owned())
            ]
        );
        // 100 000 rows, but only the visible ones (plus the header) are built.
        let rows = window.find_all_by_role(Role::Row);
        assert!(rows.len() > 2 && rows.len() < 60, "rendered rows: {}", rows.len());
        let first = rows
            .iter()
            .find(|row| row.label().is_some_and(|label| !label.is_empty()));
        assert!(
            rows.iter()
                .any(|row| row.label() == Some("IMG_000000.heic, HEIC, 2 Mo")),
            "row names summarise their cells; first named row: {:?}",
            first.and_then(|row| row.label())
        );
        assert!(window.find_all_by_role(Role::Cell).len() >= 3);
    });
    assert!(checked.is_ok());
}

#[gpui_kit::test]
fn keyboard_moves_the_selection_and_marks_the_row(cx: &mut TestAppContext) {
    let (window, harness) = open(cx);
    focus_table(cx, window, &harness);
    assert_eq!(selected(cx, &harness), None);
    press(cx, window, "down");
    assert_eq!(selected(cx, &harness), Some(0));
    press(cx, window, "down");
    assert_eq!(selected(cx, &harness), Some(1));
    press(cx, window, "pagedown");
    assert_eq!(selected(cx, &harness), Some(21));
    press(cx, window, "up");
    assert_eq!(selected(cx, &harness), Some(20));
    press(cx, window, "end");
    assert_eq!(selected(cx, &harness), Some(ROWS - 1));
    let marked = cx.update_window(window, |_, window, _| {
        let selected: Vec<_> = window
            .find_all_by_role(Role::Row)
            .into_iter()
            .filter(|row| row.selected() == Some(true))
            .collect();
        assert_eq!(selected.len(), 1, "exactly one row is announced as selected");
        assert_eq!(selected[0].label(), Some("IMG_099999.heic, HEIC, 2 Mo"));
    });
    assert!(marked.is_ok());
    press(cx, window, "home");
    assert_eq!(selected(cx, &harness), Some(0));
    press(cx, window, "up");
    assert_eq!(
        selected(cx, &harness),
        Some(0),
        "the selection stops at the first row"
    );
    let events = harness.read_with(cx, |harness, _| harness.events.clone());
    assert_eq!(events.first(), Some(&TableEvent::Selected(0)));
    assert_eq!(events.last(), Some(&TableEvent::Selected(0)));
}

#[gpui_kit::test]
fn clicking_a_row_focuses_the_grid_and_selects_it(cx: &mut TestAppContext) {
    let (window, harness) = open(cx);
    let clicked = cx.update_window(window, |_, window, cx| {
        window
            .within("library")
            .click(ElementId::NamedInteger("row".into(), 3), cx);
    });
    assert!(clicked.is_ok());
    support::draw(cx, window);
    assert_eq!(selected(cx, &harness), Some(3));
    let focused = cx.update_window(window, move |_, window, cx| {
        harness.read(cx).table.focus_handle(cx).is_focused(window)
    });
    assert_eq!(focused.ok(), Some(true));
}

#[gpui_kit::test]
fn tab_leaves_the_grid(cx: &mut TestAppContext) {
    let (window, harness) = open(cx);
    focus_table(cx, window, &harness);
    press(cx, window, "down");
    press(cx, window, "tab");
    let harness_handle = harness.clone();
    let focus = cx.update_window(window, move |_, window, cx| {
        let harness = harness_handle.read(cx);
        (
            harness.table.focus_handle(cx).is_focused(window),
            harness.after.is_focused(window),
        )
    });
    assert_eq!(
        focus.ok(),
        Some((false, true)),
        "Tab must move past the grid, not into its rows"
    );
    assert_eq!(selected(cx, &harness), Some(0), "leaving keeps the selection");
}
