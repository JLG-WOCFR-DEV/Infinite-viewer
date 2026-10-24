//! Command palette: gpui-component's `Command` for the field, list, keyboard navigation and
//! dialog hosting; our own accent-folding fuzzy ranking (see `fuzzy.rs`).

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::{IndexPath, WindowExt, h_flex};
use gpui_kit::{Action, App, AppContext, Entity, ParentElement, Styled, Window, div};

use crate::actions::*;
use crate::fuzzy;

pub struct PaletteCommand {
    pub label: &'static str,
    pub keywords: &'static [&'static str],
    pub shortcut: &'static str,
    pub action: fn() -> Box<dyn Action>,
}

pub fn commands() -> Vec<PaletteCommand> {
    macro_rules! cmd {
        ($label:expr, $shortcut:expr, $action:expr, [$($kw:expr),*]) => {
            PaletteCommand { label: $label, shortcut: $shortcut, keywords: &[$($kw),*], action: || Box::new($action) }
        };
    }
    vec![
        cmd!("Renommer…", "⌘R", RenameSelection, ["rename", "nom"]),
        cmd!(
            "Mettre à la corbeille",
            "⌘⌫",
            TrashSelection,
            ["supprimer", "trash", "delete"]
        ),
        cmd!(
            "Ajouter ou retirer des favoris",
            "⌘D",
            ToggleFavorite,
            ["favori", "star"]
        ),
        cmd!(
            "Basculer le thème clair / sombre",
            "⇧⌘L",
            ToggleTheme,
            ["dark", "light", "apparence"]
        ),
        cmd!(
            "Afficher ou masquer la barre latérale",
            "⌘B",
            ToggleSidebar,
            ["sidebar", "sources"]
        ),
        cmd!(
            "Afficher ou masquer l’inspecteur",
            "⌘I",
            ToggleInspector,
            ["inspector", "informations"]
        ),
        cmd!("Rechercher des images", "⌘F", FocusSearch, ["search", "filtre"]),
        cmd!("Première image", "⌘↖", FirstImage, ["début", "home"]),
        cmd!("Dernière image", "⌘↘", LastImage, ["fin", "end"]),
        cmd!("Préférences…", "⌘,", OpenPreferences, ["settings", "réglages"]),
        cmd!("Aide des raccourcis", "?", ShowShortcutHelp, ["help", "clavier"]),
        cmd!("À propos d’Infinite Viewer", "", About, ["about", "version"]),
    ]
}

/// Ranked command indexes for `query`.
pub fn ranked(query: &str) -> Vec<usize> {
    let commands = commands();
    let haystacks: Vec<String> = commands
        .iter()
        .map(|c| format!("{} {}", c.label, c.keywords.join(" ")))
        .collect();
    fuzzy::rank(query, haystacks.iter().map(String::as_str))
}

/// Opens the palette in a modal dialog. `run` executes the confirmed command's action against
/// the chrome (dialog content is not a descendant of the chrome view in the dispatch tree).
pub fn open(
    window: &mut Window,
    cx: &mut App,
    run: impl Fn(Box<dyn Action>, &mut Window, &mut App) + 'static,
) {
    let state: Entity<CommandState> = cx.new(|cx| CommandState::new(window, cx));
    let run = std::rc::Rc::new(run);
    let focus_state = state.clone();
    window.open_dialog(cx, move |dialog, _window, cx| {
        let query = state.read(cx).query(cx).to_string();
        let order = ranked(&query);
        let all = commands();
        let items = order.iter().map(|&ix| {
            let c = &all[ix];
            let (label, shortcut) = (c.label, c.shortcut);
            CommandItem::new().label(label).child(move |_, _| {
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(div().child(label))
                    .child(div().text_xs().opacity(0.6).child(shortcut))
            })
        });
        let run = run.clone();
        let confirm_order = order.clone();
        dialog.w(gpui_kit::px(520.)).p_0().close_button(false).child(
            Command::new(&state)
                .filterable(false)
                .placeholder("Rechercher une commande…")
                .items(items)
                .on_confirm(move |index: IndexPath, window, cx| {
                    let Some(&command_ix) = confirm_order.get(index.row) else {
                        return;
                    };
                    let action = (commands()[command_ix].action)();
                    window.close_dialog(cx);
                    run(action, window, cx);
                })
                .on_cancel(|window, cx| window.close_dialog(cx)),
        )
    });
    focus_state.update(cx, |state, cx| state.focus(window, cx));
}
