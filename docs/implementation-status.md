# Infinite Viewer — implementation status and handoff

> Current V1 work and remaining requirements: [10 October 2026 roadmap](plans/2026-10-10-v1-finalisation-roadmap.md).
> Previous working-tree assessment: [2 October 2026](bilan-finalisation-2026-10-02.md).
> The snapshot below is historical; its green results do not qualify the current checkout.

> Snapshot: Viewer macOS working-tree validation updated on 30 August 2026; clean cross-platform evidence remains
> required.
>
> Scope: Viewer, geometry, local library scan/cache, safe rename and repository evidence. Other feature lines are not
> re-evaluated by this snapshot.

### Current macOS working-tree validation

- Frontend checks are green: formatting, strict lint, typecheck and 253 unit tests across desktop, contracts, UI and
  E2E support. Browser E2E is green 27/27.
- Workspace Rust check, strict Clippy and the complete test suite are green. Native macOS E2E is green 23/23; its 10k
  path pans Canvas into a deep catalogue window while keeping native residency bounded. The native format E2E is green for the
  real scanner → SQLite → isolated worker path with AVIF, DDS, embedded-preview DNG, JPEG 2000 JP2/J2K, JPEG XL, PSD,
  SVG/SVGZ and macOS HEIC.
- The optimized `smoke` benchmark is green and records release-build p50/p95/p99/max, sample counts, duration, machine
  identity and Git SHA in `artifacts/benchmarks/smoke.json`; the working tree remains deliberately dirty.
- A pinned upstream libavif fixture now covers AVIF alpha composition and `irot`: the scanner and worker both expose
  the transformed 256×512 display dimensions, the 640 px preview is 320×640 and translucent pixels are preserved.
- The complete media worker, including AVIF, JPEG 2000, JPEG XL, PSD/PSB, RAW embedded previews, SVG and the HEIC/WIC
  boundary, compiles and passes strict Clippy for `x86_64-pc-windows-gnu` without a MinGW C/C++ compiler. Native
  HEIC/WIC and WebView2 execution evidence must still be rerun on Windows because cross-compilation cannot prove the
  installed Microsoft codec or platform runtime.
- `artifacts/benchmarks/ci-current-svg.json` is valid optimized evidence but remains red: p95/p99 stay inside budget,
  while isolated maxima exceed the unchanged input-replay and Compare budgets. No retry or budget change converts it
  into a pass.
- Cargo Deny is green for advisories, bans, licenses and sources. The former `avif-decode`/`owning_ref` chain affected
  by `RUSTSEC-2022-0040` has been removed; AVIF now uses the MIT-licensed pure-Rust `avif-rust` decoder behind the
  existing isolated worker, dimension preflight and panic fence.

## 1. What exists

### Desktop shell

- Tauri 2 application shell.
- React 19 chrome using Base UI, StyleX and Quiet Gallery tokens.
- Dark and light themes with persisted neutral macOS and Shadcn-style palettes.
- Sidebar, toolbar, contextual inspector, status line and command palette.
- A persisted Base UI preferences panel can independently hide the toolbar, status line, side panels, spatial dock,
  collections, favourites, retouching, rotation and zoom controls. Its `Image seule` preset removes all chrome while
  Cmd/Ctrl+`,` remains a guaranteed recovery path.
- Zoom sensitivity and eight viewer shortcuts are editable with normalized cross-platform chords, reserved-command
  fencing and duplicate detection.
- Native folder picker with the required Tauri dialog capability.
- Grid, Canvas, Compare and Focus layout switch.
- Optional Atlas-inspired spatial chrome; switching interface style preserves the active viewer layout and selection.
- Browser fallback for chrome work when Tauri is absent.

### Real Browse path

- Recursive discovery for common raster formats, SVG, AVIF/AV1 and JPEG XL on both platforms, plus HEIC/HEIF/HIF through
  native ImageIO on macOS 13+ and WIC on Windows when the Microsoft HEIF/HEVC codec components are installed.
- Bounded recent-library listing and switching through opaque root identifiers; the active native watcher follows the
  selected library while the Quiet Gallery rail exposes display names and catalogue totals only.
- Persistent manual collections can be created from the current multi-selection, browsed as a root-scoped page,
  navigated in Focus, updated in place and deleted without mutating source files. Membership is asset-stable while
  visible counts and rows remain location- and root-scoped.
- Hidden entries ignored by default.
- The macOS HEIF path reads dimensions and orientation through ImageIO, decodes from the already-opened source bytes
  inside the isolated worker, enforces the existing 250 MP limit and converts premultiplied BGRA to RGBA. The Windows
  path shares one safe core boundary around WIC, distinguishes an absent Store codec from corrupt input, reads EXIF
  orientation, converts to bounded RGBA8 and has a native E2E contract ready for the Windows host. Both paths revalidate
  file identity before publication; corrupt HEIC is a redacted decode failure, not a worker crash.
- Deterministic scan ordering and stable asset IDs.
- Source dimensions, byte size and modification time captured.
- Transactional scan application to SQLite.
- Missing locations reconciled by scan identity only after a complete scan; observed decode failures remain present.
- Camera-driven Grid and Canvas pagination with 512-asset pages and at most 1,024 catalogue assets in the active
  window. Canvas derives an overlapping radial window from the native camera position on its deterministic spiral.
- Catalogue-global `layoutIndex` values preserve stable Grid and Canvas positions across page replacement.
- Canvas positions can be moved freely with a direct native drag after a 4 px intent threshold. Dragging a selected
  item moves the currently resident selected group, up to 1,024 images, one-to-one in Rust; rendering and picking update
  at pointer rate, then one semantic batch is persisted atomically in the root's default SQLite board on pointer-up.
