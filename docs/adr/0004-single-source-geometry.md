# ADR 0004 — One geometry model for preview, picking and export

- Status: accepted
- Date: 2026-08-07

## Decision

EXIF orientation, quarter turns, mirrors, fine straighten and crop are represented by `geometry-core`. All coordinate conversion, thumbnails, renderer UVs, picking and export consume the same ordered transform.

## Consequences

- Rotate and crop are V1 capabilities, not late UI additions.
- Geometry changes increment a revision used by caches.
- Originals are never rewritten automatically.
