//! Keyboard shortcuts.
//!
//! The V1 registry (`apps/desktop/src/shortcut-registry.ts`) is the specification: [`V1_REGISTRY`] copies it entry
//! for entry, in its own key syntax, and a test keeps the two identical. Each phase binds the entries whose feature
//! exists; the others stay listed, unbound. [`V2_SHORTCUTS`] adds the preview's own entries.
//!
//! Two key contexts separate shortcuts that type text from chords. Chords (with ⌘/Ctrl or Alt, and function keys)
//! live in [`VIEWER_CONTEXT`], the whole window. Plain keys (`?`, Escape, calibration letters) live in
//! [`PANE_CONTEXT`], the sidebar and the viewport, so typing them in a text field never triggers them.

use ui_kit::KeyBinding;

/// Key context of the whole window.
pub const VIEWER_CONTEXT: &str = "Viewer";
/// Key context of the sidebar and viewport, where plain keys are shortcuts.
pub const PANE_CONTEXT: &str = "ViewerPane";

pub use actions::*;

mod actions {
    #![allow(
        clippy::derive_partial_eq_without_eq,
        reason = "GPUI's actions! macro chooses the derives"
    )]

    use ui_kit::gpui;

    ui_kit::actions!(
        viewer,
        [
            /// Shows the About dialog.
            About,
            /// Quits the application.
            Quit,
            /// Opens the command palette.
            OpenPalette,
            /// Lists the keyboard shortcuts.
            ShowShortcutHelp,
            /// Moves focus to the source filter.
            FocusSearch,
            /// Shows or hides the sidebar.
            ToggleSidebar,
            /// Switches between the light and dark themes.
            ToggleTheme,
            /// Enters or leaves full screen.
            ToggleFullscreen,
            /// Closes the popover over the viewport.
            CloseOverlay,
            /// Shows where the diagnostic log is and the catalogue state.
            ShowDiagnostics,
            /// Asks for an image or a folder to open.
            OpenImage,
            /// Shows the next photo of the folder.
            NextPhoto,
            /// Shows the previous photo of the folder.
            PreviousPhoto,
            /// Enlarges the photo by one step.
            ZoomIn,
            /// Reduces the photo by one step.
            ZoomOut,
            /// Shows the whole photo.
            FitPhoto,
            /// Shows the photo at 100 %.
            ActualSize,
            /// Goes from the fit to 100 % and back.
            ToggleFit,
            /// Calibration: shows or hides the pattern over the open image.
            ToggleCalibration,
            /// Calibration: starts or stops the engine-owned animation.
            ToggleAnimation,
            /// Calibration: opens or closes the popover over the viewport.
            TogglePopover,
            /// Calibration: reads the presented frame back.
            ReadBack,
            /// Calibration: writes the viewport JSON report (autotest builds).
            WriteReport,
        ]
    );
}

/// V1 shortcut scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    Viewport,
    PhotoCompare,
    Canvas,
}

/// Sections of the shortcut help.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpSection {
    Navigation,
    Display,
    File,
    Interface,
}

/// One V1 registry entry. Keys are in the V1 syntax: `primary+shift+o`, `arrowleft`, `+`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub help_id: &'static str,
    pub label: &'static str,
    pub scope: Scope,
    pub section: HelpSection,
    /// The person can rebind it in the V1 preferences.
    pub editable: bool,
    pub repeat: bool,
    /// Default key, then aliases.
    pub keys: &'static [&'static str],
    pub mac_keys: Option<&'static [&'static str]>,
    pub windows_keys: Option<&'static [&'static str]>,
}

impl Shortcut {
    /// The keys on this platform.
    #[must_use]
    pub fn platform_keys(&self, mac: bool) -> &'static [&'static str] {
        (if mac { self.mac_keys } else { self.windows_keys }).unwrap_or(self.keys)
    }
}

const fn editable(
    help_id: &'static str,
    label: &'static str,
    scope: Scope,
    section: HelpSection,
    repeat: bool,
    keys: &'static [&'static str],
) -> Shortcut {
    Shortcut {
        help_id,
        label,
        scope,
        section,
        editable: true,
        repeat,
        keys,
        mac_keys: None,
        windows_keys: None,
    }
}

const fn fixed(
    help_id: &'static str,
    label: &'static str,
    scope: Scope,
    section: HelpSection,
    keys: &'static [&'static str],
) -> Shortcut {
    Shortcut {
        help_id,
        label,
        scope,
        section,
        editable: false,
        repeat: false,
        keys,
        mac_keys: None,
        windows_keys: None,
    }
}

use HelpSection::{Display, File, Interface, Navigation};
use Scope::{Canvas, Global, PhotoCompare, Viewport};

