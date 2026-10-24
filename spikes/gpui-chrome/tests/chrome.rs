//! Headless UI tests for the spike chrome on GPUI's `TestAppContext` + gpui-kit's test layer.
//!
//! Stable test identifiers are GPUI element IDs (`.id("toolbar-search")`), resolved through the
//! accessibility-backed registry that `gpui_kit::test` reads. Keys go through the production
//! keymap (`gpui_chrome_spike::keymap`), not through direct action calls.

use std::time::Duration;

use gpui_chrome_spike::{Chrome, data, theme};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::{TestAppContextExt, TestInput, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AppContext, Bounds, ElementInputHandler, Entity, Focusable, Point, Role, TestAppContext, WindowBounds,
    WindowHandle, WindowOptions, px, size,
};

fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Chrome>) {
    cx.update(|cx| {
        gpui_chrome_spike::init(cx);
        // Dialog/menu entrances animate on wall-clock time, not the test clock: a click right
        // after `wait_for` can hit the pre-animation bounds (seen as a deterministic failure on
        // an idle machine, a pass under load). Reduced motion shows final positions at once.
        cx.set_reduce_motion(true);
    });
    let (window, chrome) = cx.update(|cx| {
        let bounds = Bounds {
            origin: Point::default(),
            size: size(px(1280.), px(800.)),
        };
        let (window, chrome) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Chrome::new(window, cx)),
        )
        .expect("open test window");
        (window.downcast::<Root>().expect("Base Root"), chrome)
    });
    cx.update_window(window.into(), |_, window, cx| {
        let focus = chrome.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        window.render_frame(cx);
    })
    .unwrap();
    (window, chrome)
}

fn visible_rows(chrome: &Entity<Chrome>, cx: &mut TestAppContext) -> usize {
    chrome.read_with(cx, |chrome, cx| chrome.table.read(cx).delegate().visible.len())
}

#[gpui_kit::test]
fn table_virtualizes_100k_rows_and_keyboard_moves_selection(cx: &mut TestAppContext) {
    let (window, chrome) = open(cx);
    assert_eq!(visible_rows(&chrome, cx), data::ROW_COUNT);
    cx.update_window(window.into(), |_, window, cx| {
        // Only the visible range is materialised: 100k rows, a few dozen Row nodes.
        let rows = window.find_all_by_role(Role::Row);
        assert!(
            !rows.is_empty() && rows.len() < 80,
            "rendered rows: {}",
            rows.len()
        );
        window.press("secondary-end", cx);
    })
    .unwrap();
    cx.run_until_parked();
    chrome.read_with(cx, |chrome, cx| {
        assert_eq!(chrome.table.read(cx).selected_row(), Some(data::ROW_COUNT - 1));
        assert_eq!(
            chrome.selected_name(cx).as_deref(),
            Some(data::row(99_999).name.as_str())
        );
    });
    cx.update_window(window.into(), |_, window, cx| {
        let table = chrome.read(cx).table.focus_handle(cx);
        window.focus(&table, cx);
        window.press("up", cx);
        window.press("up", cx);
    })
    .unwrap();
    cx.run_until_parked();
    chrome.read_with(cx, |chrome, cx| {
        assert_eq!(chrome.table.read(cx).selected_row(), Some(data::ROW_COUNT - 3));
        assert_eq!(chrome.name.read(cx).value().as_ref(), data::row(99_997).name);
    });
}

#[gpui_kit::test]
fn search_field_filters_the_library(cx: &mut TestAppContext) {
    let (window, chrome) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.press("secondary-f", cx);
        window.input("IMG_09999", cx);
        assert_eq!(window.find("toolbar-search").value(), Some("IMG_09999"));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(visible_rows(&chrome, cx), 10);
}

