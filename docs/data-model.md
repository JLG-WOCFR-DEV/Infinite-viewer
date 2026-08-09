# Initial data model

The first version of this model is implemented by the transactional migrations in `crates/catalog-store/migrations`. The excerpts below document the identity and geometry invariants; see `docs/catalog.md` for implementation details.

## Core tables

```sql
CREATE TABLE roots (
  id BLOB PRIMARY KEY,
  path TEXT NOT NULL,
  volume_id TEXT,
  created_at INTEGER NOT NULL
);

CREATE TABLE assets (
  id BLOB PRIMARY KEY,
  content_hash TEXT,
  media_type TEXT NOT NULL,
  width INTEGER,
  height INTEGER,
  captured_at INTEGER,
  rating INTEGER NOT NULL DEFAULT 0,
  favorite INTEGER NOT NULL DEFAULT 0,
  label TEXT,
  missing INTEGER NOT NULL DEFAULT 0,
  geometry_revision INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE asset_locations (
  asset_id BLOB NOT NULL REFERENCES assets(id),
  root_id BLOB NOT NULL REFERENCES roots(id),
  relative_path TEXT NOT NULL,
  file_id TEXT,
  byte_size INTEGER NOT NULL,
  modified_at INTEGER NOT NULL,
  PRIMARY KEY (asset_id, root_id, relative_path)
);

CREATE TABLE geometry_edits (
  asset_id BLOB PRIMARY KEY REFERENCES assets(id),
  quarter_turns INTEGER NOT NULL DEFAULT 0,
  flip_horizontal INTEGER NOT NULL DEFAULT 0,
  flip_vertical INTEGER NOT NULL DEFAULT 0,
  straighten_degrees REAL NOT NULL DEFAULT 0,
  crop_x REAL,
  crop_y REAL,
  crop_width REAL,
  crop_height REAL,
  revision INTEGER NOT NULL
);
```

## Identity

A path is a location, not the durable identity of an asset. Atlas progressively combines:

- platform file identifier;
- byte size;
- modification time;
- metadata signature;
- BLAKE3 content hash when required.

## Geometry order

```text
source pixels
→ EXIF orientation
→ quarter-turn and mirrors
→ fine straighten
→ normalized crop
→ board node transform
→ viewport camera
```