- The optional spatial dock can reveal the active selection without requiring the side panels or the full toolbar.
- Stale asynchronous page results are rejected through a generation boundary.
- Semantic scene payload containing stable asset IDs, aspect ratios and selection state.
- React inspector populated from the selected catalogue asset.
- Native pointer hit-testing returns semantic asset IDs to React selection state.
- Live pointer drag, wheel pan, Ctrl-wheel zoom and macOS WebKit pinch gestures feed frame-coalesced Rust input batches.
- Rust continues inertial movement at a 120 Hz target without continuous React polling.
- Camera coordinates stay logical across DPI changes; the shader converts explicitly to physical pixels.
- Cmd/Ctrl-click toggles assets, Shift-click creates an ordered range, and Cmd/Ctrl+A selects the loaded page.
- Arrow keys move the active asset; Shift extends the range; Home/End reveal scene boundaries.
- Keyboard navigation asks Rust to center the crop-aware visual bounds and redraw immediately.
- Focus navigation spans the complete catalogue through bounded five-asset reads, stale-response generations and `Home`/`End`.
- Compare displays two to six selected assets as one fitted GPU board and restores the previous Grid or Canvas mode on
  exit. It retains the ordered selection while arrows, `Home`/`End`, the toolbar and the spatial dock move one active
  image through the set and expose its `n / total` position. Double-clicking the active comparison enters Focus without
  collapsing the set, and leaving Focus returns to Compare. `C`, `Escape`, the toolbar, the command palette and the
  optional spatial dock expose the same transition.
- Immediate Focus neighbours are prefetched in 160 and 640 px without pinning inactive 640 px textures in VRAM.
- Ratings, favourite state, and yellow/red/blue/green labels persist through one atomic batch Tauri command.
- A focused viewport maps `0`–`5`, `6`–`9`, and `F` to persisted rating, colour-label, and favourite mutations;
  editable controls, the command palette, modifiers, and the existing `R` rotation shortcut remain fenced.
- Batch quarter-turn rotation is transactional and preserves selection order.
- Crop ratio changes use a transient viewport draft with explicit Apply/Cancel before SQLite mutation.
- Free crop supports movement, four corner handles, four side handles, minimum pixel dimensions, centre/edge snapping,
  and optional pixel-aspect locking.
- Crop pointer mapping, hit-testing, drag state, and live renderer updates are owned by Rust; React receives only the
  committed rectangle when the gesture ends.
- Fine straighten spans -45° to +45° and automatically contracts an existing crop so no empty source area becomes
  visible. Crop and straighten persist together under one geometry revision.
- Clockwise/counterclockwise quarter-turns persist as non-destructive geometry revisions.
- `R` and `Shift+R` rotate the selected asset; the command palette and inspector expose the same actions.
- Centered `Original`, `1:1`, `4:5`, `3:2`, and `16:9` crop presets persist normalized rectangles.
- Crop, straighten, flips, and quarter-turn rotation share one monotonic geometry revision and transform coherently.

### Media worker

- Separate worker process with JSONL stdin/stdout.
- Protocol v2 handshake and capability negotiation.
- Generation-scoped events, startup timeout, heartbeat monitoring and bounded automatic restart.
- Per-generation lease sessions use exclusive file locks and orphan recovery safe across multiple Atlas instances.
- Health state, heartbeat, queue counts and explicit restart.
- Bounded event queue in the desktop supervisor.
- Latest-wins scheduling, job deduplication and cancellation.
- JPEG/JFIF, PNG/APNG, WebP, GIF, BMP, ICO, TIFF, TGA, DDS DXT1/3/5 and DX10 BC1/2/3, QOI, PNM-family, HDR/RGBE,
  OpenEXR, farbfeld, AVIF/AV1, JPEG 2000 JP2/J2K/J2C/JPC/JPF/JPG2 and JPEG XL metadata and preview decoding, plus
  static SVG/SVGZ inspection and bounded raster previews.
- AVIF inspection and decode share one panic-fenced core crate around the MIT-licensed pure-Rust `avif-rust` decoder;
  clean-aperture and rotation dimensions are validated before catalogue publication and checked again against decoded
  output. JPEG XL also uses a pure-Rust decoder. Neither path requires a system codec or C/C++ toolchain. Because
  `avif-rust` is still marked experimental upstream, malformed and unsupported AVIF tools fail closed and the 250 MP
  preflight remains authoritative.
- JPEG 2000 uses the pure-Rust `hayro-jpeg2000` 0.4 decoder without its optional SIMD feature and without a native
  OpenJPEG runtime. JP2 containers and raw Part-1 codestreams are capped at 256 MiB and 250 MP; the decoder receives a
  reduced-resolution target before reconstruction, preserves alpha and converts supported ICC/CMYK inputs to sRGB.
  Lossless RGBA JP2 and lossy RGB J2K fixtures cover both signatures through scanner and worker boundaries.
- SVG and SVGZ are parsed and rendered in the isolated worker, never by the WebView; compressed and decompressed source
  bytes are each capped at 16 MiB, source dimensions at 250 MP, preview allocation at the requested edge, and arbitrary
  local image references are disabled.
- Browse/Focus can index and decode the largest compatible embedded JPEG preview from DNG, CR2, CR3, NEF, NRW, ARW,
  SR2, SRF, RAF, ORF, RW2, PEF and SRW. The pure-Rust boundary validates the claimed container family, caps RAW sources
  at 256 MiB, tries at most 128 JPEG candidates and accepts at most 100 MP. It does not develop sensor mosaics. First-paint
  jobs pick the smallest JPEG whose long edge is at least 256 px and still publish the largest candidate as source
  metadata. JPEG EXIF IFD1 thumbnails meeting the same floor can paint the 160 preview before a full main-image decode;
  smaller thumbs (for example 160×120) stay unused. HEIC embedded thumbs are not yet extracted.