#[gpui_kit::test]
async fn palette_ranks_accent_insensitively_and_runs_the_command(cx: &mut TestAppContext) {
    let (window, chrome) = open(cx);
    assert_eq!(cx.update(|cx| theme::current_name(cx)), theme::LIGHT);
    cx.update_window(window.into(), |_, window, cx| window.press("secondary-k", cx))
        .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(1), |window, _| {
        window.try_find("dialog").is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        // "theme" without the accent, as a subsequence: built-in substring matching can't.
        window.input("bascthm", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| theme::current_name(cx)), theme::DARK);
    chrome.read_with(cx, |chrome, _| assert_eq!(chrome.last_command.as_ref(), "Thème"));
    cx.update_window(window.into(), |_, window, _| {
        assert!(
            window.try_find("dialog").is_none(),
            "palette closes after running"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn rename_dialog_is_modal_and_applies_unicode_names(cx: &mut TestAppContext) {
    let (window, chrome) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        chrome.update(cx, |chrome, cx| {
            chrome.table.update(cx, |t, cx| t.set_selected_row(5, cx))
        });
        window.press("secondary-r", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(1), |window, _| {
        window.try_find("rename-input").is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(
            window.find("rename-input").value(),
            Some(data::row(5).name.as_str())
        );
        window.within("dialog").click("rename-input", cx);
        window.press("secondary-a", cx);
        window.input("Été à Kyōto 京都.jpg", cx);
        window.within("dialog").click("rename-ok", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(1), |window, _| {
        window.try_find("dialog").is_none()
    })
    .await;
    chrome.read_with(cx, |chrome, cx| {
        assert_eq!(chrome.selected_name(cx).as_deref(), Some("Été à Kyōto 京都.jpg"));
    });
}

#[gpui_kit::test]
async fn context_menu_trash_confirms_through_a_dialog(cx: &mut TestAppContext) {
    let (window, chrome) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        let row = window.find_all_by_role(Role::Row)[2].clone();
        window.right_click(row.path().last().unwrap().clone(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let item = window.find_by_label("Mettre à la corbeille");
        window
            .within("popup-menu")
            .click(item.path().last().unwrap().clone(), cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(1), |window, _| {
        window.try_find("trash-ok").is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| window.click("trash-ok", cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(visible_rows(&chrome, cx), data::ROW_COUNT - 1);
    chrome.read_with(cx, |chrome, cx| {
        assert!(chrome.table.read(cx).delegate().trashed.contains(&2));
    });
}

#[gpui_kit::test]
fn inspector_form_controls_expose_state(cx: &mut TestAppContext) {
    let (window, chrome) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(window.find("inspector-grid").checked(), Some(false));
        window.click("inspector-grid", cx);
        assert_eq!(window.find("inspector-grid").checked(), Some(true));
        let sliders = window.find_all_by_role(Role::Slider);
        assert_eq!(sliders.len(), 2);
        assert_eq!(window.find_by_label("Note en étoiles").role(), Some(Role::Slider));
    })
    .unwrap();
    chrome.read_with(cx, |chrome, _| assert!(chrome.show_grid));
}

#[gpui_kit::test]
fn ime_composition_and_dead_keys_reach_the_note_field(cx: &mut TestAppContext) {
    let (window, chrome) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.click("inspector-note", cx);
        let state = chrome.read(cx).note.clone();
        let handler = ElementInputHandler::new(window.find("inspector-note").bounds(), state);
        let mut input = TestInput::new(handler, window);
        // Dead key: Option-E shows a marked "´", the next key commits "é".
        input.compose_text(None, "´", Some(1..1), cx);
        assert_eq!(input.marked_text_range(cx), Some(0..1));
        input.commit_text("é", cx);
        assert_eq!(input.marked_text_range(cx), None);
        // Japanese (Kotoeri romaji): marked kana, then candidate commit.
        input.compose_text(None, "にほん", Some(3..3), cx);
        assert_eq!(input.marked_text_range(cx), Some(1..4));
        input.compose_text(None, "日本", Some(2..2), cx);
        input.commit_text("日本", cx);
        drop(input);
        assert_eq!(window.find("inspector-note").value(), Some("é日本"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn shortcuts_toggle_panels_and_theme(cx: &mut TestAppContext) {
    let (window, chrome) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find("inspector").is_some());
        window.press("secondary-i", cx);
        window.press("secondary-b", cx);
        window.render_frame(cx);
        assert!(window.try_find("inspector").is_none());
        window.press("secondary-shift-l", cx);
    })
    .unwrap();
    chrome.read_with(cx, |chrome, _| {
        assert!(!chrome.show_inspector);
        assert!(!chrome.show_sidebar);
    });
    assert_eq!(cx.update(|cx| theme::current_name(cx)), theme::DARK);
}

/// Known gap, kept as an executable record: Tab enters the DataTable and never leaves it, so
/// the inspector is unreachable by keyboard. If gpui-component fixes this, this test fails and
/// should be flipped.
#[gpui_kit::test]
fn known_gap_tab_is_trapped_in_the_table(cx: &mut TestAppContext) {
    let (window, chrome) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        let table = chrome.read(cx).table.focus_handle(cx);
        window.focus(&table, cx);
        for _ in 0..5 {
            window.press("tab", cx);
        }
        assert!(
            table.contains_focused(window, cx),
            "Tab escaped the table: gap fixed upstream?"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn dialogs_open_from_window_ext(cx: &mut TestAppContext) {
    let (window, _) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.press("shift-/", cx);
        window.render_frame(cx);
        assert!(window.try_find("dialog").is_some());
        assert!(window.has_active_dialog(cx));
    })
    .unwrap();
}

/// Regression for the spike's accessibility workarounds: table rows, the select and the
/// inspector heading must carry accessible names (they were nameless in the first AX dump).
#[gpui_kit::test]
fn rows_select_and_static_text_have_accessible_names(cx: &mut TestAppContext) {
    let (window, _) = open(cx);
    cx.update_window(window.into(), |_, window, _| {
        let first_row = window.find_all_by_role(Role::Row)[0].clone();
        let label = first_row.label().expect("row has an accessible name");
        assert!(label.starts_with("IMG_000000."), "row label: {label}");
        assert!(label.contains(" × "), "row label lists dimensions: {label}");
        assert!(window.try_find_by_label("Profil colorimétrique").is_some());
        assert!(window.try_find_by_label("Rechercher des images").is_some());
    })
    .unwrap();
}
