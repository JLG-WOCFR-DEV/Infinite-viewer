use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};

const BENCH_PROFILE_ROOT_ENV: &str = "INFINITE_VIEWER_BENCH_PROFILE_ROOT";
const BENCH_PROFILE_PREFIX: &str = "infinite-viewer-production-idle-";
#[cfg(feature = "e2e")]
const TEST_PROFILE_ROOT_ENV: &str = "INFINITE_VIEWER_TEST_PROFILE_ROOT";
#[cfg(feature = "e2e")]
const TEST_PROFILE_PREFIX: &str = "infinite-viewer-e2e-profile-";

pub fn app_data_directory(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(root) = isolated_profile_root()? {
        return Ok(root.join("app-data"));
    }
    app.path()
        .app_data_dir()
        .map_err(|error| format!("failed to resolve Infinite Viewer app data directory: {error}"))
}

pub fn app_cache_directory(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(root) = isolated_profile_root()? {
        return Ok(root.join("app-cache"));
    }
    app.path()
        .app_cache_dir()
        .map_err(|error| format!("failed to resolve Infinite Viewer app cache directory: {error}"))
}

fn isolated_profile_root() -> Result<Option<PathBuf>, String> {
    #[cfg(feature = "e2e")]
    if let Some(root) = validated_profile_root(
        env::var_os(TEST_PROFILE_ROOT_ENV),
        &env::temp_dir(),
        TEST_PROFILE_PREFIX,
    )
    .map_err(|error| format!("{TEST_PROFILE_ROOT_ENV} is invalid: {error}"))?
    {
        return Ok(Some(root));
    }
    benchmark_profile_root()
}

fn benchmark_profile_root() -> Result<Option<PathBuf>, String> {
    validated_profile_root(
        env::var_os(BENCH_PROFILE_ROOT_ENV),
        &env::temp_dir(),
        BENCH_PROFILE_PREFIX,
    )
    .map_err(|error| format!("{BENCH_PROFILE_ROOT_ENV} is invalid: {error}"))
}

fn validated_profile_root(
    candidate: Option<OsString>,
    temporary_root: &Path,
    expected_prefix: &str,
) -> Result<Option<PathBuf>, String> {
    let Some(candidate) = candidate else {
        return Ok(None);
    };
    let candidate = PathBuf::from(candidate);
    if !candidate.is_absolute() {
        return Err("the profile root must be an absolute path".to_owned());
    }
    let candidate = fs::canonicalize(candidate)
        .map_err(|error| format!("the profile root must already exist and be resolvable: {error}"))?;
    let temporary_root = fs::canonicalize(temporary_root)
        .map_err(|error| format!("the system temporary directory could not be resolved: {error}"))?;
    let has_expected_name = candidate
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(expected_prefix));
    if !candidate.starts_with(temporary_root) || !has_expected_name {
        return Err(format!(
            "the profile root must be inside the system temporary directory and start with `{expected_prefix}`"
        ));
    }
    Ok(Some(candidate))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use tempfile::tempdir;

    use super::{BENCH_PROFILE_PREFIX, validated_profile_root};

    #[test]
    fn accepts_only_a_named_existing_child_of_the_temporary_root() -> Result<(), Box<dyn std::error::Error>> {
        let temporary_root = tempdir()?;
        let profile = temporary_root.path().join(format!("{BENCH_PROFILE_PREFIX}proof"));
        std::fs::create_dir(&profile)?;

        assert_eq!(
            validated_profile_root(
                Some(profile.as_os_str().to_owned()),
                temporary_root.path(),
                BENCH_PROFILE_PREFIX,
            ),
            Ok(Some(std::fs::canonicalize(profile)?))
        );
        assert_eq!(
            validated_profile_root(None, temporary_root.path(), BENCH_PROFILE_PREFIX),
            Ok(None)
        );
        assert!(
            validated_profile_root(
                Some(OsString::from("relative-profile")),
                temporary_root.path(),
                BENCH_PROFILE_PREFIX,
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn rejects_named_directories_outside_the_temporary_root() -> Result<(), Box<dyn std::error::Error>> {
        let temporary_root = tempdir()?;
        let outside_root = tempdir()?;
        let profile = outside_root.path().join(format!("{BENCH_PROFILE_PREFIX}outside"));
        std::fs::create_dir(&profile)?;

        assert!(
            validated_profile_root(
                Some(profile.into_os_string()),
                temporary_root.path(),
                BENCH_PROFILE_PREFIX,
            )
            .is_err()
        );
        Ok(())
    }

    #[cfg(feature = "e2e")]
    #[test]
    fn accepts_a_named_e2e_profile_but_not_a_benchmark_profile() -> Result<(), Box<dyn std::error::Error>> {
        use super::TEST_PROFILE_PREFIX;

        let temporary_root = tempdir()?;
        let profile = temporary_root.path().join(format!("{TEST_PROFILE_PREFIX}proof"));
        std::fs::create_dir(&profile)?;

        assert_eq!(
            validated_profile_root(
                Some(profile.as_os_str().to_owned()),
                temporary_root.path(),
                TEST_PROFILE_PREFIX,
            ),
            Ok(Some(std::fs::canonicalize(&profile)?))
        );
        assert!(
            validated_profile_root(
                Some(profile.into_os_string()),
                temporary_root.path(),
                BENCH_PROFILE_PREFIX,
            )
            .is_err()
        );
        Ok(())
    }
}
