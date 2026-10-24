//! Phase 0 spike 2: a throwaway mini chrome that exercises what the Infinite Viewer chrome needs
//! from GPUI + gpui-component. Not product code.

pub mod actions;
#[cfg(target_os = "macos")]
pub mod ax_probe;
pub mod chrome;
pub mod data;
pub mod fuzzy;
pub mod palette;
pub mod theme;

use gpui_kit::{App, KeyBinding, Menu, MenuItem};

pub use chrome::Chrome;

/// Registers keymap, app-level actions and the native menu bar. Shared by `main` and the tests so
/// the tests exercise the production bindings.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    theme::init(cx);
    cx.bind_keys(keymap());
    cx.on_action(|_: &actions::Quit, cx| cx.quit());
}

/// About ten shortcuts, modelled on `apps/desktop/src/shortcut-registry.ts`.
pub fn keymap() -> Vec<KeyBinding> {
    use actions::*;
    let chrome = Some("Chrome");
    vec![
        KeyBinding::new("secondary-k", OpenPalette, chrome),
        KeyBinding::new("secondary-,", OpenPreferences, chrome),
        KeyBinding::new("secondary-f", FocusSearch, chrome),
        KeyBinding::new("secondary-r", RenameSelection, chrome),
        KeyBinding::new("secondary-backspace", TrashSelection, chrome),
        KeyBinding::new("secondary-i", ToggleInspector, chrome),
        KeyBinding::new("secondary-b", ToggleSidebar, chrome),
        KeyBinding::new("secondary-shift-l", ToggleTheme, chrome),
        KeyBinding::new("secondary-d", ToggleFavorite, chrome),
        KeyBinding::new("secondary-home", FirstImage, chrome),
        KeyBinding::new("secondary-end", LastImage, chrome),
        KeyBinding::new("shift-/", ShowShortcutHelp, chrome),
        KeyBinding::new("secondary-q", Quit, None),
    ]
}

/// Native menu bar (NSMenu on macOS; GPUI has no native menu bar on Windows/Linux, see REPORT.md).
pub fn menus() -> Vec<Menu> {
    use actions::*;
    vec![
        Menu::new("Infinite Viewer").items([
            MenuItem::action("À propos d’Infinite Viewer", About),
            MenuItem::separator(),
            MenuItem::action("Préférences…", OpenPreferences),
            MenuItem::separator(),
            MenuItem::action("Quitter", Quit),
        ]),
        Menu::new("Fichier").items([
            MenuItem::action("Renommer…", RenameSelection),
            MenuItem::action("Mettre à la corbeille", TrashSelection),
        ]),
        Menu::new("Présentation").items([
            MenuItem::action("Palette de commandes", OpenPalette),
            MenuItem::action("Barre latérale", ToggleSidebar),
            MenuItem::action("Inspecteur", ToggleInspector),
            MenuItem::separator(),
            MenuItem::action("Basculer clair / sombre", ToggleTheme),
        ]),
        Menu::new("Aller").items([
            MenuItem::action("Première image", FirstImage),
            MenuItem::action("Dernière image", LastImage),
            MenuItem::action("Rechercher", FocusSearch),
        ]),
        Menu::new("Aide").items([MenuItem::action("Aide des raccourcis", ShowShortcutHelp)]),
    ]
}