- Browse/Focus can index PSD and PSB documents that contain a flattened Photoshop compatibility composite. The local
  pure-Rust boundary skips every layer/resource section by its bounded length, caps the source at 256 MiB and the
  composite at 50 MP, and decodes bitmap, grayscale, indexed, RGB(A) and four-channel CMYK in their supported 1/8/16-bit
  layouts. Raw, PackBits/RLE, ZIP and 8-bit ZIP prediction are supported; layers are never rendered in the WebView. A
  versioned external regression set now covers layered RGB, RLE transparency, Photoshop-checked 16-bit grayscale and
  a GIMP empty-channel edge case; the same decoder also completed all 46 files in the upstream `psd` 0.3.5 corpus.
- Camera RAW files without a compatible embedded JPEG, sensor-pixel development, PDF, DDS encodings outside DXT1/3/5
  and BC1/2/3, Photoshop documents without a flattened composite or using Lab/Duotone/multichannel, 32-bit samples or
  16-bit ZIP prediction, multipart/composed JPX, HTJ2K and AV2 image containers are explicitly not claimed by the
  current worker.
- EXIF orientation applied before resize.
- sRGB RGBA8 preview output.
- File-backed leases with byte length and BLAKE3 checksum.
- Lease paths confined to the managed lease directory.
- Explicit lease release.

### Preview scheduling

- Rust derives visible and overscan asset IDs from the current camera and crop-aware scene bounds.
- A reusable spatial hash performs the native viewport queries.
- Both priority lists are ordered from the camera centre outward.
- React polls only the semantic visibility snapshot every 250 ms; camera state remains native.
- At most 24 preview jobs are active at once.
- Keys include asset ID, geometry revision and requested edge length.
- Jobs leaving both visible and overscan regions are cancelled.
- Late stale results release their leases instead of entering the atlas.
- Before the native scene is ready, a bounded 32-visible/64-overscan fallback is used.
- Valid disk-cache entries are attempted before worker decode.
- Focus schedules active 160/640 pairs and predicted 160/640 pairs for immediate neighbours.
- Compare schedules 160/640 pairs for at most the six displayed selections.
- Invalid cache entries fall back to a new worker request.

### Native viewport and renderer

- A wgpu surface is created from the Tauri `WebviewWindow`.
- Surface resize, DPI changes, clipping and surface recreation are handled.
- Rust owns camera state and the render path.
- Grid, Canvas, Compare and Focus layouts are generated outside React.
- Focus filters rendering to the active asset, fits its crop-aware bounds and restores the Browse camera on exit.
- Compare filters rendering, picking and high-detail residency to the first six selected assets, preserves each effective
  aspect ratio, centres incomplete rows and fits their union without moving camera state into React.
- Multi-LOD atlas keys allow 160 and 640 px representations to coexist during progressive replacement.
- Synthetic 50,000-instance mode remains available when no catalogue is loaded.
- Catalogue assets use stable renderer keys shared with preview jobs.
- Per-instance flags carry quarter-turn geometry; the shader rotates UVs and layout/hit-testing use the effective aspect.
- Per-instance crop rectangles adjust both visual aspect and atlas UV lookup without a new source decode.
- Fine straighten rotates source UVs in the shader while crop-aware layout and hit-testing keep the visible bounds
  coherent.
- Crop edit mode renders the outside dim, thirds guide, border, and eight handles in the native viewport.
- An sRGB texture-array atlas accepts real preview uploads.
- Uploads are bounded to two per frame and 8 MiB per frame.
- Scene instances carry atlas layer and UV information.
- Selection is represented in the native scene shader; the active item receives a thicker pixel-stable pastel-yellow
  outline while the other compared selections retain the thinner selection outline.
- Crop-aware scene bounds are indexed in a reusable `SpatialHash` for visibility and overscan queries.
- Off-window atlas allocations are returned to a reusable free-slot list when the Grid page changes.
- Retained selections outside the active page remain semantic nodes without pinning GPU residency.
- The active Focus asset is allowed to become resident outside the current Grid window.

### Persistent preview cache

- Versioned `ATLRGBA1` on-disk container.
- Width, height, stride and payload length are validated.
- Only tightly packed RGBA8 is accepted in this milestone.
- Preview descriptor hash, lease checksum and pixel payload must agree.
- Atomic no-clobber publication.
- Canonical cache root and relative-path validation.
- Symlink escapes are rejected.
- Catalogue references are asset-specific while identical cache blobs may share a file.
- Cache geometry revision must equal the current asset revision.
- Cache access updates LRU time.
- Corrupt cache records and files are discarded.
- Startup maintenance reconciles missing records, orphan blobs and a 2 GiB persistent LRU budget.
- Shared content-addressed files are counted and evicted once even when several catalogue rows reference them.
- Unreferenced files receive a one-hour grace period before deletion.
- A cache-write failure is non-fatal: the verified preview still renders.

### Batch rename foundation

- Pure bounded template parser, deterministic rendering and stable plan hashes.
- Native-path/File-ID snapshots keep filesystem identity out of lossy display strings.
- Collision analysis covers external occupants, case-only changes, chains, swaps and cycles.
- SQLite journal records immutable source/target/staging capabilities and optimistic revisions for up to 10,000 entries.
- macOS staging/publication uses sibling no-clobber renames, handle identity revalidation and directory durability fences.
- The Windows implementation uses `FILE_RENAME_INFO`, `ReplaceIfExists=false` and write-through handles; native NTFS
  execution remains to be proved on Windows.
