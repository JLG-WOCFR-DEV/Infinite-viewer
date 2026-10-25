//! Context menus. Each entry dispatches an action to a target focus handle: the menu is drawn in an overlay that is
//! not a descendant of the element it belongs to, so the action could not reach the owning view otherwise.

use std::rc::Rc;

use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::{
    Action, AnyElement, FocusHandle, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
};

/// One line of a context menu.
pub enum MenuEntry {
    Action {
        label: SharedString,
        action: Box<dyn Action>,
    },
    Separator,
}

impl MenuEntry {
    /// An entry that dispatches `action` when chosen.
    pub fn action(label: impl Into<SharedString>, action: impl Action) -> Self {
        Self::Action {
            label: label.into(),
            action: Box::new(action),
        }
    }
}

/// Opens `entries` when `element` is right-clicked (or long-pressed). Chosen actions are dispatched from `target`.
pub fn with_context_menu<E>(element: E, target: FocusHandle, entries: Vec<MenuEntry>) -> AnyElement
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    let entries = Rc::new(entries);
    element
        .context_menu(move |menu, _, _| {
            let mut menu = menu.action_context(target.clone());
            for entry in entries.iter() {
                menu = match entry {
                    MenuEntry::Action { label, action } => menu.menu(label.clone(), action.boxed_clone()),
                    MenuEntry::Separator => menu.separator(),
                };
            }
            menu
        })
        .into_any_element()
}
