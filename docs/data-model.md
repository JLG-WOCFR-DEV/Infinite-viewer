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

## Capture date

`assets.captured_at` is when the photo was taken, in Unix milliseconds. The scanner reads it from the EXIF
`DateTimeOriginal`, with its fraction of a second when there is one.

- It is the camera's own clock reading, written as if it were UTC. Format it as UTC to show the hour the camera showed.
  A recorded time zone is ignored, because most cameras record none: applying it only where it exists would put a phone
  and a camera used side by side hours apart.
- `NULL` means the file does not say. The date of the file or of its last edit is never used instead.
- A rescan fills or corrects the date of photos already catalogued. A file that no longer carries a date keeps the one
  already known.
- Read from JPEG, PNG, WebP, JPEG XL, TIFF and camera RAW files, and from HEIF on macOS. Not read yet from AVIF,
  JPEG 2000 or Photoshop files, nor from HEIF on Windows and Linux.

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