- Forward recovery reconciles source/staging/target with exact fingerprints and fences contradictions into
  `needs_attention` without overwriting third-party files.
- The terminal catalogue transaction releases swap keys together, updates exact location keys, refreshes affected FTS
  documents and completes the journal atomically while preserving asset/location UUIDs, classification, geometry,
  tags, notes and cache bindings.
- Undo is constructed as a new inverse plan from completed post-operation fingerprints, then uses the same native
  preflight, no-clobber staging and catalogue commit. A macOS swap restores bytes and persistent identities; a
  same-size/same-timestamp third-party replacement is rejected by File ID before a new journal or mutation exists.
- An interrupted Undo resumes idempotently after database reopen through its own operation ID.
- Schema v12 records immutable typed lineage for every new operation (`Forward` or `Undo` with a completed same-root
  parent). Pre-v12 rows remain explicitly `Legacy`; recovery and terminal receipts reject malformed parent evidence.
- A pre-completion rollback first returns every published entry to private staging, then restores
  all original source names. The journal resumes that rollback after every syscall/checkpoint
  boundary; swaps remain lossless and a third-party source occupant is never overwritten.
- Desktop startup synchronously loads the unresolved journal once and recovers independent roots before cache/worker
  startup. Safe prepared conflicts are cancelled, interrupted rollbacks are completed, mutated contradictions remain
  `needs_attention`, and a technical recovery failure prevents the shell from exposing a stale catalogue.
- The desktop now exposes a bounded two-command preview/execute boundary. Native paths remain in Rust, preview tokens
  expire after five minutes, execution requires the exact plan hash, and a lost successful response is idempotently
  recovered from the terminal journal.
- The flat Base UI rename inspector now virtualizes the exhaustive preview, confirms the immutable native plan, keeps
  hardlink occurrences distinct by `locationKey`, and refreshes renamed rows plus the visible catalogue window from
  SQLite after success. Browser and native macOS E2E cover the complete two-file flow.
- The same flat inspector now prepares a root-scoped inverse preview, asks for a second confirmation, executes it
  through the original hash-fenced command, and refreshes the authoritative catalogue after restoring the names. The
  preview itself does not insert a journal row or mutate the filesystem.
- The root-scoped redacted history/status IPC now lets the flat inspector discover the first actionable operation in a
  bounded 100-row window, prepare a persisted Undo's native inverse preview without a previous React preview, and
  remove the action after success. The same inspector explicitly confirms Resume through a root/operation/revision-bound
  opaque capability, retries the same token after an indeterminate response, and refreshes redacted `locationKey`
  results with navigation fences. Browser E2E proves synthetic state rehydration rather than a real Tauri process
  restart. A `needs_attention` summary exposes only a generic review state; native macOS/Windows restart proof, per-row
  recovery diagnostics, hard-kill/NTFS chaos tests, native Windows execution and Magika remain open.

### Delivery foundation

- `ArtifactSet` distinguishes SDR preview, HDR master, and editable project outputs.
- Presets cover share SDR, archive HDR/project, and share SDR plus private HDR/project archive.
- Provider capability negotiation prevents unsupported password, expiration, maximum-download, or folder options from
  entering a job.
- SQLite delivery queue schema v4 persists destinations, exact retry stage, retry count, attempts, remote objects,
  share-link revocation, pause state, and next-attempt time.
- Atomic claims and crash recovery resume `Exporting`, `Uploading`, or `CreatingLink` without skipping work.
- Paused active work re-enters an immediately claimable retry state and preserves its exact stage.
- Remote identities are scoped by `(job_id, artifact_id)`; a provider-level remote ID may safely appear in two jobs.
- `atlas-delivery-runtime` validates artifacts, dispatches through `ProviderRegistry`, applies bounded exponential
  retries, persists each remote receipt immediately, reuses valid receipts after restart, and records links before
  completion.
- Cancellation and progress are cooperative runtime contracts rather than provider-specific queue logic.
- Runtime cleanup can revoke a recorded link or delete a recorded remote artifact before updating local receipts.
- Local-folder execution performs verified temporary copies, root confinement, chunk-level cancellation, no-clobber
  publication, and rollback-conscious replacement.
- Runtime `Rename` uses an artifact-UUID-derived destination and BLAKE3 replay verification so receipt loss does not
  create numbered duplicates.
- A post-publication temporary cleanup failure cannot convert a published file into an untracked runtime failure.
- `atlas-delivery-lab` can create, execute, inspect, and recover a persistent local delivery queue.
- Secret values are represented only by validated `SecretReference` identifiers; the test memory backend redacts and
  clears values, while an unavailable production backend fails closed.
- pCloud plans allow only official US/EU API hosts, keep OAuth tokens opaque, create long public links by default, and
  classify retryable/API failures. The HTTPS transport is not connected yet.
- S3/R2 plans validate HTTPS endpoints, buckets, portable object keys, SigV4 expiration, conditional no-clobber PUTs,
  and custom-domain direct URLs. Signing and streaming transport are not connected yet.
- Filen CLI execution requires v0.2.7+, an explicit absolute executable, disabled self-update, null stdin, no shell,
  bounded stdout/stderr, timeout/cancellation, version caching, and no raw email/password/2FA arguments.
- Filen remains private encrypted archive only; its public-link capability is disabled.

### Catalogue

- SQLite migrations 1–15, including indexed root/search, canonical layout lookup paths, durable scan leases and
  root-scoped Canvas boards with location-specific freeform rectangles.
