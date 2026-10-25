//! Quiet Gallery rules (AGENTS.md, visual direction), checked on the bundled theme file and on the running theme:
//! light and dark with the same keys, readable text (WCAG 2.1 AA, 4.5:1), no purple accent, and pastel yellow only
//! for active state, focus and selection.

#![allow(
    clippy::panic,
    clippy::suboptimal_flops,
    reason = "GPUI test functions report failure by panicking; the WCAG formulas keep their published order"
)]

use std::collections::BTreeSet;

use gpui_kit::TestAppContext;
use serde_json::Value;
use ui_kit::theme::{self, DARK_THEME_NAME, LIGHT_THEME_NAME, Mode};

/// Keys allowed to carry pastel yellow: active, focus and selection states, and the drag/drop and value-bar states
/// that render a selection. `warning.*` is an amber status colour, not an accent.
const PASTEL_YELLOW_ALLOWED: &[&str] = &[
    "base.yellow",
    "base.yellow.light",
    "drag_border",
    "drop_target.background",
    "list.active.background",
    "list.active.border",
    "progress_bar.background",
    "ring",
    "selection.background",
    "sidebar.accent.background",
    "sidebar.primary.background",
    "slider.bar.background",
    "table.active.background",
    "table.active.border",
    "warning.background",
];

#[derive(Clone, Copy, Debug)]
struct Rgba {
    red: f64,
    green: f64,
    blue: f64,
    alpha: f64,
}

fn parse(hex: &str) -> Rgba {
    let hex = hex.trim_start_matches('#');
    let channel = |index: usize| {
        hex.get(index..index + 2)
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            .map_or(f64::NAN, |value| f64::from(value) / 255.0)
    };
    Rgba {
        red: channel(0),
        green: channel(2),
        blue: channel(4),
        alpha: if hex.len() == 8 { channel(6) } else { 1.0 },
    }
}

/// `top` composited over an opaque `bottom`.
fn over(top: Rgba, bottom: Rgba) -> Rgba {
    let mix = |a: f64, b: f64| a * top.alpha + b * (1.0 - top.alpha);
    Rgba {
        red: mix(top.red, bottom.red),
        green: mix(top.green, bottom.green),
        blue: mix(top.blue, bottom.blue),
        alpha: 1.0,
    }
}

fn luminance(color: Rgba) -> f64 {
    let linear = |c: f64| {
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.red) + 0.7152 * linear(color.green) + 0.0722 * linear(color.blue)
}

fn contrast(a: Rgba, b: Rgba) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Hue in degrees, saturation and lightness (HSL).
fn hsl(color: Rgba) -> (f64, f64, f64) {
    let max = color.red.max(color.green).max(color.blue);
    let min = color.red.min(color.green).min(color.blue);
    let lightness = f64::midpoint(max, min);
    let delta = max - min;
    if delta < 1e-9 {
        return (0.0, 0.0, lightness);
    }
    let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
    let hue = if (max - color.red).abs() < 1e-12 {
        60.0 * ((color.green - color.blue) / delta).rem_euclid(6.0)
    } else if (max - color.green).abs() < 1e-12 {
        60.0 * ((color.blue - color.red) / delta + 2.0)
    } else {
        60.0 * ((color.red - color.green) / delta + 4.0)
    };
    (hue, saturation, lightness)
}

