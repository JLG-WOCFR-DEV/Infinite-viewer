//! The keymap follows the V1 registry (`apps/desktop/src/shortcut-registry.ts`), which is its specification.

use std::collections::HashMap;
use std::path::Path;

use infinite_viewer_gpui::keymap::{
    self, HelpSection, PANE_CONTEXT, Scope, V1_REGISTRY, VIEWER_CONTEXT, context_for, display_keys,
    gpui_keystroke,
};
use ui_kit::Keystroke;
use ui_kit::gpui::OperatingSystem;

/// One registry entry as written in the TypeScript file.
#[derive(Debug, Default, PartialEq, Eq)]
struct TsEntry {
    help_id: String,
    label: String,
    scope: String,
    section: String,
    editable: bool,
    repeat: bool,
    keys: Vec<String>,
    mac_keys: Option<Vec<String>>,
    windows_keys: Option<Vec<String>>,
}

/// The quoted strings of a TypeScript list or value: `['a', 'b']` gives `a`, `b`.
fn quoted(text: &str) -> Vec<String> {
    text.split('\'')
        .skip(1)
        .step_by(2)
        .map(ToOwned::to_owned)
        .collect()
}

fn field<'a>(block: &'a str, name: &str) -> Option<&'a str> {
    block.lines().find_map(|line| {
        line.trim()
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix(": "))
            .map(|value| value.trim_end_matches(','))
    })
}

/// Entries of the object literal that starts at `marker`, in order.
fn entries(source: &str, marker: &str, editable: bool) -> Vec<TsEntry> {
    let Some(start) = source.find(marker) else {
        return Vec::new();
    };
    let body = &source[start..];
    let end = body.find("\n} as const").unwrap_or(body.len());
    body[..end]
        .split("\n  },")
        .filter(|block| block.contains("helpId"))
        .map(|block| {
            let single = |name| {
                field(block, name)
                    .map(quoted)
                    .and_then(|values| values.into_iter().next())
            };
            let list = |name| field(block, name).map(quoted);
            let keys = if editable {
                let mut keys = vec![single("key").unwrap_or_default()];
                keys.extend(list("aliases").unwrap_or_default());
                keys
            } else {
                list("keys").unwrap_or_default()
            };
            TsEntry {
                help_id: single("helpId").unwrap_or_default(),
                label: single("label").unwrap_or_default(),
                scope: single("scope").unwrap_or_default(),
                section: single("helpSection").unwrap_or_default(),
                editable,
                repeat: field(block, "repeat") == Some("true"),
                keys,
                mac_keys: list("macKeys"),
                windows_keys: list("windowsKeys"),
            }
        })
        .collect()
}

const fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Global => "global",
        Scope::Viewport => "viewport",
        Scope::PhotoCompare => "photo-compare",
        Scope::Canvas => "canvas",
    }
}

const fn section_name(section: HelpSection) -> &'static str {
    match section {
        HelpSection::Navigation => "navigation",
        HelpSection::Display => "display",
        HelpSection::File => "file",
        HelpSection::Interface => "interface",
    }
}

fn owned(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

#[test]
fn the_v1_registry_is_copied_entry_for_entry() -> std::io::Result<()> {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/src/shortcut-registry.ts"),
    )?;
    let mut expected = entries(&source, "EDITABLE_SHORTCUT_REGISTRY = {", true);
    expected.extend(entries(&source, "FIXED_SHORTCUT_REGISTRY = {", false));
    assert_eq!(expected.len(), 45, "the parser lost entries");
    let actual: Vec<TsEntry> = V1_REGISTRY
        .iter()
        .map(|shortcut| TsEntry {
            help_id: shortcut.help_id.to_owned(),
            label: shortcut.label.to_owned(),
            scope: scope_name(shortcut.scope).to_owned(),
            section: section_name(shortcut.section).to_owned(),
            editable: shortcut.editable,
            repeat: shortcut.repeat,
            keys: owned(shortcut.keys),
            mac_keys: shortcut.mac_keys.map(owned),
            windows_keys: shortcut.windows_keys.map(owned),
        })
        .collect();
    for (actual, expected) in actual.iter().zip(&expected) {
        assert_eq!(actual, expected);
    }
    assert_eq!(actual.len(), expected.len());
    Ok(())
}

