//! Quiet Gallery light and dark, mapped from `packages/ui/src/theme-colors.ts` (macOS set) onto
//! gpui-component's theme JSON schema. Neutral primary; pastel yellow only for active, focus and
//! selection.

use gpui_kit::App;
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};

pub const QUIET_GALLERY_JSON: &str = include_str!("../assets/quiet-gallery.json");
pub const LIGHT: &str = "Quiet Gallery Light";
pub const DARK: &str = "Quiet Gallery Dark";

pub fn init(cx: &mut App) {
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(QUIET_GALLERY_JSON)
        .expect("Quiet Gallery theme JSON is valid");
    let registry = ThemeRegistry::global(cx);
    let light = registry.themes()[LIGHT].clone();
    let dark = registry.themes()[DARK].clone();
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
    set_mode(ThemeMode::Light, cx);
}

pub fn set_mode(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    cx.refresh_windows();
}

pub fn toggle(cx: &mut App) {
    let next = if Theme::global(cx).mode.is_dark() {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    set_mode(next, cx);
}

pub fn current_name(cx: &App) -> String {
    Theme::global(cx).theme_name().to_string()
}
