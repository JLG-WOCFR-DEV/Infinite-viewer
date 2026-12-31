//! Builds the Blood session library and links it into the app.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let root = manifest.join("../..");
    let workspace = root.join("blood");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    // `scripts/setup-blood.sh` installs the pinned compiler here; BLOOD names another one.
    let blood = std::env::var_os("BLOOD").map_or_else(|| root.join(".cache/blood/blood"), PathBuf::from);
    println!("cargo:rerun-if-env-changed=BLOOD");
    println!("cargo:rerun-if-changed={}", workspace.display());
    assert!(
        Path::new(&blood).is_file(),
        "the Blood compiler is missing: run `sh scripts/setup-blood.sh`"
    );
    let library = out.join("libiv_session.a");
    let status = Command::new(&blood)
        .current_dir(&workspace)
        .args(["--db"])
        .arg(out.join("blood-db"))
        .args([
            "build",
            "session",
            "--emit",
            "staticlib",
            "--rt-prefix",
            "iv_blood",
            "-o",
        ])
        .arg(&library)
        .status();
    assert!(
        status.is_ok_and(|status| status.success()),
        "the Blood session library does not build"
    );
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=iv_session");
}