- WAL mode, foreign keys and busy timeout.
- Root-scoped, paged FTS5 search with canonical Grid indices and stale-result cancellation. A Unicode user note is
  stored on the asset (`asset_metadata` `user/note`) and indexed in the FTS `metadata` column in the same
  immediate transaction; it survives catalogue reopen. Semantic Tauri commands `library_set_asset_note` and
  `library_read_asset_note` decode at the Effect boundary. The Quiet Gallery inspector edits the note from the
  keyboard, shows empty and error states, and reloads a persisted Unicode note after a native scan.
- Roots, assets, locations, metadata, manual collections with ordered membership, boards, tags, ratings, labels,
  geometry, cache and imports.
- Root scan state and per-scan identity reconciliation, independent of wall-clock timestamp collisions.
- Scan sessions enumerate candidates into anonymous sorted runs of at most 16 384 native path keys, merge at most 64
  runs, publish monotone progress through a Tauri channel, and commit assets in batches of 256. Public batches are
  hard-capped at 4 096; cancellation requeues every uncommitted key in exact order. Only a complete final batch
  reconciles removed locations. Truncated or partially enumerated snapshots never purge unseen locations, and paths
  observed with decode errors retain their catalogue location. After a completed scan the Quiet Gallery footer shows a
  compact summary (indexed, skipped, removed, recovered lease) instead of only a warning count. A disappeared file
  keeps a File ID tombstone; when that NTFS identity returns, the catalogue restores the same asset, rating, favourite,
  label and geometry instead of minting a duplicate.
- Scan identities are client-assigned before work begins. Cooperative cancellation covers enumeration and per-file
  scanning; a durable expiring lease fences concurrent writers for the same root and enables deterministic restart.
  Pre-registration cancellation is retained in a bounded tombstone queue, completion races cancellation atomically,
  and the Effect finalizer waits until the native registration and lease are released.
- A dedicated lightweight heartbeat connection renews the live lease every 10 seconds independently of 256-file
  batches. Public claim, renewal, batch and completion paths acquire an immediate writer lock before checking database
  time, so a timestamp captured ahead of contention cannot shorten a claim or revive an expired owner. Busy heartbeat
  ticks retry without cancelling a healthy writer; connection startup retries the same contention and must complete an
  immediate renewal before reporting ready. Batches extend the lease again immediately before commit. Cancellation
  wakes the heartbeat, heartbeat failure preserves its root cause, and finalization stops and joins the worker before
  deleting the lease. Windows now runs that worker thread: a 2 s claim survives 2.5 s without any scan batch
  because the heartbeat renewed it, cancel joins in well under the 10 s interval, and a contended
  `BEGIN IMMEDIATE` writer causes SQLITE_BUSY startup retries without cancelling a healthy scan.
  macOS replay remains due.
- Native scan completion now uses a terminal, remembered broadcast signal, so concurrent or late idle waiters cannot
  miss a one-shot notification. The UI-facing idle acknowledgement is bounded to one second and returns `false` when
  ownership has been abandoned but a filesystem metadata/open/decode call still has not returned. The detached scanner
  then holds no renewing heartbeat and its durable lease expires within the existing TTL. Windows proves this with an
  NTFS batch oplock that keeps `CreateFile` blocked: idle ack stays bounded, takeover after expiry fences the stuck
  owner, and a late batch from that owner is rejected. Windows is evidence-eligible at `212cb0b`; macOS replay remains
  due.
- The current Windows V02 replay is evidence-eligible at `3d57999`: the exact NTFS blocked-open takeover passes 1/1
  in the same 5/5 native manifest whose WebView2 smoke passes the real cancel/retry path. The contract deliberately
  abandons rather than forcibly interrupts a kernel file syscall; V02 is closed on Windows and still needs the current
  macOS replay.
- Native viewport creation is bounded to five seconds per attempt. A transient surface/adapter/device startup failure
  releases the host lock and the React boundary retries with exponential backoff from 100 ms to five seconds instead of
  leaving the renderer label permanently on `initializing`.
- Catalogue opens are serialized inside the process by a mutex and across processes by an exclusive
  `<db>.open-lock` file. Each migration rechecks its exact version under an immediate transaction.
  Windows four-process creation and reopen are evidence-eligible at `48de411`; macOS replay remains due.
- Browse query resolves the current preview nearest the 160 px target and returns normalized crop geometry.
- Cache reference validation, touch and removal operations.
- Representation-scoped LRU listing and cache-key deletion support disk maintenance.
- Non-destructive geometry saved transactionally with the asset revision.
- `quick_check` in local validation.

### Geometry engine

- EXIF-normalized post-orientation coordinates.
- Quarter turns, horizontal and vertical flips.
- Fine straighten validation and crop-preserving contraction.
- Normalized crop validation.
- Crop transformation after quarter turns.
- Largest centered valid crop after fine rotation.
- Nine crop manipulation modes: move, four sides, and four corners.
- Free or aspect-locked drag constraints expressed in source pixels.
- Minimum dimensions, centre/edge snapping, handle hit-testing, and bounds clamping.
- Centered crop-ratio and generic crop-plus-straighten mutation through the catalogue transaction boundary.
- Monotonic geometry revision.

## 2. Enforced architectural boundary

```text
React chrome
    │ semantic commands / state snapshots
    ▼
Tauri command boundary
    ├── native viewport engine and wgpu renderer
    ├── SQLite catalogue
    ├── verified content-addressed cache
    └── supervised media-worker process
```

The frame-critical path does not contain DOM nodes per asset, base64 image payloads, disk reads in the render pass,
or per-frame camera JSON synchronization.

## 3. Validation completed here

`npm run validate:local` currently passes 35 local contracts and covers:

