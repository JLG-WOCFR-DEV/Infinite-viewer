use super::*;
use crate::{BoardCommand, CatalogStore, CatalogStoreConfig};
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn normal_release_unlocks_even_if_a_spawn_inherited_the_open_description() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("catalog.sqlite3");
    let owner = CatalogLease::acquire(&path)?;
    // A dup shares the same lock ownership as an inherited descriptor between
    // fork and exec. Keep that description alive across the runtime's release.
    let inherited = owner.lock.try_clone()?;
    drop(owner);
    let next = CatalogLease::acquire(&path)?;
    drop(inherited);
    assert!(matches!(
        CatalogLease::acquire(&path),
        Err(CatalogLeaseError::AlreadyOwned)
    ));
    drop(next);
    let _reopened = CatalogLease::acquire(&path)?;
    Ok(())
}

#[test]
fn lease_is_nonblocking_and_survives_sqlite_connection_lifetimes() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("catalog.sqlite3");
    let owner = CatalogLease::acquire(&path)?;
    let config = CatalogStoreConfig::local_default(owner.database_path().to_owned());
    let mut writer = CatalogStore::open(&config)?;
    let reader = CatalogStore::open(&config)?;
    let board = Uuid::new_v4();
    writer.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Owned board".into(),
        },
        1,
    )?;
    assert_eq!(reader.board_document(board)?.name, "Owned board");
    drop(writer);
    drop(reader);
    assert!(matches!(
        CatalogLease::acquire(&path),
        Err(CatalogLeaseError::AlreadyOwned)
    ));
    drop(owner);
    let _next_owner = CatalogLease::acquire(&path)?;
    Ok(())
}

#[test]
fn distinct_databases_in_the_same_directory_are_independent() -> TestResult {
    let directory = tempfile::tempdir()?;
    let _first = CatalogLease::acquire(&directory.path().join("first.sqlite3"))?;
    let _second = CatalogLease::acquire(&directory.path().join("second.sqlite3"))?;
    Ok(())
}

#[test]
fn existing_sidecar_is_retained_and_never_truncated() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("catalog.sqlite3");
    let sidecar = directory.path().join("catalog.sqlite3.owner-lock");
    fs::write(&sidecar, b"existing lock inode")?;
    let owner = CatalogLease::acquire(&path)?;
    assert_eq!(fs::read(&sidecar)?, b"existing lock inode");
    drop(owner);
    assert_eq!(fs::read(&sidecar)?, b"existing lock inode");
    let _next = CatalogLease::acquire(&path)?;
    Ok(())
}

#[test]
fn rejects_directory_in_place_of_database() -> TestResult {
    let directory = tempfile::tempdir()?;
    assert!(matches!(
        CatalogLease::acquire(directory.path()),
        Err(CatalogLeaseError::InvalidIdentity)
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlink_aliases_share_the_same_database_lease() -> TestResult {
    use std::os::unix::fs::symlink;
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("catalog.sqlite3");
    fs::write(&path, [])?;
    let alias = directory.path().join("alias.sqlite3");
    symlink(&path, &alias)?;
    let owner = CatalogLease::acquire(&alias)?;
    assert_eq!(owner.database_path(), path.canonicalize()?);
    assert!(matches!(
        CatalogLease::acquire(&path),
        Err(CatalogLeaseError::AlreadyOwned)
    ));
    drop(owner);
    let _next = CatalogLease::acquire(&path)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn hard_link_aliases_and_dangling_symlinks_are_refused() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("catalog.sqlite3");
    fs::write(&path, [])?;
    let alias = directory.path().join("alias.sqlite3");
    fs::hard_link(&path, &alias)?;
    for name in [&path, &alias] {
        assert!(matches!(
            CatalogLease::acquire(name),
            Err(CatalogLeaseError::InvalidIdentity)
        ));
    }
    let missing = directory.path().join("missing.sqlite3");
    let dangling = directory.path().join("dangling.sqlite3");
    std::os::unix::fs::symlink(&missing, &dangling)?;
    assert!(CatalogLease::acquire(&dangling).is_err());
    assert!(!missing.exists());
    Ok(())
}