/// The V1 registry, in its order: editable shortcuts, then fixed ones.
pub const V1_REGISTRY: &[Shortcut] = &[
    editable(
        "pixel-grid",
        "Grille de pixels",
        PhotoCompare,
        Display,
        false,
        &["g"],
    ),
    editable(
        "color-picker",
        "Pipette HEX / RGB",
        PhotoCompare,
        Display,
        false,
        &["p"],
    ),
    editable(
        "photo",
        "Ouvrir en Photo",
        Viewport,
        Navigation,
        false,
        &["enter"],
    ),
    editable(
        "previous",
        "Image précédente",
        PhotoCompare,
        Navigation,
        true,
        &["arrowleft"],
    ),
    editable(
        "next",
        "Image suivante",
        PhotoCompare,
        Navigation,
        true,
        &["arrowright"],
    ),
    editable(
        "favorite",
        "Ajouter ou retirer des favoris",
        Viewport,
        File,
        false,
        &["f"],
    ),
    editable(
        "rotate-clockwise",
        "Rotation à droite",
        Viewport,
        File,
        false,
        &["r"],
    ),
    editable(
        "rotate-counterclockwise",
        "Rotation à gauche",
        Viewport,
        File,
        false,
        &["shift+r"],
    ),
    editable(
        "zoom-in",
        "Agrandir",
        Viewport,
        Display,
        true,
        &["+", "primary++"],
    ),
    editable(
        "zoom-out",
        "Réduire",
        Viewport,
        Display,
        true,
        &["-", "primary+-"],
    ),
    editable("fit", "Ajuster", Viewport, Display, false, &["primary+0"]),
    editable("actual", "100 %", PhotoCompare, Display, false, &["primary+1"]),
    editable(
        "toggle-inspect",
        "Ajuster / 100 %",
        PhotoCompare,
        Display,
        false,
        &["z"],
    ),
    editable("inspector", "Informations", Viewport, Display, false, &["i"]),
    editable("slideshow", "Diaporama", PhotoCompare, Display, false, &["s"]),
    editable("compare", "Comparer", PhotoCompare, Navigation, false, &["c"]),
    editable("fill", "Remplir", PhotoCompare, Display, false, &["primary+2"]),
    editable(
        "first",
        "Première image",
        PhotoCompare,
        Navigation,
        false,
        &["home"],
    ),
    editable(
        "last",
        "Dernière image",
        PhotoCompare,
        Navigation,
        false,
        &["end"],
    ),
    editable(
        "pan-up",
        "Déplacer la vue vers le haut",
        PhotoCompare,
        Navigation,
        true,
        &["alt+arrowup"],
    ),
    editable(
        "pan-down",
        "Déplacer la vue vers le bas",
        PhotoCompare,
        Navigation,
        true,
        &["alt+arrowdown"],
    ),
    editable(
        "pan-left",
        "Déplacer la vue vers la gauche",
        PhotoCompare,
        Navigation,
        true,
        &["alt+arrowleft"],
    ),
    editable(
        "pan-right",
        "Déplacer la vue vers la droite",
        PhotoCompare,
        Navigation,
        true,
        &["alt+arrowright"],
    ),
    editable("crop", "Recadrer", Viewport, File, false, &["shift+c"]),
    editable("rename", "Renommer", Viewport, File, false, &["f2"]),
    editable(
        "photo-zen",
        "Image seule / restaurer l’interface",
        PhotoCompare,
        Display,
        false,
        &["h"],
    ),
    editable(
        "filmstrip",
        "Afficher ou masquer la pellicule",
        PhotoCompare,
        Display,
        false,
        &["t"],
    ),
    editable(
        "background",
        "Changer le fond Photo",
        PhotoCompare,
        Display,
        false,
        &["b"],
    ),
    fixed("open-image", "Ouvrir une image", Global, File, &["primary+o"]),
    fixed(
        "open-folder",
        "Ajouter un dossier",
        Global,
        File,
        &["primary+shift+o"],
    ),
    fixed("find", "Rechercher des images", Global, Interface, &["primary+f"]),
    fixed(
        "palette",
        "Palette de commandes",
        Global,
        Interface,
        &["primary+k"],
    ),
    fixed("preferences", "Préférences", Global, Interface, &["primary+,"]),
    fixed(
        "diagnostics",
        "Journal de diagnostic",
        Global,
        Interface,
        &["primary+alt+j"],
    ),
    Shortcut {
        mac_keys: Some(&["primary+control+f", "f11"]),
        ..fixed("fullscreen", "Plein écran", Global, Display, &["f11"])
    },
    fixed(
        "reveal",
        "Révéler dans le dossier",
        Global,
        File,
        &["primary+alt+r"],
    ),
    fixed("copy-path", "Copier le chemin", Global, File, &["primary+alt+c"]),
    Shortcut {
        windows_keys: Some(&["delete", "primary+backspace"]),
        ..fixed(
            "trash",
            "Mettre à la corbeille",
            Global,
            File,
            &["primary+backspace"],
        )
    },
    fixed(
        "undo-trash",
        "Annuler la corbeille",
        PhotoCompare,
        File,
        &["primary+z"],
    ),
    fixed("close", "Fermer", Global, Interface, &["escape"]),
    fixed("preview", "Aperçu Photo", PhotoCompare, Navigation, &[" "]),
    fixed(
        "select-all",
        "Sélectionner tout",
        Viewport,
        Navigation,
        &["primary+a"],
    ),
    fixed("undo-canvas", "Annuler le canvas", Canvas, File, &["primary+z"]),
    fixed(
        "redo-canvas",
        "Rétablir le canvas",
        Canvas,
        File,
        &["primary+shift+z"],
    ),
    fixed("help", "Aide des raccourcis", Global, Interface, &["?"]),
];

