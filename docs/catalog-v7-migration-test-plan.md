# Catalog schema v7 migration — executable regression plan

This is the regression contract for V21E. It is intentionally independent of Tauri and
filesystem scanner code. The migration tests should run against a temporary SQLite database
with `PRAGMA foreign_keys = ON`; they must not use the UI or send paths through IPC.

## Harness seam

Expose the v7 migration through the same catalog-store migration harness used by the existing
v1–v6 tests. The test-only fault seam should be a callback immediately after the v7
`asset_locations` replacement has been populated and before the `IMMEDIATE` transaction commits:

```rust
// test-only, or an internal dependency-injected hook
apply_migrations_with_hook(&mut connection, Some(|step| {
    if step == MigrationStep::V7AfterBackfill { Err(TestFault) } else { Ok(()) }
}))
```

The public `CatalogStore::open` path must use the normal no-hook variant. A failing hook must
return an error and leave the database at schema version 6, with the old table and every row
unchanged. Do not make production behavior depend on an environment variable.

## Fixtures

The v6 fixture is built by applying `migrations/0001` through `0006` and inserting:

- an empty database fixture (no roots or assets);
- one root with a fixed UUID and one asset with a fixed UUID;
- two locations for that asset: `ok/photo.jpg` and `missing/photo.jpg`;
- one location whose legacy path is `folder\\photo.jpg` (the backslash is an ordinary Unix
  filename byte, but is a separator only in the Windows-normalization case below);
- one row that cannot be verified on the fixture filesystem (missing path), and one row marked
  ambiguous/unverified by the migration resolver;
- associated `asset_metadata`, `geometry_edits`, `cache_entries`, `asset_search`,
  `root_scan_state`, and `active_root_scans` rows.

Use fixed UUID bytes, not generated UUIDs, so preservation failures identify the exact row. Keep
the fixture root and asset counts at two roots and three assets in the non-empty case; record
the pre-migration counts before opening it through the catalog store.

## Required tests

1. **Empty database.** Open a new in-memory/file database through the normal catalog path. Assert
   schema version 7, required v7 tables/indexes and columns, zero root/asset/location rows,
   `PRAGMA foreign_key_check` returns no rows, and `PRAGMA quick_check` returns `ok`.

2. **v6 → v7 data migration.** Open the prepared v6 fixture. Assert exactly one v7 migration
   record and version 7 as the maximum. Assert root count, asset count, location count and all
   v6 child-row counts are unchanged. Assert every root UUID and asset UUID is byte-for-byte
   unchanged.

3. **Location identity/backfill.** Every migrated location has a non-null 16-byte
   `location_id`; the IDs are unique. The old `(root_id, relative_path)` identity remains
   unique. The BLOB path key decodes to the original path for verifiable rows, and the display
   path is presentation-only. `file_id` is preserved as a hint and is never used as an asset ID.

4. **Missing and unverified paths.** A path that is absent at migration remains visible but is
   marked missing/unverified (whatever the v7 column names specify), with no guessed replacement
   path or UUID. An ambiguous resolution must remain explicitly unverified and must not attach
   metadata to another directory entry. Reopening the database must not silently change these
   states.

5. **Windows legacy separator normalization.** In a Windows-targeted test, migrate a v6
   relative path containing `/` (for example `DCIM/2024/IMG_0001.JPG`). Decode the v7 key and
   assert its native components are `DCIM`, `2024`, and `IMG_0001.JPG`, reconstructed with
   `PathBuf::push`. Also assert that a Unix fixture path containing `\\` remains one ordinary
   filename component; never normalize backslashes on Unix.

6. **Foreign-key and SQLite integrity.** Run both `PRAGMA foreign_key_check` (expect no rows)
   and `PRAGMA quick_check` (expect exactly `ok`) after migration, after reopening, and after a
   read-only browse/query smoke. Include FTS integrity if the FTS migration is enabled.

7. **Rollback fault.** Inject a failure at each v7 transaction boundary (at minimum after
   backfill and after old-table replacement). Assert the open operation fails, schema version
   remains 6, the old `asset_locations` schema is present, row counts and UUIDs match the
   pre-migration snapshot, and both integrity checks pass. Then remove the fault and retry;
   migration must succeed exactly once and a second open must be idempotent.

## Evidence output

The test runner should print a compact machine-readable summary containing `schema_before`,
`schema_after`, root/asset/location counts before and after, preserved UUID counts,
`unverified_count`, `foreign_key_check`, `quick_check`, rollback stage and target OS. Store any
large output under `artifacts/`; never include source path bytes, local library paths or secrets.

The Python SQLite validator intentionally exercises only the v7 SQL structure: it emulates the
final table swap/index set and injects explicit fixture BLOBs into `asset_locations`; it does not
claim to encode or backfill native paths. The Rust catalog-store migration tests remain
authoritative for transactionality, filesystem verification, UUID/row preservation, codec
correctness, and rollback hooks.
