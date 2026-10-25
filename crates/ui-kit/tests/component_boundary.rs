//! Guard for ADR 0035: only `crates/ui-kit` may name GPUI Kit or GPUI Component. Every other v2 crate imports
//! `ui-kit`, so a GPUI Kit upgrade or a switch to GPUI Base touches one crate.

use std::fs;
use std::path::{Path, PathBuf};

/// v2 members other than ui-kit, relative to the workspace root.
const V2_MEMBERS: &[&str] = &[
    "apps/viewer-gpui",
    "crates/viewport-surface",
    "crates/decoded-image",
];
const FORBIDDEN_IN_SOURCE: &[&str] = &["gpui_component", "gpui_kit"];
const FORBIDDEN_IN_MANIFEST: &[&str] = &["gpui-component", "gpui-kit"];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(directory: &Path, extension: &str, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                files(&path, extension, found);
            }
        } else if path
            .extension()
            .is_some_and(|found_extension| found_extension == extension)
        {
            found.push(path);
        }
    }
}

fn offenders(member: &str) -> Vec<String> {
    let root = workspace_root().join(member);
    let mut sources = Vec::new();
    files(&root, "rs", &mut sources);
    let mut offenders = Vec::new();
    for path in sources {
        let content = fs::read_to_string(&path).unwrap_or_default();
        for (number, line) in content.lines().enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            if FORBIDDEN_IN_SOURCE.iter().any(|name| code.contains(name)) {
                offenders.push(format!("{}:{}: {}", path.display(), number + 1, line.trim()));
            }
        }
    }
    let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    for (number, line) in manifest.lines().enumerate() {
        let entry = line.split('#').next().unwrap_or_default();
        if FORBIDDEN_IN_MANIFEST.iter().any(|name| entry.contains(name)) {
            offenders.push(format!("{member}/Cargo.toml:{}: {}", number + 1, line.trim()));
        }
    }
    offenders
}

#[test]
fn only_ui_kit_names_gpui_kit_or_gpui_component() {
    let mut scanned = 0;
    let mut found = Vec::new();
    for member in V2_MEMBERS {
        assert!(
            workspace_root().join(member).join("Cargo.toml").is_file(),
            "{member} moved: update the guard"
        );
        scanned += 1;
        found.extend(offenders(member));
    }
    assert_eq!(scanned, V2_MEMBERS.len());
    assert!(found.is_empty(), "import ui-kit instead:\n{}", found.join("\n"));
}

#[test]
fn the_guard_detects_a_direct_import() {
    let line = "use gpui_component::button::Button;";
    assert!(FORBIDDEN_IN_SOURCE.iter().any(|name| line.contains(name)));
    let comment = "// gpui_component is wrapped by ui-kit";
    assert!(
        !FORBIDDEN_IN_SOURCE
            .iter()
            .any(|name| comment.split("//").next().unwrap_or_default().contains(name))
    );
}