/// Shortcuts of the preview that the V1 registry does not have.
pub const V2_SHORTCUTS: &[Shortcut] = &[
    fixed(
        "sidebar",
        "Afficher ou masquer la barre latérale",
        Global,
        Interface,
        &["primary+b"],
    ),
    fixed(
        "theme",
        "Basculer le thème clair / sombre",
        Global,
        Interface,
        &["primary+shift+l"],
    ),
    fixed("quit", "Quitter", Global, Interface, &["primary+q"]),
];

/// Calibration keys of the phase 1 viewport pattern (manual checks M1–M7). They go away with the calibration
/// pattern, when the renderer of phase 3 replaces it.
pub const CALIBRATION_SHORTCUTS: &[Shortcut] = &[
    fixed(
        "calibration-sidebar",
        "Mire : barre latérale",
        Viewport,
        Display,
        &["s"],
    ),
    fixed(
        "calibration-animation",
        "Mire : animation",
        Viewport,
        Display,
        &["a"],
    ),
    fixed(
        "calibration-popover",
        "Mire : popover au-dessus du viewport",
        Viewport,
        Display,
        &["p"],
    ),
    fixed(
        "calibration-readback",
        "Mire : relecture de la frame",
        Viewport,
        Display,
        &["r"],
    ),
    fixed(
        "calibration-report",
        "Mire : rapport JSON",
        Viewport,
        Display,
        &["d"],
    ),
];

/// Every entry: V1, preview, calibration.
pub fn all_shortcuts() -> impl Iterator<Item = &'static Shortcut> {
    V1_REGISTRY
        .iter()
        .chain(V2_SHORTCUTS)
        .chain(CALIBRATION_SHORTCUTS)
}

/// The entry with `help_id`.
#[must_use]
pub fn shortcut(help_id: &str) -> Option<&'static Shortcut> {
    all_shortcuts().find(|shortcut| shortcut.help_id == help_id)
}

/// Whether this build binds `help_id` to an action.
#[must_use]
pub fn is_bound(help_id: &str) -> bool {
    binding(help_id, "a", None).is_some()
}

/// `key` (V1 syntax) in GPUI keystroke syntax: `primary+shift+o` becomes `secondary-shift-o`.
#[must_use]
pub fn gpui_keystroke(key: &str) -> String {
    let (modifiers, key) = split(key);
    let mut parts: Vec<&str> = modifiers
        .iter()
        .map(|modifier| match *modifier {
            "primary" => "secondary",
            "control" => "ctrl",
            other => other,
        })
        .collect();
    parts.push(match key {
        "arrowleft" => "left",
        "arrowright" => "right",
        "arrowup" => "up",
        "arrowdown" => "down",
        " " => "space",
        other => other,
    });
    parts.join("-")
}

/// Splits a V1 key into its modifiers and its key. `+` is a key when it comes last: `primary++`.
fn split(key: &str) -> (Vec<&str>, &str) {
    if key == "+" {
        return (Vec::new(), "+");
    }
    let (modifiers, key) = key.strip_suffix("++").map_or_else(
        || key.rsplit_once('+').unwrap_or(("", key)),
        |modifiers| (modifiers, "+"),
    );
    let modifiers = modifiers
        .split('+')
        .filter(|modifier| !modifier.is_empty())
        .collect();
    (modifiers, key)
}

