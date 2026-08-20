# Infinite Viewer — implementation status and handoff

> Snapshot: execution baseline updated on 11 August 2026.
>
> Scope: existing Viewer/Geometry/Delivery foundations plus observable batched library scans, root-scoped Browse,
> deterministic local-folder replay, bounded Filen CLI execution and repository quality evidence.

## 1. What exists

### Desktop shell

- Tauri 2 application shell.
- React 19 chrome using Base UI, StyleX and Quiet Gallery tokens.
- Dark and light themes.
- Sidebar, toolbar, contextual inspector, status line and command palette.
- Native folder picker with the required Tauri dialog capability.
- Grid, Canvas and Focus layout switch.
- Browser fallback for chrome work when Tauri is absent.

### Real Browse path

- Recursive JPEG/PNG folder discovery.
- Hidden entries ignored by default.
- Deterministic scan ordering and stable asset IDs.
- Source dimensions, byte size and modification time captured.
- Transactional scan application to SQLite.
- Missing locations reconciled by scan identity only after a complete scan; observed decode failures remain present.
- Camera-driven Grid pagination with 512-asset pages and at most 1,024 catalogue assets resident at once.
- Catalogue-global `layoutIndex` values preserve stable Grid positions across page replacement.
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
- JPEG/PNG metadata and preview decoding.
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
- Invalid cache entries fall back to a new worker request.

### Native viewport and renderer

- A wgpu surface is created from the Tauri `WebviewWindow`.
- Surface resize, DPI changes, clipping and surface recreation are handled.
- Rust owns camera state and the render path.
- Grid, Canvas and Focus layouts are generated outside React.
- Focus filters rendering to the active asset, fits its crop-aware bounds and restores the Browse camera on exit.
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
- Selection is represented in the native scene shader.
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

- SQLite migrations 1–6, including indexed root/search, canonical layout lookup paths and durable scan leases.
- WAL mode, foreign keys and busy timeout.
- Root-scoped, paged FTS5 search with canonical Grid indices and stale-result cancellation. A Unicode user note is
  stored on the asset (`asset_metadata` `user/note`) and indexed in the FTS `metadata` column in the same
  immediate transaction; it survives catalogue reopen. Semantic Tauri commands `library_set_asset_note` and
  `library_read_asset_note` decode at the Effect boundary. The Quiet Gallery inspector edits the note from the
  keyboard, shows empty and error states, and reloads a persisted Unicode note after a native scan.
- Roots, assets, locations, metadata, collections, boards, tags, ratings, labels, geometry, cache and imports.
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
  owner, and a late batch from that owner is rejected. macOS replay remains due.
- Native viewport creation is bounded to five seconds per attempt. A transient surface/adapter/device startup failure
  releases the host lock and the React boundary retries with exponential backoff from 100 ms to five seconds instead of
  leaving the renderer label permanently on `initializing`.
- Catalogue opens are serialized inside the process by a mutex and across processes by an exclusive
  `<db>.open-lock` file. Each migration rechecks its exact version under an immediate transaction.
  Windows four-process creation and reopen are green at `be43100`; macOS replay remains due.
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
- SQLite migrations 1–11, including native paths, snapshot staging, cache fingerprints and the recoverable rename
  journal, with N−1 upgrade and rollback fixtures;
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

For the current rename-UI candidate, `quality:fast` passes end to end with Node 22 and Python 3.12. Rust 1.96 format,
workspace check, strict Clippy and all 360 unit tests pass. React Doctor latest on the changed surface reports 80/100
with no error and four non-blocking component-structure warnings. Browser E2E passes 9/9 in Chrome and native macOS
E2E passes 9/9 in the Tauri WebView, including scan cancellation, worker recovery, a real two-file rename followed by
its confirmed Undo, and the 10 000-image Grid→Focus path. Generated E2E logs are sanitized before artifact validation.

## 4. Validation still required per platform

The versioned local runner replaces hosted automation. The previous clean macOS `full` run for local commit `5cedf95` passes
all 48 steps with no failure or skip. Browser E2E passes 8/8, native macOS E2E passes 5/5, and 150 Rust tests pass.
The manifest is SHA-bound, clean (`gitDirty=false`) and evidence-eligible.

Grouped FTS5 refresh and unchanged-row elision reduce `corpus-catalog-apply-warm` from 44.18 seconds to 315 ms p95 in
the clean `full` run. Two additional independent `performance` runs at the same SHA measure 281 ms and 331 ms p95;
the 30-second budget was not loosened. A deterministic SQLite VM-step regression test prevents the former quadratic
per-asset FTS deletion pattern from returning.

The runner now removes every expected benchmark report and the native E2E binary before its producer runs. It rejects
missing reports and benchmark JSON whose SHA differs from the current manifest, so an interrupted step cannot be
summarized from residual evidence.

Windows must still replay the exact same clean commit before a cross-platform milestone is accepted:

```bash
npm ci
npm run verify:local -- --profile full
npm run verify:local -- --profile full --with-dependency-audits
```

The audited run may contact npm and Rust advisory registries but uploads nothing. Native WebView2, WGC, Windows file
identity, mixed-DPI and representative hardware behavior cannot be inferred from the macOS result.

## 5. Known limits

### Raw platform input shims are not implemented

Live pointer, wheel and WebKit gesture events are now coalesced in the WebView and applied to the Rust camera. Rust
owns inertia and rendering after release. This is not yet direct `NSEvent`, `WM_POINTER`, or DirectManipulation
capture; macOS and Windows target testing must validate gesture fidelity before the input layer is considered final.

### Virtual pagination currently covers Grid only

Grid loads a camera-derived window of at most 1,024 assets. Canvas still receives the currently loaded window rather
than a dedicated virtual board store. Keyboard ranges and select-all are likewise limited to loaded assets plus
retained selections.

### Crop manipulation is implemented but not target-validated

Freeform side/corner handles, movement, aspect locking, snapping, fine straighten, and the native crop overlay are now
implemented in source. They have not been compiled or exercised against real macOS/Windows pointer capture, mixed DPI,
or a GPU surface in this environment.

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

### Platform validation is pending

The WebView/native-surface composition, pointer routing, popovers, trackpad behavior, mixed-DPI transitions,
sleep/resume, packaging and signing must run on macOS Apple Silicon and Windows x64.

### Accessibility requires target validation

A bounded virtual tree now mirrors focused, selected and visible assets into DOM semantics. VoiceOver, Narrator and
NVDA behavior, focus announcements and large-selection ergonomics still require target-machine testing.

## 6. Next implementation sequence

1. Reproduce the clean macOS `full` baseline locally on Windows at commit `5cedf95`, with dependency audits kept as an
   explicit network-enabled profile.
2. Replace lossy path identities with a reversible native `PathKey`, migrate the catalogue, and implement Windows
   `FILE_ID_INFO` before any user-facing filesystem rename.
3. Complete the bounded scanner, source-change/cache recovery and the native 10k folder → grid → Focus E2E on macOS and
   Windows, including RAM/VRAM plateau and optimized percentile evidence.
4. Implement the pure rename planner, durable journal, same-volume staging, crash recovery and Undo-by-fingerprint;
   then add the optional local Magika type detector outside the critical scan/render loops.
5. In parallel after the baseline and path contracts are stable, implement isolated ScreenCaptureKit and WGC/D3D11
   backends, native region overlays, atomic save and persistent clipboard publication.
6. Join the three vertical slices and build internal unsigned artifacts only. Signing, notarization, remote generative
   AI and the complete annotation suite remain outside the current milestone.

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