- required repository artifacts;
- TypeScript syntax transpilation;
- lexical Rust delimiter, duplicate top-level function, and Tauri command-registration checks;
- Cargo/npm workspace membership, unique package names, confined path dependencies, and an acyclic local dependency graph;
- SQLite migrations 1–15, including native paths, snapshot staging, cache fingerprints, the recoverable rename
  journal and root-scoped Canvas boards, with N−1 upgrade and rollback fixtures;
- root-scoped, paged FTS5 search with canonical layout indices;
- root scan state;
- Browse cache selection, geometry invalidation, classification mutation, persisted quarter-turn rotation, and centered crop persistence;
- SQLite `quick_check`;
- generated JPEG with EXIF orientation 6;
- generated PNG downscaled to a 160 px preview;
- RGBA cache-container header and payload layout;
- bounded media protocol v4 source contracts with opaque native path and file-identity wires;
- crop-aware wgpu shader source contracts;
- centered crop-ratio math and quarter-turn visible-region preservation;
- pure selection-state transitions for replace, toggle, range, movement, boundaries and select-all;
- camera-derived visibility, disjoint overscan, distance ordering and active-job scheduling budgets;
- frame-coalesced pointer/wheel/pinch input, drag click suppression and the Rust inertia-loop source contract;
- logical-DPI camera and shader conversion contracts;
- camera-derived page alignment, final-page clamping, stale-request rejection and selected-asset retention;
- atlas slot deallocation and reuse contracts;
- progressive Focus scheduling, global navigation and predicted-neighbour fixtures;
- atomic batch classification/rotation and crop Apply/Cancel contracts;
- bounded virtual accessibility snapshots;
- worker generation, restart and lease-recovery contracts;
- persistent cache LRU, shared-blob accounting, orphan grace and startup reconciliation;
- Rust-only Capture/HDR contracts and synthetic extended-range fixtures;
- direct crop handles, locked/free resizing, snapping, fine-rotation fitting, Rust hit-testing, and renderer update
  contracts;
- local delivery deterministic replay, no-clobber copies, exact-stage queue recovery, runtime receipt reuse,
  delivery presets, secret-reference redaction, pCloud plans, S3/R2 conditional/presigned plans, and bounded Filen CLI
  execution contracts;
- Git whitespace checks.

The lexical Rust validator is not a compiler.

The pre-migration rename-UI candidate recorded a historical `quality:fast` pass with Node 22, Python 3.12, Rust 1.96,
360 unit tests, Chrome 9/9 and native macOS 9/9. Its React Doctor result was 80/100 with no error and four non-blocking
component-structure warnings. Those results cover scan cancellation, worker recovery, a real two-file rename followed
by its confirmed Undo, and the 10 000-image Grid→Focus path at that older source state; they are not evidence for the
current package migration. Generated E2E logs are sanitized before artifact validation.

During development of the Viewer/Compare checkpoint based on
`4aaa2e7bfe432cdbd7f3564f2f088927553154cd`, the macOS working tree had diagnostic, non-eligible validation because
it was intentionally dirty while the tranche was being finished:

- TypeScript typecheck is green; Vitest passes desktop 160/160, contracts 29/29, UI 3/3 and E2E support 24/24.
- Browser E2E passes 23/23, including Compare active-item navigation, Focus return, rename refresh fencing and the
  post-success negative case.
- Native macOS E2E passes restart seed 1/1, restart verify 1/1, desktop smoke 17/17, Tauri bridge 1/1 and the Metal
  viewport 1/1. The viewport proof includes three decoded samples, Compare accessibility/focus, simulated DPI
  transitions and surface/device recovery.
- Renderer tests pass 22/22, viewport-engine tests pass 12/12, desktop Rust tests pass 54/54 and strict desktop Clippy
  passes with every target and feature.
- The optimized smoke benchmark remains green at this base SHA on `iv-macos-arm64-local`; the Compare layout report
  contains 1,000 samples, 0.073333 ms total measured duration and a 0.25 µs maximum. This is useful regression
  evidence, not a milestone report, until the tree is committed and rerun clean.

## 4. Validation still required per platform

The versioned local runner replaces hosted automation. Current Windows evidence is split by the contract it proves:

- `82b22e0`: canonical npm/Rust package identities, restart 1/1 + 1/1 and native WebView2 smoke 19/19, including the
  worker, catalogue migration and three textured Vulkan cards;
- `5baafc0`: optimized 60-second native pan/zoom and real Win32 `SendInput`, with bounded RAM/VRAM growth;
- `d319fb6`: release process benchmark, browser 20/20, cold process→visible 5.048 s, Grid/Canvas p95 195 ms, idle CPU
  7.852% of one core, 634.7 MB working set and 917.1 MB private bytes across nine processes.
- `a78afe2`: current diagnostic process run, red at 19.054% of one core while the Vulkan renderer frame delta remains
  exactly zero; WebView2/Tauri/worker attribution is preserved and the 10% budget remains unchanged.
- `3d57999`: production release without E2E features or WebDriver, green at 3.439% of one core after a 30-second
  settle; native catalogue/cache/leases and WebView2 isolation are asserted, with nine processes, no port 4445 and no
  bundled artifact claim. The idle worker measures 0.00% after replacing its fixed 20 ms wakeup with a bounded wait to
  the one-second heartbeat; active jobs keep the 20 ms cadence.
- `a1f173e`: clean native profile with the opt-in named SMB gate, evidence-eligible and green 5/5; the SMB
  no-clobber/retry proof passes 1/1, restart passes 1/1 + 1/1, WebView2 passes 19/19 including the three textured
  Vulkan cards, and artifact safety passes. The smoke also proves the V04 missing/returned-file contract with the same
  asset and location identities plus preserved classification, Unicode note and rotation.
