use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};

const BENCH_PROFILE_ROOT_ENV: &str = "INFINITE_VIEWER_BENCH_PROFILE_ROOT";
const BENCH_PROFILE_PREFIX: &str = "infinite-viewer-production-idle-";

pub fn app_data_directory(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(root) = benchmark_profile_root() {
        return Ok(root.join("app-data"));
    }
    app.path()
        .app_data_dir()
        .map_err(|error| format!("failed to resolve Infinite Viewer app data directory: {error}"))
}

pub fn app_cache_directory(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(root) = benchmark_profile_root() {
        return Ok(root.join("app-cache"));
    }
    app.path()
        .app_cache_dir()
        .map_err(|error| format!("failed to resolve Infinite Viewer app cache directory: {error}"))
}

fn benchmark_profile_root() -> Option<PathBuf> {
    validated_benchmark_profile_root(env::var_os(BENCH_PROFILE_ROOT_ENV), &env::temp_dir())
}

fn validated_benchmark_profile_root(candidate: Option<OsString>, temporary_root: &Path) -> Option<PathBuf> {
    let candidate = PathBuf::from(candidate?);
    if !candidate.is_absolute() {
        return None;
    }
    let candidate = fs::canonicalize(candidate).ok()?;
    let temporary_root = fs::canonicalize(temporary_root).ok()?;
    let has_expected_name = candidate
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(BENCH_PROFILE_PREFIX));
    (candidate.starts_with(temporary_root) && has_expected_name).then_some(candidate)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use tempfile::tempdir;

    use super::{BENCH_PROFILE_PREFIX, validated_benchmark_profile_root};

    #[test]
    fn accepts_only_a_named_existing_child_of_the_temporary_root() -> Result<(), Box<dyn std::error::Error>> {
        let temporary_root = tempdir()?;
        let profile = temporary_root.path().join(format!("{BENCH_PROFILE_PREFIX}proof"));
        std::fs::create_dir(&profile)?;

        assert_eq!(
            validated_benchmark_profile_root(Some(profile.as_os_str().to_owned()), temporary_root.path()),
            Some(std::fs::canonicalize(profile)?)
        );
        assert_eq!(
            validated_benchmark_profile_root(None, temporary_root.path()),
            None
        );
        assert_eq!(
            validated_benchmark_profile_root(Some(OsString::from("relative-profile")), temporary_root.path()),
            None
        );
        Ok(())
    }

    #[test]
    fn rejects_named_directories_outside_the_temporary_root() -> Result<(), Box<dyn std::error::Error>> {
        let temporary_root = tempdir()?;
        let outside_root = tempdir()?;
        let profile = outside_root.path().join(format!("{BENCH_PROFILE_PREFIX}outside"));
        std::fs::create_dir(&profile)?;

        assert_eq!(
            validated_benchmark_profile_root(Some(profile.into_os_string()), temporary_root.path()),
            None
        );
        Ok(())
    }
}
