//! Shared filesystem layout for the file-type host, supervisor and worker.
//!
//! This module derives locations only. It performs no I/O and does not authenticate a bundle or
//! an artifact. Callers retain their integrity checks before native loading or process creation.

#![deny(missing_docs)]

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// Derives the one runtime directory associated with an executable directory on this platform.
///
/// On macOS, `*.app/Contents/MacOS` uses its sibling `Contents/Frameworks`. No adjacent fallback is
/// returned for that layout. Standalone stages and other platforms keep their adjacent runtime.
/// Relative paths, parent traversal and malformed macOS `Contents/MacOS` layouts are rejected.
#[must_use]
pub fn runtime_directory(executable_directory: &Path) -> Option<PathBuf> {
    derive_runtime_directory(executable_directory, cfg!(target_os = "macos"))
}

fn derive_runtime_directory(directory: &Path, macos: bool) -> Option<PathBuf> {
    if !directory.is_absolute() || directory.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    if macos
        && directory.file_name() == Some(OsStr::new("MacOS"))
        && let Some(contents) = directory.parent()
        && contents.file_name() == Some(OsStr::new("Contents"))
    {
        if contents.parent()?.extension() != Some(OsStr::new("app")) {
            return None;
        }
        Some(contents.join("Frameworks"))
    } else {
        Some(directory.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        std::env::temp_dir().join("file-type-layout")
    }

    #[test]
    fn macos_bundle_uses_frameworks_even_when_renamed_or_moved() {
        for app in ["Viewer.app", "Gallery renamed.app", "nested/Another.app"] {
            let contents = root().join(app).join("Contents");
            assert_eq!(
                derive_runtime_directory(&contents.join("MacOS"), true),
                Some(contents.join("Frameworks"))
            );
        }
    }

    #[test]
    fn standalone_stages_remain_adjacent_on_every_platform() {
        for macos in [false, true] {
            for stage in ["stage", "MacOS", "contents/MacOS"] {
                let directory = root().join(stage);
                assert_eq!(derive_runtime_directory(&directory, macos), Some(directory));
            }
        }
    }

    #[test]
    fn non_macos_does_not_reinterpret_bundle_shaped_paths() {
        let directory = root().join("Viewer.app/Contents/MacOS");
        assert_eq!(derive_runtime_directory(&directory, false), Some(directory));
    }

    #[test]
    fn malformed_macos_bundle_is_rejected() {
        assert_eq!(
            derive_runtime_directory(&root().join("not-an-app/Contents/MacOS"), true),
            None
        );
    }

    #[test]
    fn relative_and_parent_traversal_paths_are_rejected() {
        for directory in [PathBuf::from("relative"), root().join("../elsewhere")] {
            for macos in [false, true] {
                assert_eq!(derive_runtime_directory(&directory, macos), None);
            }
        }
    }

    #[test]
    fn public_resolution_uses_the_current_platform() {
        let directory = root().join("Viewer.app/Contents/MacOS");
        assert_eq!(
            runtime_directory(&directory),
            derive_runtime_directory(&directory, cfg!(target_os = "macos"))
        );
    }
}
