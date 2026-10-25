//! Modal dialogs, drawn in the window above the chrome and the viewport layer. They wrap GPUI Component's dialog,
//! which keeps focus inside while open, closes on Escape and gives focus back on close.
//!
//! Dialog content is not a descendant of the view that opened it in the dispatch tree, so callbacks receive the
//! window and the app, and reach the owning view through an entity handle.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::{AnyElement, App, ElementId, ParentElement as _, SharedString, Window, px};

use crate::field::{TextFieldState, text_field};
use crate::text::{text, text_with_id};

/// Element ID of the open dialog, a test contract.
pub const DIALOG_ID: &str = "dialog";

/// Opens a dialog with a title and `body`, closed by Escape or its close button. `body` runs on every frame of
/// the dialog.
pub fn open_message_dialog(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    width: f32,
    body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
) {
    let title = title.into();
    window.open_dialog(cx, move |dialog, window, cx| {
        dialog
            .title(text_with_id("dialog-title", title.clone()))
            .w(px(width))
            .child(body(window, cx))
    });
}

/// A question with a cancel and a confirm button.
#[derive(Clone, Debug)]
pub struct ConfirmDialog {
    pub title: SharedString,
    pub message: SharedString,
    /// Element ID of the confirm button, a test contract.
    pub confirm_id: SharedString,
    pub confirm_label: SharedString,
    pub cancel_label: SharedString,
}

/// Opens `spec`; `on_confirm` runs when the confirm button is pressed, and the dialog closes.
pub fn open_confirm_dialog(
    window: &mut Window,
    cx: &mut App,
    spec: ConfirmDialog,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let on_confirm = Rc::new(on_confirm);
    window.open_dialog(cx, move |dialog, _, _| {
        let on_confirm = on_confirm.clone();
        dialog
            .title(text_with_id("dialog-title", spec.title.clone()))
            .child(text(spec.message.clone()))
            .footer(footer(
                &spec.cancel_label,
                spec.confirm_id.clone(),
                &spec.confirm_label,
            ))
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
    });
}

/// A question answered by a line of text.
#[derive(Clone, Debug)]
pub struct PromptDialog {
    pub title: SharedString,
    /// Element ID of the field, a test contract.
    pub field_id: SharedString,
    /// Accessible name of the field.
    pub field_label: SharedString,
    pub initial: SharedString,
    /// Element ID of the submit button, a test contract.
    pub submit_id: SharedString,
    pub submit_label: SharedString,
    pub cancel_label: SharedString,
}

/// Opens `spec` with its field focused. `on_submit` receives the text; the dialog closes only when it returns
/// `true`, so it can refuse an invalid value.
pub fn open_prompt_dialog(
    window: &mut Window,
    cx: &mut App,
    spec: PromptDialog,
    on_submit: impl Fn(&str, &mut Window, &mut App) -> bool + 'static,
) {
    let field = TextFieldState::with_value(spec.initial.clone(), window, cx);
    let on_submit = Rc::new(on_submit);
    let dialog_field = field.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let field = dialog_field.clone();
        let on_submit = on_submit.clone();
        dialog
            .title(text_with_id("dialog-title", spec.title.clone()))
            .child(text_field(
                ElementId::Name(spec.field_id.clone()),
                spec.field_label.clone(),
                &field,
            ))
            .footer(footer(
                &spec.cancel_label,
                spec.submit_id.clone(),
                &spec.submit_label,
            ))
            .on_ok(move |_, window, cx| {
                let value = field.value(cx);
                on_submit(&value, window, cx)
            })
    });
    field.focus(window, cx);
}

/// Closes the topmost dialog.
pub fn close_dialog(window: &mut Window, cx: &mut App) {
    window.close_dialog(cx);
}

/// Whether a dialog is open in `window`.
#[must_use]
pub fn has_dialog(window: &mut Window, cx: &mut App) -> bool {
    window.has_active_dialog(cx)
}

fn footer(cancel_label: &SharedString, ok_id: SharedString, ok_label: &SharedString) -> DialogFooter {
    let cancel_label = cancel_label.clone();
    DialogFooter::new()
        .child(DialogClose::new().trigger(move |button| {
            button
                .label(cancel_label.clone())
                .accessibility_label(cancel_label)
                .outline()
        }))
        .child(
            DialogAction::new().child(
                Button::new(ElementId::Name(ok_id))
                    .label(ok_label.clone())
                    .accessibility_label(ok_label.clone())
                    .primary(),
            ),
        )
}
