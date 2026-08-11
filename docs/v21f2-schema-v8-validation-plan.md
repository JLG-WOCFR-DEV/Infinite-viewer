# V21F2 — schema v8 staging validation record

Schema v8 is implemented by `0008_snapshot_staging.sql` and the transactional Rust migrator. The
catalogue tests cover empty creation, v7 migration, both injected rollback boundaries, reopen,
root-key collision neutralization and expired-scan takeover. The Python SQLite smoke executes the
v7 and v8 swap shapes, requires schema 8, checks the production indexes and composite cascade,
then runs `foreign_key_check` and `quick_check`.

The staging/replay checks in the final section remain the acceptance contract for V21F4; they are
not claimed as complete by the V21F2 structural smoke.

## SQL shape to assert when v8 lands

The migration must preserve the v7 final `asset_locations` table and add durable staging with
composite lease ownership:

* remove legacy TEXT uniqueness from `asset_locations`; `relative_path` and display text remain
  transition/presentation fields, not identity constraints;
* retain `location_id` as the 16-byte primary key and retain the partial native-key uniqueness
  `(root_id, relative_path_key)` only when the key is non-null;
* retain a non-unique `(root_id, file_id_key)` index;
* add `scan_observations` keyed by `(scan_id, relative_path_key)` and owned by the active scan
  through a composite foreign key, with cascade cleanup;
* ensure the observation has the native path key/display, optional file-ID key, size/mtime and
  optional decode metadata required by the ADR;
* preserve `active_root_scans` fencing and make takeover/cancellation cascade observations;
* register exactly migration version 8 in the same transaction.

The structural smoke must inspect `PRAGMA table_info`, `PRAGMA index_list`/`index_xinfo`, and
`PRAGMA foreign_key_list`; it must not recreate the planner or encode native path BLOBs.

## Fixtures and migration checks

Build a v7 N−1 fixture with fixed root, asset, location and active-scan UUIDs, then assert:

1. Empty DB reaches v8 with zero assets, locations and observations.
2. N−1 preserves all root/asset/location UUIDs and row counts.
3. Legacy `(root_id, relative_path)` uniqueness is absent; duplicate display text is permitted
   when native keys differ or are null.
4. A staged row referencing a scan is deleted by scan cancellation and takeover; deleting an
   active scan cannot leave orphan observations (`foreign_key_check` remains empty).
5. `quick_check` is `ok` after migration, reopen, cancellation and takeover.
6. Migration fault injection before and after table/index changes rolls back to v7 with schema,
   counts, UUIDs and indexes unchanged.

## Staging/replay checks (Rust planner-owned evidence)

These are deliberately not implemented in the Python smoke:

* identical `(scan_id, relative_path_key)` observation replay is idempotent;
* same key with different native file ID, size, mtime or decode metadata fails with a typed
  conflict and does not mutate assets, locations or FTS;
* batches only stage and renew the lease; assets/locations/FTS remain byte-for-byte unchanged
  until completion;
* takeover fences the old scan ID, creates a new owner, and never rewrites a scan ID beneath a
  composite FK;
* cancellation/takeover cleanup is cascade-based and bounded;
* completion failure retains staging for inspection or explicit cancellation and rolls back all
  catalog/FTS changes.

Each test should run `foreign_key_check` and `quick_check`, and report schema/count/UUID deltas,
observation counts, replay result, rollback stage and target OS. No report may include native path
bytes, local library paths or secrets.