- `9bf4663`: clean native profile with the opt-in Windows scan-liveness gate, evidence-eligible and green 5/5;
  heartbeat lease renewal without a batch, cancel wakeup and SQLite BUSY retry pass 3/3, followed by restart 1/1 + 1/1,
  WebView2 19/19, sanitization and artifact safety.
- `48de411`: clean native profile with the opt-in catalogue-contention gate, evidence-eligible and green 5/5;
  empty creation/migration and existing-catalogue reopen each pass with four concurrent processes, followed by restart
  1/1 + 1/1, WebView2 19/19, sanitization and artifact safety.
- `212cb0b`: clean native profile with the opt-in Windows blocked-scan gate, evidence-eligible and green 5/5;
  the real NTFS oplock, bounded idle acknowledgement, lease takeover and stale-owner fencing pass 1/1, followed by
  restart 1/1 + 1/1, WebView2 19/19, sanitization and artifact safety. The native smoke also closes the Windows R11
  two-file preview/execute/Undo flow with unchanged location identities.
- `fe85625`: clean native R12 profile with the opt-in rename hard-kill gate, evidence-eligible and green 5/5;
  Forward/Undo crashes after staging/publication pass 4/4, followed by restart 1/1 + 1/1 and WebView2 19/19. The smoke
  closes Windows R12 with a two-row redacted native report, explicit Resume and startup recovery; sanitization and
  artifact safety pass.
- `f6ae31f`: clean R13 native profile with both rename hard-kill and Windows rename-chaos gates,
  evidence-eligible and green 8/8; the 1,000-file cycle passes 1/1, third-party protections 3/3, Windows faults 112/5
  pass 1/1 and hard-kill passes 4/4, followed by restart 1/1 + 1/1, WebView2 19/19, sanitization and artifact safety.
  This closes R13 on Windows; the same-content macOS replay remains required.
- `3d57999`: clean native profile with the opt-in Windows blocked-scan gate, evidence-eligible and green 5/5;
  the NTFS oplock/takeover proof passes 1/1 and WebView2 19/19 includes native cancel/retry. This closes V02 on
  Windows without claiming kernel-syscall interruption; sanitization and artifact safety pass.
- `8baf8f6`: latest clean native profile with the opt-in Windows physical display-move gate, evidence-eligible and
  green 5/5; the top-level Tauri window moves from `DISPLAY1` to `DISPLAY2` and back while the Vulkan overlay retains
  three textures and three visible items. Both displays report 96 DPI, so this proves physical migration but not
  mixed-DPI. Restart 1/1 + 1/1, WebView2 19/19, sanitization and artifact safety also pass.
- `9d87f0e`: elevated WPR preflight is red before application launch for both `Power.Verbose.File` and
  `CPU.Verbose.File` with `0x80070005` on Windows 10.0.26220. The token is High with
  `SeSystemProfilePrivilege`, no ETW logger is active, WPR remains stopped and no ETL is retained. The fail-closed
  parser/runner landed at `5b137de`; startup-failure cleanup is permanent at `2a14389`. This is host-blocked evidence,
  not process/system energy attribution, so V15 remains open.
- `591df33`: the explicitly selected Toolkit recorder produces a valid 31,653-byte WPR trace after native Win32 input
  1/1 and the release 60-second soak 1/1. WPA Generic Events hangs while `tracerpt.exe` exports the same ETL in about
  one second. The real events provide complete idle/active RAPL package intervals using picowatt-hour cumulative
  energy, but E3 event 37 exposes application names without exact target PIDs. The local correction therefore closes
  the system-measurement path only; process attribution, a clean post-fix rerun and macOS evidence remain open.
- `f629299`: the clean post-exporter run passes native Win32 input 1/1 and the release 60-second soak 1/1, then
  `wpr -stop` fails with `0x80070005` and reports that the collector filename was altered outside WPR. No ETL or energy
  report is produced. The runner had placed both file-mode staging and the final `power.etl` below the same recording
  directory; the follow-up separates `recording/staging` from the final ETL destination and requires a clean elevated
  rerun before this stop-path correction is considered proven.
- `9fff6f7`: the next clean start is blocked immediately with `0xc5583014` because the failed `f629299` stop left the
  project-owned `Infinite Viewer Energy Collector` ETW session running even though the named WPR status reports no
  active profile. The follow-up queries and stops only that exact collector before start and after any future stop
  failure. This is lifecycle recovery, not energy evidence; an elevated clean rerun remains required.
- `2b6a69c`: after reboot, WPR starts and saves the trace successfully; native Win32 input passes 1/1, while the release
  soak stays red because working-set growth is 100,749,312 bytes against the unchanged 67,108,864-byte budget. Latency,
  absolute working-set peak and VRAM budgets remain green. The runner then discards the trace before energy export due
  to the red workload, so no energy report exists. The follow-up preserves a benchmark-ineligible fail-closed energy
  report before propagating the workload failure; it does not convert the RAM regression into a pass.
- `040e50d`: clean elevated Windows proof closes the WPR system-measurement path. Native Win32 input and the release
  soak pass 1/1 each with 2,004 latency samples over 60.047 s; working-set growth is 58,032,128 bytes below the unchanged
  67,108,864-byte budget, while the red `2b6a69c` run at 100,749,312 bytes remains retained. `tracerpt` exports 195 E3
  and 78 Power Meter events; RAPL package energy measures 33.768 W idle and 78.687 W active (+44.919 W). E3 event 37
  exposes app names without target PIDs, with 11 candidate matches and `sameNameIsolation: false`, so process
  attribution and macOS remain open and the strict energy gate correctly stays red.

