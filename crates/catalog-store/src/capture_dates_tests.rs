use std::error::Error;
use std::path::Path;

use atlas_library_scanner::{ScanOptions, ScanSession, scan_root};
use image::{ImageBuffer, Rgb};

use crate::CatalogStore;

type TestResult = Result<(), Box<dyn Error>>;
type Dates<'a> = &'a [(&'a str, i64)];

fn photos(names: &[&str]) -> Result<tempfile::TempDir, Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    for name in names {
        ImageBuffer::from_pixel(8, 8, Rgb([1_u8, 2, 3])).save(directory.path().join(name))?;
    }
    Ok(directory)
}

fn date_of(dates: Dates<'_>, relative_path: &str) -> Option<i64> {
    dates
        .iter()
        .find(|(name, _)| *name == relative_path)
        .map(|(_, date)| *date)
}

/// Scans `root` in batches of one photo, as if the scanner had read `dates` in its files.
fn scan(store: &mut CatalogStore, root: &Path, dates: Dates<'_>, complete: bool) -> TestResult {
    let mut session = ScanSession::start(root, ScanOptions::default())?;
    let claim = store.begin_scan(&session.progress(), 60_000)?;
    while let Some(mut batch) = session.next_batch(1) {
        batch.progress.root_id = claim.root_id;
        for asset in &mut batch.assets {
            asset.captured_at_ms = date_of(dates, &asset.relative_path);
        }
        store.apply_scan_batch(&batch, 60_000)?;
    }
    if complete {
        let mut completion = session.finish()?;
        completion.progress.root_id = claim.root_id;
        store.complete_scan(&completion)?;
    } else {
        assert!(store.cancel_scan(claim.root_id, session.progress().scan_id)?);
    }
    Ok(())
}

fn stored(store: &CatalogStore) -> Result<Vec<(String, Option<i64>)>, rusqlite::Error> {
    store
        .connection
        .prepare(
            "SELECT locations.relative_path, assets.captured_at FROM assets
             JOIN asset_locations locations ON locations.asset_id = assets.id
             WHERE locations.relative_path_key IS NOT NULL ORDER BY locations.relative_path",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

fn pending(store: &CatalogStore) -> Result<i64, rusqlite::Error> {
    store
        .connection
        .query_row("SELECT COUNT(*) FROM temp.pending_capture_dates", [], |row| {
            row.get(0)
        })
}

fn expected(dates: &[(&str, Option<i64>)]) -> Vec<(String, Option<i64>)> {
    dates
        .iter()
        .map(|(name, date)| ((*name).to_owned(), *date))
        .collect()
}

#[test]
fn a_rescan_dates_photos_that_were_already_catalogued() -> TestResult {
    let directory = photos(&["a.png", "b.png"])?;
    let mut store = CatalogStore::open_in_memory(true)?;
    scan(&mut store, directory.path(), &[], true)?;
    assert_eq!(stored(&store)?, expected(&[("a.png", None), ("b.png", None)]));

    // The files are the same: only what the scanner reads in them is new.
    scan(&mut store, directory.path(), &[("a.png", 1_250)], true)?;
    assert_eq!(
        stored(&store)?,
        expected(&[("a.png", Some(1_250)), ("b.png", None)])
    );
    assert_eq!(pending(&store)?, 0);
    Ok(())
}

#[test]
fn a_later_scan_corrects_a_date_but_never_erases_it() -> TestResult {
    let directory = photos(&["a.png"])?;
    let mut store = CatalogStore::open_in_memory(true)?;
    for (dates, date) in [([("a.png", -5)].as_slice(), -5), (&[("a.png", 7)], 7), (&[], 7)] {
        scan(&mut store, directory.path(), dates, true)?;
        assert_eq!(stored(&store)?, expected(&[("a.png", Some(date))]));
    }
    Ok(())
}

#[test]
fn an_unchanged_date_does_not_touch_the_asset() -> TestResult {
    let directory = photos(&["a.png"])?;
    let mut store = CatalogStore::open_in_memory(true)?;
    scan(&mut store, directory.path(), &[("a.png", 7)], true)?;
    store.connection.execute("UPDATE assets SET updated_at = 1", [])?;
    scan(&mut store, directory.path(), &[("a.png", 7)], true)?;
    let updated_at: i64 = store
        .connection
        .query_row("SELECT updated_at FROM assets", [], |row| row.get(0))?;
    assert_eq!(updated_at, 1);
    Ok(())
}

#[test]
fn a_cancelled_scan_publishes_no_date_and_the_next_one_forgets_it() -> TestResult {
    let directory = photos(&["a.png"])?;
    let mut store = CatalogStore::open_in_memory(true)?;
    scan(&mut store, directory.path(), &[("a.png", 7)], false)?;
    assert_eq!(stored(&store)?, expected(&[]));
    assert_eq!(pending(&store)?, 1);
    scan(&mut store, directory.path(), &[], true)?;
    assert_eq!(stored(&store)?, expected(&[("a.png", None)]));
    assert_eq!(pending(&store)?, 0);
    Ok(())
}

#[test]
fn two_sources_with_the_same_file_names_keep_their_own_dates() -> TestResult {
    let (first, second) = (photos(&["a.png"])?, photos(&["a.png"])?);
    let mut store = CatalogStore::open_in_memory(true)?;
    scan(&mut store, first.path(), &[("a.png", 1)], true)?;
    scan(&mut store, second.path(), &[("a.png", 2)], true)?;
    let mut dates = stored(&store)?;
    dates.sort();
    assert_eq!(dates, expected(&[("a.png", Some(1)), ("a.png", Some(2))]));
    Ok(())
}

#[test]
fn a_whole_scan_report_follows_the_same_rules() -> TestResult {
    let directory = photos(&["a.png", "b.png"])?;
    let mut store = CatalogStore::open_in_memory(true)?;
    for (dates, a) in [([].as_slice(), None), (&[("a.png", 7)], Some(7)), (&[], Some(7))] {
        let mut report = scan_root(directory.path(), ScanOptions::default())?;
        for asset in &mut report.assets {
            asset.captured_at_ms = date_of(dates, &asset.relative_path);
        }
        store.apply_scan_report(&report)?;
        assert_eq!(stored(&store)?, expected(&[("a.png", a), ("b.png", None)]));
    }
    Ok(())
}