#[test]
fn v1_keys_convert_to_gpui_keystrokes() {
    for (v1, gpui) in [
        ("primary+shift+o", "secondary-shift-o"),
        ("primary++", "secondary-+"),
        ("+", "+"),
        ("-", "-"),
        ("primary+-", "secondary--"),
        ("alt+arrowup", "alt-up"),
        ("primary+control+f", "secondary-ctrl-f"),
        (" ", "space"),
        ("?", "?"),
        ("shift+r", "shift-r"),
    ] {
        assert_eq!(gpui_keystroke(v1), gpui, "{v1}");
    }
}

#[test]
fn every_key_of_every_entry_parses() {
    for shortcut in keymap::all_shortcuts() {
        for (mac, os) in [(true, OperatingSystem::Mac), (false, OperatingSystem::Linux)] {
            for key in shortcut.platform_keys(mac) {
                let keystroke = gpui_keystroke(key);
                assert!(
                    Keystroke::parse_with_os(&keystroke, os).is_ok(),
                    "{} ({key} -> {keystroke}) does not parse",
                    shortcut.help_id
                );
            }
        }
    }
}

#[test]
fn keys_display_per_platform() {
    assert_eq!(display_keys("primary+shift+o", true), "⇧⌘O");
    assert_eq!(display_keys("primary+shift+o", false), "Ctrl+Maj+O");
    assert_eq!(display_keys("primary+control+f", true), "⌃⌘F");
    assert_eq!(display_keys("primary+alt+j", false), "Ctrl+Alt+J");
    assert_eq!(display_keys("primary++", true), "⌘+");
    assert_eq!(display_keys("escape", false), "Échap");
    assert_eq!(display_keys("?", true), "?");
}

#[test]
fn plain_keys_belong_to_the_panes_and_chords_to_the_window() {
    for key in ["?", "escape", "f", "shift+r", "+", " "] {
        assert_eq!(context_for(key), PANE_CONTEXT, "{key}");
    }
    for key in ["primary+k", "alt+arrowup", "f11", "f2", "primary+control+f"] {
        assert_eq!(context_for(key), VIEWER_CONTEXT, "{key}");
    }
}

#[test]
fn bound_shortcuts_never_share_a_keystroke_in_one_context() {
    for mac in [true, false] {
        let mut seen: HashMap<(String, &str), &str> = HashMap::new();
        for shortcut in keymap::all_shortcuts().filter(|shortcut| keymap::is_bound(shortcut.help_id)) {
            for key in shortcut.platform_keys(mac) {
                let slot = (gpui_keystroke(key), context_for(key));
                let previous = seen.insert(slot.clone(), shortcut.help_id);
                assert!(
                    previous.is_none(),
                    "{} and {previous:?} both bind {slot:?}",
                    shortcut.help_id
                );
            }
        }
    }
}

#[test]
fn the_skeleton_binds_what_it_implements() {
    for help_id in [
        "find",
        "palette",
        "help",
        "close",
        "fullscreen",
        "diagnostics",
        "sidebar",
        "theme",
        "quit",
        // Lot A4: the camera.
        "zoom-in",
        "zoom-out",
        "fit",
        "actual",
        "toggle-inspect",
    ] {
        assert!(keymap::is_bound(help_id), "{help_id} should be bound");
    }
    for help_id in ["open-folder", "rename", "trash", "preferences", "fill"] {
        assert!(!keymap::is_bound(help_id), "{help_id} has no feature yet");
    }
}