The earlier clean macOS `full` run at `5cedf95` remains historical evidence for its own source state: 48/48 local
steps, browser 8/8, native Tauri 5/5 and 150 Rust tests. It does not prove the current package migration, Windows HWND
overlay or process benchmark. A cross-platform milestone still requires both operating systems at the same current
Viewer SHA.

Generated reports are SHA-bound, require `gitDirty=false`, are sanitized locally and remain ignored by Git. The
historical green Windows process report is `artifacts/benchmarks/native-process-windows-d319fb6.json`; its
`measurementBoundary` explicitly includes WebDriver attachment and keeps `profileCold: false`. The current red
diagnostic is `artifacts/benchmarks/native-process-windows-a78afe2.json`. The separate current production gate is
`artifacts/benchmarks/native-production-idle-windows-3d57999.json`: it is green for its no-WebDriver boundary and
proves both native and WebView2 temporary-profile isolation. The earlier `df88981` report remains a historical CPU
observation, but its `profileCold: true` claim is invalid because Windows Known Folders ignored the runner's
`APPDATA/LOCALAPPDATA` overrides. The current gate does not erase the instrumented reds or close bundle and macOS.

The reproducible cross-platform commands remain:

```bash
npm ci
npm run verify:local -- --profile full
npm run verify:local -- --profile full --with-dependency-audits
```

The audited variant may contact npm and Rust advisory registries but uploads nothing. Neither OS result may be
extrapolated to the other, and automated desktop evidence does not replace the physical-device gates listed below.

## 5. Known limits

### Platform input remains partially validated

Windows routes wheel, Ctrl-wheel and pointer drag from the real Vulkan overlay HWND into the Rust controller; a release
`SendInput` fixture proves those three paths. A separate native gate moves the real window across two 96-DPI monitors
and back without losing the overlay or textures. Precision Touchpad gestures, physical mixed-DPI movement and the
current macOS gesture path still require representative hardware. Rust continues to own camera, inertia and rendering.

### Virtual pagination covers Grid and Canvas

Grid loads a row-derived window and Canvas an overlapping radial window of at most 1,024 assets. Both are driven by
the native camera without per-frame React or IPC state. Keyboard ranges and select-all remain limited to loaded assets
plus retained selections. Canvas persists freeform positions and can move the currently resident selected group in one
atomic commit, but catalogue paging still derives its window from the deterministic radial order. Spatial-bounds
queries, group operations beyond the resident window, lasso selection, resize and a minimap remain future work.

### Crop manipulation is target-validated only on Windows automation

Freeform side/corner handles, movement, aspect locking, snapping, fine straighten and catalogue persistence pass the
Windows Tauri/WebView2 smoke. Physical pointer capture across mixed-DPI displays and a current macOS replay remain
unproved.

### Higher Focus LODs remain future work

Focus progressively replaces 160 px with 640 px and prefetches immediate neighbours. The 1280/2560 LOD ladder,
hysteresis, full-resolution tiling and RAW development are not implemented.

### Cache identity is still preview-derived

Budgeting and orphan reconciliation now exist, but the current content-addressed key represents the decoded preview
container. Source-file content identity and cross-source deduplication remain future catalogue work.

### Delivery execution is source-complete but not target-compiled

The persistent runtime, local-folder executor, and bounded Filen CLI runner now exist in source, but they have not been
compiled or executed here. pCloud and S3/R2 still produce validated protocol plans only: HTTPS, multipart streaming,
OAuth, SigV4, and deterministic transport fixtures are absent. Keychain and Windows Credential Manager backends also
remain unimplemented; the production secret-store placeholder fails closed.

The local provider closes receipt-loss replay for runtime `Rename`, but replacement crash-injection around the
backup/publish boundary remains necessary. Filen still needs fake-process and process-tree termination tests on macOS
and Windows. Delivery is not exposed through Tauri commands or the React chrome.

### Physical platform validation is pending

Automated Windows evidence now covers WebView/native-surface composition, pointer routing, popovers, simulated DPI,
physical same-DPI display migration, surface/device loss and synthetic resume. Precision Touchpad behavior, physical
mixed-DPI migration, real sleep/resume, packaging, signing and the current macOS Apple Silicon replay remain open.

### Accessibility requires target validation

A bounded virtual tree now mirrors focused, selected and visible assets into DOM semantics. VoiceOver, Narrator and
NVDA behavior, focus announcements and large-selection ergonomics still require target-machine testing.

## 6. Next implementation sequence

The active task-by-task plan, including model, reasoning effort, engineering charge, dependencies and proofs, is the
[Viewer delivery roadmap](viewer-delivery-roadmap.md).

1. Close V0: restore Portly, split the working tree, fix device-loss and red benchmark maxima, then replay one clean
   SHA on macOS and Windows.
2. Close V1: make Grid ↔ Canvas reversible and measure the transition through the first correct native frame.
3. Run V2 and V3 after that contract: spatial whole-board Canvas and global fast Grid.
4. Close V4 on physical hardware, then produce the internal Viewer 0.1 bundle in V5.
5. Keep `bundle.active=false` until B12/B13 are explicitly decided. Capture, cloud and product AI remain frozen until
   the Viewer gate.

## 7. Target-machine acceptance corpus

```text
corpus/smoke
  100 JPEG/PNG files
  EXIF orientations 1, 3, 6 and 8
  duplicate filenames in nested folders
  one truncated file
  one source modified during decode

corpus/stress
  10,000 images
  portrait and landscape ratios
  1–40 MP dimensions
  slow external disk
  cache warm and cold runs
```

Capture commit SHA, OS, GPU adapter/backend, display refresh and scale, frame p50/p95/p99, input-to-frame latency,
queue lengths, cache hit rate, RAM, atlas usage, failed jobs and worker restarts.
