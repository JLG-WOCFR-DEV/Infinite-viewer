# Catalogue implementation

Milestone `0.0.1` now contains the first executable catalogue boundary in
`crates/catalog-store`.

## Guarantees

- SQLite foreign keys are enabled on every connection.
- File-backed catalogues use WAL by default.
- The busy timeout is explicit rather than inherited from a library default.
- Schema changes are applied through ordered, transactional migrations.
- FTS5 is optional at open time and has its own migration.
- Asset identity is a UUID; filesystem paths are stored as locations.
- IDs are persisted as 16-byte blobs.
- Numeric and geometry constraints are enforced by SQLite `STRICT` tables.
- `PRAGMA quick_check` is exposed as a health check.

## Migration sequence

| Version | Purpose                                                                              |
| ------: | ------------------------------------------------------------------------------------ |
|       1 | roots, assets, locations, metadata, collections, boards, tags, geometry, cache, jobs |
|       2 | standalone FTS5 document index                                                       |

The FTS table is deliberately maintained explicitly. This keeps indexing jobs
separate from asset writes and allows the media/index worker to update a search
document only after metadata and tag aggregation are complete.

## Next catalogue slices

1. typed geometry read/write transactions;
2. board delta persistence and crash recovery journal;
3. prepared search query compiler for filters such as `rating >= 4`;
4. file watcher reconciliation and moved-file identity matching;
5. backup, migration rollback diagnostics and corruption recovery.
