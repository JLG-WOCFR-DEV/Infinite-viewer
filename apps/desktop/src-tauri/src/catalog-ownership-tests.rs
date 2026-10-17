//! Exercise the actual startup preparation, without starting a window or `WebView`.
#[cfg(unix)]
use super::canonical_catalog_path;
use super::{CatalogMigrationError, prepare_catalog_database};
use catalog_store::CatalogLeaseError;
#[cfg(unix)]
use catalog_store::{CatalogStore, CatalogStoreConfig};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;
const CHILD_TEST: &str = "catalog_migration::ownership_tests::catalog_owner_child";

struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn owner_child(folder: &Path, barrier: &Path) -> Result<OwnedChild, Box<dyn std::error::Error>> {
    let mut child = OwnedChild(
        Command::new(std::env::current_exe()?)
            .args([CHILD_TEST, "--exact", "--ignored"])
            .env("INFINITE_VIEWER_OWNER_TEST_FOLDER", folder)
            .env("INFINITE_VIEWER_OWNER_TEST_BARRIER", barrier)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !barrier.is_file() {
        if child.0.try_wait()?.is_some() {
            return Err("catalogue owner child exited before admission".into());
        }
        if Instant::now() >= deadline {
            return Err("catalogue owner child barrier timed out".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(child)
}

#[test]
#[ignore = "owned subprocess invoked by catalogue ownership tests"]
fn catalog_owner_child() -> TestResult {
    let folder = std::env::var_os("INFINITE_VIEWER_OWNER_TEST_FOLDER").ok_or("missing test folder")?;
    let barrier = std::env::var_os("INFINITE_VIEWER_OWNER_TEST_BARRIER").ok_or("missing barrier")?;
    let owner = prepare_catalog_database(Path::new(&folder))?;
    owner.retain_until_process_exit()?;
    owner.retain_until_process_exit()?;
    // Simulate managed state disappearing while the process (and its workers)
    // is still alive. Only this child initializes the process-wide cell.
    drop(owner);
    std::fs::write(barrier, b"catalogue startup admitted")?;
    let mut release = [0_u8];
    std::io::stdin().read_exact(&mut release)?;
    Ok(())
}

#[test]
fn preparation_keeps_ownership_until_the_runtime_is_dropped() -> TestResult {
    let folder = tempfile::tempdir()?;
    let owner = prepare_catalog_database(folder.path())?;
    assert!(matches!(
        prepare_catalog_database(folder.path()),
        Err(CatalogMigrationError::Ownership(CatalogLeaseError::AlreadyOwned))
    ));
    drop(owner);
    let _reopened = prepare_catalog_database(folder.path())?;
    Ok(())
}

#[test]
fn second_process_is_refused_and_crash_releases_ownership() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut child = owner_child(folder.path(), &folder.path().join("admitted"))?;
    assert!(matches!(
        prepare_catalog_database(folder.path()),
        Err(CatalogMigrationError::Ownership(CatalogLeaseError::AlreadyOwned))
    ));
    child.0.kill()?;
    let status = child.0.wait()?;
    assert!(!status.success());
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(9));
    }
    let _recovered = prepare_catalog_database(folder.path())?;
    Ok(())
}

#[test]
fn ownership_is_checked_before_sqlite_validation_and_failure_releases_it() -> TestResult {
    let folder = tempfile::tempdir()?;
    let owner = prepare_catalog_database(folder.path())?;
    let path = owner.database_path().to_owned();
    std::fs::write(&path, b"invalid catalogue")?;
    assert!(matches!(
        prepare_catalog_database(folder.path()),
        Err(CatalogMigrationError::Ownership(CatalogLeaseError::AlreadyOwned))
    ));
    assert_eq!(std::fs::read(&path)?, b"invalid catalogue");
    drop(owner);
    let Err(error) = prepare_catalog_database(folder.path()) else {
        return Err("invalid catalogue was admitted".into());
    };
    assert!(matches!(error, CatalogMigrationError::Catalog(_)), "{error:?}");
    // The failed validation must not retain a lease. Repair only this synthetic fixture.
    std::fs::remove_file(&path)?;
    let _recovered = prepare_catalog_database(folder.path())?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn second_process_through_a_directory_alias_cannot_open_the_same_catalogue() -> TestResult {
    let folder = tempfile::tempdir()?;
    let aliases = tempfile::tempdir()?;
    let alias = aliases.path().join("app-data-alias");
    std::os::unix::fs::symlink(folder.path(), &alias)?;
    let _child = owner_child(folder.path(), &folder.path().join("admitted"))?;
    assert!(matches!(
        prepare_catalog_database(&alias),
        Err(CatalogMigrationError::Ownership(CatalogLeaseError::AlreadyOwned))
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn two_runtime_directories_sharing_a_database_symlink_have_one_owner() -> TestResult {
    let folder = tempfile::tempdir()?;
    let alias = tempfile::tempdir()?;
    let owner = prepare_catalog_database(folder.path())?;
    let path = owner.database_path().to_owned();
    CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?.quick_check()?;
    std::fs::create_dir_all(alias.path().join("catalog"))?;
    std::os::unix::fs::symlink(&path, canonical_catalog_path(alias.path()))?;
    assert!(matches!(
        prepare_catalog_database(alias.path()),
        Err(CatalogMigrationError::Ownership(CatalogLeaseError::AlreadyOwned))
    ));
    drop(owner);
    let through_alias = prepare_catalog_database(alias.path())?;
    assert_eq!(through_alias.database_path(), path);
    Ok(())
}

#[test]
fn unrelated_catalogue_can_open_while_an_owner_is_alive() -> TestResult {
    let folder = tempfile::tempdir()?;
    let other = tempfile::tempdir()?;
    let mut child = owner_child(folder.path(), &folder.path().join("admitted"))?;
    let _independent = prepare_catalog_database(other.path())?;
    child
        .0
        .stdin
        .take()
        .ok_or("missing owned stdin")?
        .write_all(&[1])?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.0.try_wait()? {
            assert!(status.success());
            break;
        }
        if Instant::now() >= deadline {
            return Err("catalogue owner child did not release".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _reopened = prepare_catalog_database(folder.path())?;
    Ok(())
}
