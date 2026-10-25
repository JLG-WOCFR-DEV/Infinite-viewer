//! Dialogs and context menus (phase 0 chrome spike, tests 4 and 5): a prompt dialog is modal and accepts any
//! Unicode name; a context-menu action reaches its view and asks for confirmation through a dialog.

#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]
#![allow(
    clippy::future_not_send,
    reason = "GPUI test futures run on the single-threaded test executor"
)]
#![allow(
    clippy::derive_partial_eq_without_eq,
    reason = "GPUI's actions! macro chooses the derives"
)]

mod support;

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::test::{TestAppContextExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    Context, FocusHandle, IntoElement, Render, Role, SharedString, TestAppContext, TestSupportExt as _,
    Window, div,
};
use ui_kit::{
    ConfirmDialog, DIALOG_ID, MenuEntry, PromptDialog, button, has_dialog, open_confirm_dialog,
    open_prompt_dialog, text_with_id, with_context_menu,
};

ui_kit::actions!(dialog_tests, [Trash]);

struct Photos {
    names: Vec<SharedString>,
    focus: FocusHandle,
    background_clicks: u32,
    /// Row the context menu was opened on.
    target: Option<usize>,
}

impl Photos {
    fn new(cx: &Context<'_, Self>) -> Self {
        Self {
            names: ["IMG_0001.jpg", "IMG_0002.jpg", "IMG_0003.jpg"]
                .into_iter()
                .map(SharedString::from)
                .collect(),
            focus: cx.focus_handle(),
            background_clicks: 0,
            target: None,
        }
    }

    fn rename(&self, row: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        let photos = cx.entity();
        open_prompt_dialog(
            window,
            cx,
            PromptDialog {
                title: "Renommer l’image".into(),
                field_id: "rename-input".into(),
                field_label: "Nouveau nom".into(),
                initial: self.names[row].clone(),
                submit_id: "rename-ok".into(),
                submit_label: "Renommer".into(),
                cancel_label: "Annuler".into(),
            },
            move |value, _, cx| {
                let value = value.trim();
                if value.is_empty() {
                    return false;
                }
                let value = SharedString::from(value.to_owned());
                photos.update(cx, |photos, cx| {
                    photos.names[row] = value;
                    cx.notify();
                });
                true
            },
        );
    }

    fn trash(&mut self, _: &Trash, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(row) = self.target.take() else {
            return;
        };
        let photos = cx.entity();
        open_confirm_dialog(
            window,
            cx,
            ConfirmDialog {
                title: "Mettre à la corbeille ?".into(),
                message: format!("« {} » sera déplacée dans la corbeille.", self.names[row]).into(),
                confirm_id: "trash-ok".into(),
                confirm_label: "Mettre à la corbeille".into(),
                cancel_label: "Annuler".into(),
            },
            move |_, cx| {
                photos.update(cx, |photos, cx| {
                    photos.names.remove(row);
                    cx.notify();
                });
            },
        );
    }
}

impl Render for Photos {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::trash))
            .flex()
            .flex_col()
            .child(
                button("background", "Arrière-plan")
                    .on_click(cx.listener(|this, _, _, _| this.background_clicks += 1)),
            )
            .children(self.names.iter().enumerate().map(|(row, name)| {
                let row_element = div()
                    .id(("photo", row))
                    .role(Role::Row)
                    .aria_label(name.clone())
                    .h_8()
                    .on_mouse_down(
                        gpui_kit::MouseButton::Right,
                        cx.listener(move |this, _, _, _| this.target = Some(row)),
                    )
                    .child(text_with_id(("photo-name", row), name.clone()))
                    // Plain containers are queryable by tests only once registered.
                    .test_support();
                with_context_menu(
                    div().child(row_element),
                    self.focus.clone(),
                    vec![
                        MenuEntry::action("Mettre à la corbeille", Trash),
                        MenuEntry::Separator,
                    ],
                )
            }))
    }
}

