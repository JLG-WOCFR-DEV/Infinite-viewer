//! An accessible, virtualised table (phase 0 chrome spike, gap 1).
//!
//! GPUI Component's `DataTable` exposes unnamed rows without a grid container, so screen readers cannot announce
//! the row count, the selected row or the cells, and Tab stays trapped inside it. This table is built on GPUI
//! primitives instead:
//!
//! - the container is a `Grid` with row and column counts, and is a single Tab stop: Tab moves past it;
//! - the header row has `ColumnHeader` cells; each data row is a `Row` with its index, a summary name and its
//!   selected state, and holds `Cell` nodes;
//! - keyboard focus stays on the container, and the selected row is reported as the active descendant;
//! - only the visible rows are built (`uniform_list`), so 100 000 rows cost the same as 30.

use std::ops::Range;

use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, ElementId, EventEmitter, FocusHandle, Focusable, KeyBinding, Pixels, Render, Role,
    ScrollStrategy, SharedString, TestSupportExt as _, UniformListScrollHandle, Window, div, px,
    uniform_list,
};

use crate::text::text_with_id;
use crate::theme::palette;

/// Key context of the table, for its bindings.
pub const KEY_CONTEXT: &str = "UiKitTable";
const ROW_HEIGHT: f32 = 26.0;
/// Rows a page key moves.
const PAGE_ROWS: usize = 20;

pub use actions::*;

mod actions {
    #![allow(
        clippy::derive_partial_eq_without_eq,
        reason = "GPUI's actions! macro chooses the derives"
    )]

    gpui_kit::actions!(
        ui_kit_table,
        [
            /// Selects the previous row.
            SelectPrevious,
            /// Selects the next row.
            SelectNext,
            /// Selects the first row.
            SelectFirst,
            /// Selects the last row.
            SelectLast,
            /// Moves the selection one page up.
            SelectPageUp,
            /// Moves the selection one page down.
            SelectPageDown,
        ]
    );
}

/// Key bindings of the table, registered by [`crate::init`].
#[must_use]
pub fn key_bindings() -> Vec<KeyBinding> {
    let context = Some(KEY_CONTEXT);
    // GPUI's static bindings take explicit modifiers: the `secondary-` alias needs the running app to resolve.
    let (first, last) = if cfg!(target_os = "macos") {
        ("cmd-up", "cmd-down")
    } else {
        ("ctrl-up", "ctrl-down")
    };
    vec![
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("home", SelectFirst, context),
        KeyBinding::new("end", SelectLast, context),
        KeyBinding::new(first, SelectFirst, context),
        KeyBinding::new(last, SelectLast, context),
        KeyBinding::new("pageup", SelectPageUp, context),
        KeyBinding::new("pagedown", SelectPageDown, context),
    ]
}

/// A column: its header and width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableColumn {
    pub title: SharedString,
    pub width: Pixels,
}

impl TableColumn {
    pub fn new(title: impl Into<SharedString>, width: f32) -> Self {
        Self {
            title: title.into(),
            width: px(width),
        }
    }
}

/// The rows a table shows.
pub trait TableSource: 'static {
    fn columns(&self) -> &[TableColumn];
    fn row_count(&self) -> usize;
    fn cell_text(&self, row: usize, column: usize) -> SharedString;

    /// The row's accessible name: its cells, joined.
    fn row_label(&self, row: usize) -> SharedString {
        (0..self.columns().len())
            .map(|column| self.cell_text(row, column).to_string())
            .collect::<Vec<_>>()
            .join(", ")
            .into()
    }
}

/// Emitted when the selected row changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableEvent {
    Selected(usize),
}

/// An accessible table over a [`TableSource`].
pub struct Table<S: TableSource> {
    id: SharedString,
    label: SharedString,
    source: S,
    selected: Option<usize>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    #[cfg(feature = "n1-benchmark")]
    variable_rows: Option<VariableRows>,
}

#[cfg(feature = "n1-benchmark")]
struct VariableRows {
    scroll: gpui_kit::base::VirtualListScrollHandle,
    sizes: std::rc::Rc<Vec<gpui_kit::Size<Pixels>>>,
}

impl<S: TableSource> EventEmitter<TableEvent> for Table<S> {}