/// `key` (V1 syntax) as shown in menus and the help: `⇧⌘O` on macOS, `Ctrl+Maj+O` elsewhere.
#[must_use]
pub fn display_keys(key: &str, mac: bool) -> String {
    let (modifiers, key) = split(key);
    let key = match key {
        "arrowleft" => "←".to_owned(),
        "arrowright" => "→".to_owned(),
        "arrowup" => "↑".to_owned(),
        "arrowdown" => "↓".to_owned(),
        "enter" => if mac { "↩" } else { "Entrée" }.to_owned(),
        "escape" => "Échap".to_owned(),
        "backspace" => if mac { "⌫" } else { "Retour arrière" }.to_owned(),
        "delete" => "Suppr".to_owned(),
        "home" => "Début".to_owned(),
        "end" => "Fin".to_owned(),
        " " => "Espace".to_owned(),
        other => other.to_uppercase(),
    };
    if mac {
        let mut text = String::new();
        for (modifier, glyph) in [("control", "⌃"), ("alt", "⌥"), ("shift", "⇧"), ("primary", "⌘")] {
            if modifiers.contains(&modifier) {
                text.push_str(glyph);
            }
        }
        text + &key
    } else {
        let mut parts: Vec<&str> = Vec::new();
        for (modifier, name) in [
            ("primary", "Ctrl"),
            ("control", "Ctrl"),
            ("alt", "Alt"),
            ("shift", "Maj"),
        ] {
            if modifiers.contains(&modifier) && !parts.contains(&name) {
                parts.push(name);
            }
        }
        parts.push(&key);
        parts.join("+")
    }
}

/// The context a key belongs to: plain keys type text, so they are shortcuts only in the panes.
#[must_use]
pub fn context_for(key: &str) -> &'static str {
    let (modifiers, key) = split(key);
    let chord = modifiers
        .iter()
        .any(|modifier| matches!(*modifier, "primary" | "control" | "alt"));
    let function_key = key.len() > 1 && key.starts_with('f') && key[1..].chars().all(|c| c.is_ascii_digit());
    if chord || function_key {
        VIEWER_CONTEXT
    } else {
        PANE_CONTEXT
    }
}

/// The binding of `help_id` to its action, or `None` when this build has no such action yet.
fn binding(help_id: &str, keystroke: &str, context: Option<&str>) -> Option<KeyBinding> {
    Some(match help_id {
        "find" => KeyBinding::new(keystroke, FocusSearch, context),
        "palette" => KeyBinding::new(keystroke, OpenPalette, context),
        "help" => KeyBinding::new(keystroke, ShowShortcutHelp, context),
        "close" => KeyBinding::new(keystroke, CloseOverlay, context),
        "fullscreen" => KeyBinding::new(keystroke, ToggleFullscreen, context),
        "diagnostics" => KeyBinding::new(keystroke, ShowDiagnostics, context),
        "sidebar" | "calibration-sidebar" => KeyBinding::new(keystroke, ToggleSidebar, context),
        "theme" => KeyBinding::new(keystroke, ToggleTheme, context),
        "open-image" => KeyBinding::new(keystroke, OpenImage, context),
        "next" => KeyBinding::new(keystroke, NextPhoto, context),
        "previous" => KeyBinding::new(keystroke, PreviousPhoto, context),
        "zoom-in" => KeyBinding::new(keystroke, ZoomIn, context),
        "zoom-out" => KeyBinding::new(keystroke, ZoomOut, context),
        "fit" => KeyBinding::new(keystroke, FitPhoto, context),
        "actual" => KeyBinding::new(keystroke, ActualSize, context),
        "toggle-inspect" => KeyBinding::new(keystroke, ToggleFit, context),
        "quit" => KeyBinding::new(keystroke, Quit, context),
        "calibration-animation" => KeyBinding::new(keystroke, ToggleAnimation, context),
        "calibration-popover" => KeyBinding::new(keystroke, TogglePopover, context),
        "calibration-readback" => KeyBinding::new(keystroke, ReadBack, context),
        "calibration-report" => KeyBinding::new(keystroke, WriteReport, context),
        _ => return None,
    })
}

/// The bindings of every entry this build implements, for `mac` or the other platforms.
#[must_use]
pub fn key_bindings(mac: bool) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for shortcut in all_shortcuts() {
        for key in shortcut.platform_keys(mac) {
            // `?` is Shift-/ on the layouts GPUI matches by key code; bind both spellings.
            let keystrokes: &[&str] = if *key == "?" { &["?", "shift-/"] } else { &[] };
            let converted = gpui_keystroke(key);
            let keystrokes = if keystrokes.is_empty() {
                vec![converted.as_str()]
            } else {
                keystrokes.to_vec()
            };
            for keystroke in keystrokes {
                if let Some(binding) = binding(shortcut.help_id, keystroke, Some(context_for(key))) {
                    bindings.push(binding);
                }
            }
        }
    }
    bindings
}