#[gpui_kit::test]
async fn prompt_dialog_is_modal_and_accepts_unicode_names(cx: &mut TestAppContext) {
    let (window, photos) = support::open(cx, |_, cx| Photos::new(cx));
    let opened = cx.update_window(window, |_, window, cx| {
        photos.update(cx, |photos, cx| photos.rename(1, window, cx));
    });
    assert!(opened.is_ok());
    cx.wait_for(window, Duration::from_secs(1), |window, _| {
        window.try_find("rename-input").is_some()
    })
    .await;
    let edited = cx.update_window(window, |_, window, cx| {
        assert!(has_dialog(window, cx));
        assert_eq!(window.find("rename-input").value(), Some("IMG_0002.jpg"));
        assert_eq!(window.find("rename-input").label(), Some("Nouveau nom"));
        // The overlay is modal: the chrome behind it does not receive the click.
        window.click("background", cx);
        window.within(DIALOG_ID).click("rename-input", cx);
        window.press("secondary-a", cx);
        window.input("Été à Kyōto 京都.jpg", cx);
        window.within(DIALOG_ID).click("rename-ok", cx);
    });
    assert!(edited.is_ok());
    cx.wait_for(window, Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG_ID).is_none()
    })
    .await;
    photos.read_with(cx, |photos, _| {
        assert_eq!(photos.names[1].as_ref(), "Été à Kyōto 京都.jpg");
        assert_eq!(photos.background_clicks, 0, "the dialog let a click through");
    });
}

#[gpui_kit::test]
async fn prompt_dialog_refuses_an_empty_name(cx: &mut TestAppContext) {
    let (window, photos) = support::open(cx, |_, cx| Photos::new(cx));
    let _ = cx.update_window(window, |_, window, cx| {
        photos.update(cx, |photos, cx| photos.rename(0, window, cx));
    });
    cx.wait_for(window, Duration::from_secs(1), |window, _| {
        window.try_find("rename-input").is_some()
    })
    .await;
    let _ = cx.update_window(window, |_, window, cx| {
        window.within(DIALOG_ID).click("rename-input", cx);
        window.press("secondary-a", cx);
        window.press("backspace", cx);
        window.within(DIALOG_ID).click("rename-ok", cx);
    });
    cx.run_until_parked();
    let still_open = cx.update_window(window, |_, window, cx| has_dialog(window, cx));
    assert_eq!(still_open.ok(), Some(true), "an empty name keeps the dialog open");
    photos.read_with(cx, |photos, _| {
        assert_eq!(photos.names[0].as_ref(), "IMG_0001.jpg");
    });
}

#[gpui_kit::test]
async fn context_menu_action_confirms_through_a_dialog(cx: &mut TestAppContext) {
    let (window, photos) = support::open(cx, |_, cx| Photos::new(cx));
    let _ = cx.update_window(window, |_, window, cx| window.right_click(("photo", 2_usize), cx));
    cx.run_until_parked();
    let chosen = cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let item = window.find_by_label("Mettre à la corbeille");
        let Some(id) = item.path().last().cloned() else {
            panic!("the menu item has no element ID");
        };
        window.within("popup-menu").click(id, cx);
    });
    assert!(chosen.is_ok());
    cx.wait_for(window, Duration::from_secs(1), |window, _| {
        window.try_find("trash-ok").is_some()
    })
    .await;
    let _ = cx.update_window(window, |_, window, cx| {
        assert!(has_dialog(window, cx));
        assert_eq!(window.find("trash-ok").label(), Some("Mettre à la corbeille"));
        window.click("trash-ok", cx);
    });
    cx.run_until_parked();
    photos.read_with(cx, |photos, _| {
        assert_eq!(photos.names.len(), 2);
        assert!(photos.names.iter().all(|name| name.as_ref() != "IMG_0003.jpg"));
    });
}
