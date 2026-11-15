//! Commands of the palette and the shortcut help: what the preview can do now, each with its shortcut.

use ui_kit::{Action, PaletteEntry};

use crate::identity::APP_NAME;
use crate::keymap::{
    self, About, ActualSize, FitPhoto, FocusSearch, NextPhoto, OpenImage, OpenPalette, PreviousPhoto, Quit,
    ReadBack, ShowDiagnostics, ShowShortcutHelp, ToggleAnimation, ToggleCalibration, ToggleFit,
    ToggleFullscreen, TogglePopover, ToggleSidebar, ToggleTheme, ZoomIn, ZoomOut,
};

/// One command.
pub struct Command {
    /// The keymap entry that triggers it, if any.
    pub shortcut_id: Option<&'static str>,
    pub label: &'static str,
    pub keywords: &'static str,
    pub action: fn() -> Box<dyn Action>,
}

/// The commands, in palette order.
pub const COMMANDS: &[Command] = &[
    Command {
        shortcut_id: Some("open-image"),
        label: "Ouvrir une image…",
        keywords: "open fichier dossier file folder",
        action: || Box::new(OpenImage),
    },
    Command {
        shortcut_id: Some("next"),
        label: "Image suivante",
        keywords: "next suivant dossier",
        action: || Box::new(NextPhoto),
    },
    Command {
        shortcut_id: Some("previous"),
        label: "Image précédente",
        keywords: "previous précédent dossier",
        action: || Box::new(PreviousPhoto),
    },
    Command {
        shortcut_id: Some("find"),
        label: "Filtrer les sources",
        keywords: "rechercher chercher find search",
        action: || Box::new(FocusSearch),
    },
    Command {
        shortcut_id: Some("sidebar"),
        label: "Afficher ou masquer la barre latérale",
        keywords: "sidebar sources panneau",
        action: || Box::new(ToggleSidebar),
    },
    Command {
        shortcut_id: Some("theme"),
        label: "Basculer le thème clair / sombre",
        keywords: "dark light apparence",
        action: || Box::new(ToggleTheme),
    },
    Command {
        shortcut_id: Some("fullscreen"),
        label: "Plein écran",
        keywords: "fullscreen",
        action: || Box::new(ToggleFullscreen),
    },
    Command {
        shortcut_id: Some("fit"),
        label: "Ajuster la photo",
        keywords: "fit zoom entière whole",
        action: || Box::new(FitPhoto),
    },
    Command {
        shortcut_id: Some("actual"),
        label: "Photo à 100 %",
        keywords: "zoom taille réelle actual pixels",
        action: || Box::new(ActualSize),
    },
    Command {
        shortcut_id: Some("toggle-inspect"),
        label: "Ajuster / 100 %",
        keywords: "zoom inspect bascule",
        action: || Box::new(ToggleFit),
    },
    Command {
        shortcut_id: Some("zoom-in"),
        label: "Agrandir",
        keywords: "zoom in plus",
        action: || Box::new(ZoomIn),
    },
    Command {
        shortcut_id: Some("zoom-out"),
        label: "Réduire",
        keywords: "zoom out moins",
        action: || Box::new(ZoomOut),
    },
    Command {
        shortcut_id: Some("help"),
        label: "Aide des raccourcis",
        keywords: "help clavier raccourcis",
        action: || Box::new(ShowShortcutHelp),
    },
    Command {
        shortcut_id: Some("palette"),
        label: "Palette de commandes",
        keywords: "commandes command",
        action: || Box::new(OpenPalette),
    },
    Command {
        shortcut_id: Some("diagnostics"),
        label: "Journal de diagnostic",
        keywords: "log diagnostics",
        action: || Box::new(ShowDiagnostics),
    },
    Command {
        shortcut_id: None,
        label: "Mire : afficher ou masquer",
        keywords: "calibration hdr image",
        action: || Box::new(ToggleCalibration),
    },
    Command {
        shortcut_id: Some("calibration-animation"),
        label: "Mire : animation",
        keywords: "calibration hdr",
        action: || Box::new(ToggleAnimation),
    },
    Command {
        shortcut_id: Some("calibration-popover"),
        label: "Mire : popover au-dessus du viewport",
        keywords: "calibration hdr",
        action: || Box::new(TogglePopover),
    },
    Command {
        shortcut_id: Some("calibration-readback"),
        label: "Mire : relecture de la frame",
        keywords: "calibration hdr",
        action: || Box::new(ReadBack),
    },
    Command {
        shortcut_id: None,
        label: "À propos d’Infinite Viewer Preview",
        keywords: "about version",
        action: || Box::new(About),
    },
    Command {
        shortcut_id: Some("quit"),
        label: "Quitter",
        keywords: "quit exit",
        action: || Box::new(Quit),
    },
];

/// The first shortcut of `command` on this platform, formatted for display.
#[must_use]
pub fn shortcut_text(command: &Command, mac: bool) -> String {
    command
        .shortcut_id
        .and_then(keymap::shortcut)
        .and_then(|shortcut| shortcut.platform_keys(mac).first())
        .map(|key| keymap::display_keys(key, mac))
        .unwrap_or_default()
}

/// The palette entries, in [`COMMANDS`] order.
#[must_use]
pub fn palette_entries(mac: bool) -> Vec<PaletteEntry> {
    COMMANDS
        .iter()
        .map(|command| PaletteEntry {
            label: command.label.into(),
            keywords: command.keywords.into(),
            shortcut: shortcut_text(command, mac).into(),
        })
        .collect()
}

/// About dialog lines.
#[must_use]
pub fn about_lines() -> Vec<String> {
    vec![
        format!("{APP_NAME} {}", env!("CARGO_PKG_VERSION")),
        "Préversion de la v2 : chrome GPUI au-dessus d’un viewport HDR natif (ADR 0035).".to_owned(),
        "GPUI : gpui-pre 0.3.12 (zed d2a4fb6), gpui-kit 0.9.1 · wgpu 30.0.1".to_owned(),
        "Le catalogue de la version 1 est ouvert en lecture seule.".to_owned(),
    ]
}
