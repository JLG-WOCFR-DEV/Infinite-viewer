//! Quiet Gallery, light and dark (AGENTS.md, visual direction).
//!
//! The values come from the V1 colour sets (`packages/ui/src/theme-colors.ts`, macOS set), mapped onto GPUI
//! Component's theme schema in `assets/quiet-gallery.json`. The primary is neutral; pastel yellow is reserved for
//! active state, focus and selection, and the theme tests enforce it.

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Hsla, WindowAppearance};

/// The theme file, in GPUI Component's JSON schema.
pub const QUIET_GALLERY_JSON: &str = include_str!("../assets/quiet-gallery.json");
pub const LIGHT_THEME_NAME: &str = "Quiet Gallery Light";
pub const DARK_THEME_NAME: &str = "Quiet Gallery Dark";

/// Light or dark appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Light,
    Dark,
}

/// Semantic colours for chrome code that draws its own surfaces (the viewport window, custom panels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// Window and panel background.
    pub background: Hsla,
    /// Side panels and toolbars.
    pub panel: Hsla,
    pub border: Hsla,
    pub foreground: Hsla,
    pub muted_foreground: Hsla,
    /// Pastel yellow for the active item; use with [`Self::active_foreground`].
    pub active: Hsla,
    pub active_foreground: Hsla,
    /// Neutral surface of selected rows (V1 `surfaceSelected`).
    pub selection: Hsla,
    /// Selection mark beside a selected row: pastel yellow in dark mode, its darker ink in light mode, so it keeps
    /// 3:1 against the row (WCAG 1.4.11).
    pub selection_indicator: Hsla,
    /// Focus ring.
    pub focus_ring: Hsla,
}

/// Loads both themes and applies `mode`.
///
/// # Errors
///
/// Returns an error when the bundled theme file does not parse or lacks one of the two themes.
pub fn install(mode: Mode, cx: &mut App) -> anyhow::Result<()> {
    ThemeRegistry::global_mut(cx).load_themes_from_str(QUIET_GALLERY_JSON)?;
    let registry = ThemeRegistry::global(cx);
    let light = registry
        .themes()
        .get(LIGHT_THEME_NAME)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("missing theme {LIGHT_THEME_NAME}"))?;
    let dark = registry
        .themes()
        .get(DARK_THEME_NAME)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("missing theme {DARK_THEME_NAME}"))?;
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
    set_mode(mode, cx);
    Ok(())
}

/// Switches the appearance and repaints every window.
pub fn set_mode(mode: Mode, cx: &mut App) {
    Theme::change(
        match mode {
            Mode::Light => ThemeMode::Light,
            Mode::Dark => ThemeMode::Dark,
        },
        None,
        cx,
    );
    cx.refresh_windows();
}

/// The current appearance.
#[must_use]
pub fn mode(cx: &App) -> Mode {
    if Theme::global(cx).mode.is_dark() {
        Mode::Dark
    } else {
        Mode::Light
    }
}

/// The appearance the operating system asks for.
#[must_use]
pub fn system_mode(cx: &App) -> Mode {
    match cx.window_appearance() {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Mode::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => Mode::Light,
    }
}

/// Switches between light and dark.
pub fn toggle(cx: &mut App) {
    let next = match mode(cx) {
        Mode::Light => Mode::Dark,
        Mode::Dark => Mode::Light,
    };
    set_mode(next, cx);
}

/// Name of the theme in use, for diagnostics.
#[must_use]
pub fn current_name(cx: &App) -> String {
    Theme::global(cx).theme_name().to_string()
}

/// Semantic colours of the current theme.
#[must_use]
pub fn palette(cx: &App) -> Palette {
    let colors = &cx.theme().colors;
    Palette {
        background: colors.background,
        panel: colors.sidebar,
        border: colors.border,
        foreground: colors.foreground,
        muted_foreground: colors.muted_foreground,
        active: colors.sidebar_primary,
        active_foreground: colors.sidebar_primary_foreground,
        selection: colors.table_active,
        selection_indicator: colors.table_active_border,
        focus_ring: colors.ring,
    }
}