fn themes() -> Vec<Value> {
    let file: Value = serde_json::from_str(theme::QUIET_GALLERY_JSON).unwrap_or(Value::Null);
    file.get("themes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn colors(theme: &Value) -> Vec<(String, String)> {
    theme
        .get("colors")
        .and_then(Value::as_object)
        .map(|colors| {
            colors
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|hex| (key.clone(), hex.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

fn color(theme: &Value, key: &str) -> Rgba {
    parse(
        theme
            .pointer(&format!("/colors/{}", key.replace('/', "~1")))
            .and_then(Value::as_str)
            .unwrap_or("#"),
    )
}

#[test]
fn light_and_dark_themes_have_the_same_keys() {
    let themes = themes();
    assert_eq!(themes.len(), 2);
    let names: BTreeSet<&str> = themes.iter().filter_map(|theme| theme["name"].as_str()).collect();
    assert_eq!(names, BTreeSet::from([LIGHT_THEME_NAME, DARK_THEME_NAME]));
    let modes: BTreeSet<&str> = themes.iter().filter_map(|theme| theme["mode"].as_str()).collect();
    assert_eq!(modes, BTreeSet::from(["dark", "light"]));
    let keys: Vec<BTreeSet<String>> = themes
        .iter()
        .map(|theme| colors(theme).into_iter().map(|(key, _)| key).collect())
        .collect();
    assert_eq!(keys[0], keys[1]);
    for theme in &themes {
        for (key, hex) in colors(theme) {
            let parsed = parse(&hex);
            assert!(
                [parsed.red, parsed.green, parsed.blue, parsed.alpha]
                    .iter()
                    .all(|c| c.is_finite()),
                "{key} = {hex}"
            );
        }
    }
}

#[test]
fn text_meets_wcag_aa_on_rest_and_selected_surfaces() {
    for theme in themes() {
        let name = theme["name"].as_str().unwrap_or_default().to_owned();
        let background = color(&theme, "background");
        let selected = over(
            color(&theme, "table.active.background"),
            color(&theme, "table.background"),
        );
        let pairs = [
            ("foreground / background", color(&theme, "foreground"), background),
            (
                "muted / background",
                color(&theme, "muted.foreground"),
                background,
            ),
            ("foreground / selected row", color(&theme, "foreground"), selected),
            (
                "muted / selected row",
                color(&theme, "muted.foreground"),
                selected,
            ),
            (
                "active foreground / active",
                color(&theme, "sidebar.primary.foreground"),
                color(&theme, "sidebar.primary.background"),
            ),
            (
                "primary foreground / primary",
                color(&theme, "primary.foreground"),
                color(&theme, "primary.background"),
            ),
        ];
        for (pair, text, surface) in pairs {
            let ratio = contrast(text, surface);
            assert!(ratio >= 4.5, "{name}: {pair} contrast {ratio:.2} < 4.5");
        }
        let text_selection = over(color(&theme, "selection.background"), background);
        let ratio = contrast(color(&theme, "foreground"), text_selection);
        assert!(
            ratio >= 4.5,
            "{name}: text on selection highlight {ratio:.2} < 4.5"
        );
        let indicator = color(&theme, "table.active.border");
        for (surface_name, surface) in [
            ("table", color(&theme, "table.background")),
            ("selected row", selected),
        ] {
            let ratio = contrast(indicator, surface);
            assert!(
                ratio >= 3.0,
                "{name}: selection mark on {surface_name} {ratio:.2} < 3 (WCAG 1.4.11)"
            );
        }
        let ring = contrast(color(&theme, "ring"), background);
        assert!(
            ring >= 3.0,
            "{name}: focus ring contrast {ring:.2} < 3 (WCAG 1.4.11)"
        );
    }
}

#[test]
fn no_purple_accent() {
    for theme in themes() {
        for (key, hex) in colors(&theme) {
            let (hue, saturation, _) = hsl(parse(&hex));
            assert!(
                !((250.0..=330.0).contains(&hue) && saturation > 0.15),
                "{}: {key} = {hex} is purple",
                theme["name"]
            );
        }
    }
}

#[test]
fn pastel_yellow_is_reserved_for_active_focus_and_selection() {
    for theme in themes() {
        for (key, hex) in colors(&theme) {
            let (hue, saturation, lightness) = hsl(parse(&hex));
            let pastel_yellow = (40.0..=65.0).contains(&hue) && saturation > 0.3 && lightness > 0.55;
            assert!(
                !pastel_yellow || PASTEL_YELLOW_ALLOWED.contains(&key.as_str()),
                "{}: {key} = {hex} uses pastel yellow outside active, focus and selection",
                theme["name"]
            );
        }
    }
}

#[gpui_kit::test]
#[allow(
    clippy::needless_pass_by_ref_mut,
    reason = "the GPUI test harness passes a mutable context"
)]
fn installed_theme_switches_between_light_and_dark(cx: &mut TestAppContext) {
    let light = cx.update(|cx| {
        ui_kit::init(Mode::Light, cx).map(|()| (theme::mode(cx), theme::current_name(cx), theme::palette(cx)))
    });
    let Ok((mode, name, light_palette)) = light else {
        panic!("the bundled theme must load: {light:?}");
    };
    assert_eq!(mode, Mode::Light);
    assert_eq!(name, LIGHT_THEME_NAME);
    let (mode, name, dark_palette) = cx.update(|cx| {
        theme::toggle(cx);
        (theme::mode(cx), theme::current_name(cx), theme::palette(cx))
    });
    assert_eq!(mode, Mode::Dark);
    assert_eq!(name, DARK_THEME_NAME);
    assert_ne!(light_palette.background, dark_palette.background);
    assert_ne!(light_palette.foreground, dark_palette.foreground);
}
