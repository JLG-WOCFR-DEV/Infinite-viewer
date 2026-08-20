# Atlas Browse 0.1 — vertical slice

## Status

Browse 0.1 is the first end-to-end slice backed by real files rather than the synthetic 50,000-node scene.
It connects folder selection, incremental catalogue persistence, a supervised media worker, verified preview leases,
a persistent preview cache, the native wgpu atlas, and the React Quiet Gallery chrome.

This repository snapshot is intentionally a source milestone. A compiled desktop binary still requires the Rust
and npm toolchains described under **Validation on a development machine**.

## User path

```text
Choose folder
  → scan JPEG / PNG files
  → apply the scan transaction to SQLite
  → page BrowseAsset records
  → send semantic asset IDs and aspect ratios to the native viewport
  → restore valid cached previews when available
  → otherwise schedule visible and overscan preview jobs
  → decode in the media worker
  → verify the file-backed lease and BLAKE3 checksum
  → render through the wgpu texture-array atlas
  → persist an atomic RGBA preview container
  → index the cache reference in SQLite
  → hit-test a clicked native instance
  → select the catalogue asset in React
  → persist rating, favourite and colour label changes
  → rotate the selected image non-destructively in 90° steps
```

## Implemented boundaries

### React / WebView

React owns the toolbar, sidebar, inspector, command palette, status display, folder picker, and semantic commands.
The preview scheduler currently considers the first 96 assets in the loaded Browse page: 32 receive `visible`
priority and the remainder receive `overscan` priority. Duplicate jobs are suppressed by asset ID, geometry
revision, and requested edge length. A click in the native viewport is resolved by Rust hit-testing and returned as
a semantic asset ID; React then owns the inspector selection and classification controls.

### Tauri shell

The shell owns command routing, worker supervision, cache verification, and the native viewport host. The folder
picker uses the Tauri dialog plugin. High-frequency camera and rendering state do not traverse JSON IPC on every
frame.

### Media worker

The worker is a separate JSONL process using media protocol v2. It supports:

- handshake and capability reporting;
- heartbeat and health transitions;
- latest-wins scheduling;
- explicit cancellation;
- JPEG and PNG metadata;
- EXIF orientation before preview resize;
- tightly packed sRGB RGBA8 previews;
- file-backed leases with byte length and BLAKE3 checksum;
- explicit lease release.

Set `INFINITE_VIEWER_MEDIA_WORKER_PATH` to an explicit worker executable during local development when automatic
sibling or Cargo-target discovery is not appropriate. `ATLAS_MEDIA_WORKER_PATH` remains a compatibility alias.

### Non-destructive quarter-turn rotation

The selected asset can be rotated clockwise or counterclockwise from the inspector, the command palette, or the
`R` / `Shift+R` shortcuts. The catalogue persists the full `GeometryEdit`, increments its monotonic revision, and
invalidates the previous geometry-specific preview reference. Existing atlas pixels remain usable immediately: the
renderer packs the quarter-turn count into instance flags, swaps the visual aspect ratio, and rotates UV lookup in
the wgpu shader. Source files are never rewritten.

The scanner now reports post-EXIF display dimensions, so catalogue aspect ratios match the orientation already
applied by the media worker.

### Catalogue classification

The contextual inspector can persist a 0–5 star rating, favourite state, and one optional colour label
(`yellow`, `red`, `blue`, or `green`). The Tauri command validates both the asset UUID and label vocabulary before
updating SQLite. The React store is updated only after the catalogue mutation succeeds.

### Preview cache

Browse previews are stored beneath the OS application cache directory in `preview-cache/`. The on-disk container
has a fixed, little-endian v1 header (`ATLRGBA1`) followed by tightly packed RGBA8 pixels.

A cache file is accepted only when all of the following hold:

1. its path is a normal relative path inside the managed cache root;
2. the catalogue reference belongs to the requested asset;
3. the cache geometry revision equals the asset's current geometry revision;
4. its header, stride, dimensions, and payload length are valid.

Invalid cache references are removed from SQLite and corrupt files are discarded. A cache write failure does not
prevent the already verified preview from being rendered.

The current representation identity is derived from the decoded preview container. Source-file content hashing and
a full cache-blob/reference split remain later catalogue work.

### Renderer

The renderer uses an sRGB `texture_2d_array` atlas with bounded per-frame uploads. Browse 0.1 uses:

- 2048 × 2048 atlas layers;
- eight layers in the initial pool;
- at most two preview uploads per frame;
- an 8 MiB upload budget per frame;
- stable asset keys shared by scene instances and preview uploads.

These are implementation defaults, not validated performance claims. The real Viewport Lab benchmark still has to
run on target macOS and Windows hardware.

## Failure behavior

| Failure                         | Current behavior                                                             |
| ------------------------------- | ---------------------------------------------------------------------------- |
| Worker executable missing       | Browse catalogue remains usable; status reports the worker unavailable.      |
| Worker crash                    | Supervisor records the exit and exposes an explicit restart command.         |
| Decode failure                  | Job becomes retryable and the failure is surfaced in worker events.          |
| Stale source size or mtime      | Worker rejects the request instead of decoding an unexpectedly changed file. |
| Lease outside managed directory | Desktop rejects it before reading.                                           |
| Lease checksum mismatch         | Desktop rejects it and releases the lease.                                   |
| Cache missing or corrupt        | Catalogue reference is removed and the worker decodes again.                 |
| Cache disk write failure        | Preview still renders; the response contains a non-fatal cache warning.      |
| GPU surface lost or outdated    | Existing viewport host reconfigures the surface on the next render path.     |

## Validation available in this environment

```bash
npm run validate:local
```

This performs:

- required scaffold checks;
- TypeScript syntax transpilation;
- lexical Rust delimiter and Tauri-registration checks;
- all three SQLite migrations in memory;
- FTS5 search, Browse cache selection, classification mutation, and geometry revision changes;
- SQLite `quick_check`;
- generated JPEG EXIF-orientation and PNG-thumbnail fixtures;
- RGBA cache-container checks;
- protocol v2 source-contract checks.

The lexical Rust validator is not a compiler and does not replace Cargo.

## Validation on a development machine

```bash
npm install
npm run format:check
npm run lint
npm run typecheck
npm run test
npm run react:doctor

cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

npm run dev
```

The first successful `npm install` should produce and commit `package-lock.json`.

## Next slice

The next Browse work should replace the fixed first-page scheduling window with viewport-derived visibility and add:

1. keyboard navigation and selection-range semantics;
2. viewport-derived visible and overscan IDs;
3. pagination and virtual Browse loading;
4. Focus mode with a larger LOD;
5. interactive crop handles and ratio presets;
6. cache eviction and orphan reconciliation.
