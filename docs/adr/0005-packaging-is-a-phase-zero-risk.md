# ADR 0005 — Packaging is validated before codec expansion

- Status: accepted
- Date: 2026-08-07

## Decision

macOS and Windows build, signing and sidecar packaging are continuously exercised. Optional codecs are added only after their build and licensing matrix is documented.

## Consequences

- The first worker is intentionally minimal.
- RAW, HEIC and video do not block viewport validation.
- Sidecar replacement and updater behavior require dedicated tests.