impl<S: TableSource> Focusable for Table<S> {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl<S: TableSource> Table<S> {
    /// `id` is the element ID of the grid (a test contract); `label` is its accessible name.
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        source: S,
        cx: &Context<'_, Self>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            source,
            selected: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            #[cfg(feature = "n1-benchmark")]
            variable_rows: None,
        }
    }

    /// Runs the same rows through GPUI Base's variable-size list for the N1 benchmark.
    #[cfg(feature = "n1-benchmark")]
    #[must_use]
    pub fn with_benchmark_variable_list(mut self) -> Self {
        self.variable_rows = Some(VariableRows {
            scroll: gpui_kit::base::VirtualListScrollHandle::new(),
            sizes: std::rc::Rc::default(),
        });
        self
    }

    pub const fn source(&self) -> &S {
        &self.source
    }

    /// Changes the rows. The selection is cleared if it no longer exists.
    pub fn source_mut(&mut self, cx: &mut Context<'_, Self>) -> &mut S {
        cx.notify();
        &mut self.source
    }

    pub const fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Selects `row` (clamped to the last row), scrolls it into view and emits [`TableEvent::Selected`].
    pub fn select(&mut self, row: usize, cx: &mut Context<'_, Self>) {
        let count = self.source.row_count();
        if count == 0 {
            self.selected = None;
            cx.notify();
            return;
        }
        let row = row.min(count - 1);
        if self.selected != Some(row) {
            self.selected = Some(row);
            self.scroll_to_row(row);
            cx.emit(TableEvent::Selected(row));
        }
        cx.notify();
    }

    fn scroll_to_row(&self, row: usize) {
        #[cfg(feature = "n1-benchmark")]
        if let Some(rows) = &self.variable_rows {
            rows.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            return;
        }
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    }

    fn step(&mut self, forward: bool, rows: usize, cx: &mut Context<'_, Self>) {
        let target = match (self.selected, forward) {
            (None, _) => 0,
            (Some(current), true) => current.saturating_add(rows),
            (Some(current), false) => current.saturating_sub(rows),
        };
        self.select(target, cx);
    }

    fn render_rows(&self, range: Range<usize>, cx: &Context<'_, Self>) -> Vec<gpui_kit::AnyElement> {
        let colors = palette(cx);
        let columns = self.source.columns();
        let count = self.source.row_count();
        range
            .filter(|row| *row < count)
            .map(|row| {
                let selected = self.selected == Some(row);
                div()
                    .id(ElementId::NamedInteger("row".into(), row as u64))
                    .test_support()
                    .role(Role::Row)
                    .aria_row_index(row + 2)
                    .aria_label(self.source.row_label(row))
                    .aria_selected(selected)
                    .relative()
                    .when(selected, |this| {
                        this.aria_active_descendant().bg(colors.selection).child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(px(2.0))
                                .bg(colors.selection_indicator),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.select(row, cx);
                    }))
                    .h(px(ROW_HEIGHT))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(colors.border.opacity(0.5))
                    .children(columns.iter().enumerate().map(|(column, spec)| {
                        div()
                            .id(ElementId::NamedInteger("cell".into(), column as u64))
                            .test_support()
                            .role(Role::Cell)
                            .aria_column_index(column + 1)
                            .w(spec.width)
                            .flex_none()
                            .px_2()
                            .overflow_hidden()
                            .text_ellipsis()
                            .when(column > 0, |this| this.text_color(colors.muted_foreground))
                            .child(text_with_id(
                                ElementId::NamedInteger("cell-text".into(), column as u64),
                                self.source.cell_text(row, column),
                            ))
                    }))
                    .into_any_element()
            })
            .collect()
    }
}

impl<S: TableSource> Render for Table<S> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let colors = palette(cx);
        let columns = self.source.columns().to_vec();
        let count = self.source.row_count();
        let focused = self.focus.is_focused(window);
        let uniform = || {
            uniform_list(
                "rows",
                count,
                cx.processor(|this, range: Range<usize>, _window, cx| this.render_rows(range, cx)),
            )
            .track_scroll(&self.scroll)
            .flex_1()
        };
        #[cfg(feature = "n1-benchmark")]
        let rows = if let Some(rows) = &mut self.variable_rows {
            if rows.sizes.len() != count {
                rows.sizes = std::rc::Rc::new(vec![gpui_kit::size(px(0.0), px(ROW_HEIGHT)); count]);
            }
            gpui_kit::base::v_virtual_list(cx.entity(), "rows", rows.sizes.clone(), |this, range, _, cx| {
                this.render_rows(range, cx)
            })
            .track_scroll(&rows.scroll)
            .flex_1()
            .into_any_element()
        } else {
            uniform().into_any_element()
        };
        #[cfg(not(feature = "n1-benchmark"))]
        let rows = uniform();
        div()
            .id(ElementId::Name(self.id.clone()))
            .test_support()
            .role(Role::Grid)
            .aria_label(self.label.clone())
            .aria_row_count(count + 1)
            .aria_column_count(columns.len())
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, 1, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, 1, cx)))
            .on_action(cx.listener(|this, _: &SelectPageUp, _, cx| this.step(false, PAGE_ROWS, cx)))
            .on_action(cx.listener(|this, _: &SelectPageDown, _, cx| this.step(true, PAGE_ROWS, cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, _, cx| this.select(0, cx)))
            .on_action(cx.listener(|this, _: &SelectLast, _, cx| {
                let last = this.source.row_count().saturating_sub(1);
                this.select(last, cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .border_1()
            .border_color(if focused { colors.focus_ring } else { colors.border })
            .child(
                div()
                    .id("header")
                    .test_support()
                    .role(Role::Row)
                    .aria_row_index(1)
                    .h(px(ROW_HEIGHT))
                    .flex()
                    .flex_none()
                    .items_center()
                    .border_b_1()
                    .border_color(colors.border)
                    .text_color(colors.muted_foreground)
                    .children(columns.iter().enumerate().map(|(column, spec)| {
                        div()
                            .id(ElementId::NamedInteger("column-header".into(), column as u64))
                            .test_support()
                            .role(Role::ColumnHeader)
                            .aria_column_index(column + 1)
                            .aria_label(spec.title.clone())
                            .w(spec.width)
                            .flex_none()
                            .px_2()
                            .child(text_with_id(
                                ElementId::NamedInteger("column-title".into(), column as u64),
                                spec.title.clone(),
                            ))
                    })),
            )
            .child(rows)
    }
}
