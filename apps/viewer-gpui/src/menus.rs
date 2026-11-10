//! Application menus: Infinite Viewer, Fichier, Présentation, Aller, Aide.
//!
//! Native on macOS; on Windows and Linux, the chrome draws the same menus in the window (`ui_kit::menu_bar`).
//! Shortcuts shown beside items come from the keymap bindings.

use ui_kit::{App, Menu, MenuItem};

use crate::identity::APP_NAME;
use crate::keymap::{
    About, ActualSize, FitPhoto, FocusSearch, NextPhoto, OpenImage, OpenPalette, PreviousPhoto, Quit,
    ReadBack, ShowDiagnostics, ShowShortcutHelp, ToggleAnimation, ToggleCalibration, ToggleFullscreen,
    TogglePopover, ToggleSidebar, ToggleTheme, ZoomIn, ZoomOut,
};

/// The menus, top level first.
#[must_use]
pub fn menus() -> Vec<Menu> {
    vec![
        Menu::new(APP_NAME).items([
            MenuItem::action("À propos d’Infinite Viewer Preview", About),
            MenuItem::separator(),
            MenuItem::action("Quitter Infinite Viewer Preview", Quit),
        ]),
        Menu::new("Fichier").items([
            MenuItem::action("Ouvrir une image…", OpenImage),
            MenuItem::separator(),
            MenuItem::action("Journal de diagnostic", ShowDiagnostics),
        ]),
        Menu::new("Présentation").items([
            MenuItem::action("Barre latérale", ToggleSidebar),
            MenuItem::action("Basculer clair / sombre", ToggleTheme),
            MenuItem::action("Plein écran", ToggleFullscreen),
            MenuItem::separator(),
            MenuItem::action("Ajuster la photo", FitPhoto),
            MenuItem::action("Photo à 100 %", ActualSize),
            MenuItem::action("Agrandir", ZoomIn),
            MenuItem::action("Réduire", ZoomOut),
            MenuItem::separator(),
            MenuItem::action("Mire : afficher ou masquer", ToggleCalibration),
            MenuItem::action("Mire : animation", ToggleAnimation),
            MenuItem::action("Mire : popover au-dessus du viewport", TogglePopover),
            MenuItem::action("Mire : relecture de la frame", ReadBack),
        ]),
        Menu::new("Aller").items([
            MenuItem::action("Image suivante", NextPhoto),
            MenuItem::action("Image précédente", PreviousPhoto),
            MenuItem::separator(),
            MenuItem::action("Filtrer les sources", FocusSearch),
            MenuItem::action("Palette de commandes", OpenPalette),
        ]),
        Menu::new("Aide").items([MenuItem::action("Aide des raccourcis", ShowShortcutHelp)]),
    ]
}

/// Installs the menus and the application-level actions.
pub fn install(cx: &mut App) {
    ui_kit::install_menus(cx, menus);
    cx.on_action(|_: &Quit, cx| cx.quit());
}
