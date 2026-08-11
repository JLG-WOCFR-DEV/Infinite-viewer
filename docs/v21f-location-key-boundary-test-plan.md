# V21F–V21J — `locationKey` boundary and negative-test plan

This is a read-only audit and implementation contract for the rename/reconciliation slices. It
does not change the current IPC or TypeScript contracts. The current code still exposes
`absolutePath` in `packages/contracts/src/browse.ts`, renders it in `apps/desktop/src/app.tsx`,
and sends it to the preview pipeline from `apps/desktop/src/hooks/use-media-preview-pipeline.ts`.
Those are migration findings, not accepted V21I behavior.

## Target boundary

The only location capability crossing Tauri is an opaque `locationKey` (the persistent location
UUID). Every command that resolves a location accepts the pair `(assetId, locationKey)` and
rejects a key owned by another asset or root. The WebView receives a display path only as text;
it never receives a native path key, absolute path used as a capability, encoded path bytes, or
file-ID bytes.

The native host resolves and verifies the pair, then creates a private bounded worker message.
The worker wire wrapper may contain a resolved native path and expected file identity, but that
wrapper never crosses Tauri and errors must not echo either path or key.

## Concrete test matrix

### V21F — staging and reconciliation

Use a temporary root and fixed UUID fixtures.

1. Same file renamed: location UUID and asset UUID remain unchanged; display path updates.
2. Case-only rename on a case-insensitive target: same IDs, one location row.
3. Replacement with a different file identity: old location is stale/reconciled and a new
   observation is not attached to the old asset solely because size and mtime match.
4. Hardlink: two location UUIDs remain distinct while the file-ID hint may match.
5. Ambiguous or missing resolution: no metadata is guessed; the row remains explicitly
   unverified and the operation reports a typed reconciliation result.

### V21G — private worker wire and TOCTOU

1. Serialize a valid bounded worker request and assert the JSONL/message size limit.
2. Reject platform mismatch, malformed path wrapper, NUL/traversal, and missing expected file
   identity before process launch.
3. Change file identity between host resolution and worker open while preserving byte size and
   modification time; worker returns a stale/identity-mismatch error and no pixels are delivered.
4. Assert worker errors contain neither native path text, `locationKey`, path-key bytes, nor file
   identity bytes.
5. Assert cancellation/timeout kills the bounded request and does not leak the private wrapper to
   frontend logs or IPC responses.

### V21H — Tauri ownership and resolution

1. Valid `(assetId, locationKey)` resolves only when the location belongs to that asset.
2. A valid key paired with a different asset, root, or deleted location returns a typed not-found/
   ownership error; it must not probe a filesystem path supplied by the caller.
3. Commands accepting a raw absolute/relative path, encoded native path, or file ID are rejected
   by negative tests and are absent from the registered command surface.
4. Returned browse/preview data contains asset UUID and opaque location UUID plus display text,
   never a capability-bearing absolute path.

### V21I — Browse/preview contracts and browser evidence

1. Contract fixtures use `locationKey`; TypeScript schemas reject `absolutePath` and reject a
   missing `locationKey`.
2. Preview scheduling passes `(assetId, locationKey)` to the native service and never constructs
   a path from display text.
3. Browser E2E asserts the inspector may show display text but cannot access a native path key,
   raw path bytes, or file ID in DOM attributes, IPC payloads, or logs.
4. Rename, stale response, and missing-location responses leave selection stable and show a
   typed status rather than a fabricated preview.

### V21J — structural negative gate

Run a local structural validator over Rust/TypeScript source and command registration:

- reject new Tauri command parameters named `path`, `absolute_path`, `absolutePath`,
  `relative_path`, or `file_id` for location resolution;
- reject frontend calls that pass those fields to preview/worker commands;
- require `assetId` and `locationKey` together;
- reject string interpolation from display paths into native commands;
- reject error formatting that includes the path/key payload.

The validator is a review aid, not a substitute for native macOS/Windows E2E. It must run
offline, produce deterministic output, and report file/line evidence without copying path bytes
into artifacts.

## Current audit evidence

As of this plan, the following production references remain and must be removed or narrowed in
V21I/J: `BrowseAssetRecord.absolutePath`, the inspector `title={selectedAsset.absolutePath}`,
preview request `path: asset.absolutePath`, and corresponding test fixtures. Keep these findings
visible until the contract migration lands; do not silently rename them in a documentation-only
change.
