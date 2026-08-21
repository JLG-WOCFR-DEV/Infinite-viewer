# Atlas — Codex handoff 0.6

## Handoff purpose

This document transfers the complete Atlas workspace to Codex after the Delivery Runtime 0.6 source milestone.

The immediate objective is **not** to redesign the application, replace Rust with another language, add new visual
features, or activate live cloud accounts. The immediate objective is to establish a green target-machine build,
execute the existing laboratories, correct source-level defects revealed by the compiler and runtime, and preserve the
accepted architecture while converting unverified source into measured behavior.

## Source of truth

Use the Git bundle or source archive supplied with this handoff. After cloning the bundle:

```bash
git status --short
git log --oneline --decorate -20
git rev-parse HEAD
```

The source implementation for this milestone is introduced by:

```text
466b9be feat(delivery): execute persistent jobs with crash recovery
bd82e9a test(validation): audit delivery runtime without a compiler
```

The final handoff/documentation commit sits above them. Record the exact `HEAD` in every validation report and pull
request.

## Truthfulness boundary

The current environment did **not** contain Cargo, rustc, rustfmt, Clippy, or installed frontend dependencies.
Therefore:

- the Rust workspace has not been compiled;
- unit tests have not run through Cargo;
- the Tauri application has not launched;
- wgpu has not created a target GPU surface;
- the local delivery lab has not executed as a Rust binary;
- the Filen CLI runner has not spawned a real or fake process;
- pCloud and S3/R2 have no live transport;
- no signed package exists;
- no performance claim is proven.

`npm run validate:local` is a substantial offline structural and behavioral fixture suite, but it is not a substitute
for a compiler or target execution.

## Non-negotiable architecture

Do not change these decisions during compile repair unless a concrete compiler or target-platform failure proves them
unworkable and the change is recorded in a new ADR.

### Viewport

- Rust owns the camera, scene graph, spatial hash, culling, picking, high-frequency input, inertial motion, LOD state,
  texture residency, crop interactions, and wgpu rendering.
- React is chrome: sidebar, toolbar, inspector, dialogs, command palette, progress, preferences, and accessibility
  mirror.
- Do not send camera state, pointer movement, image pixels, or per-frame scene JSON through React/Tauri.
- Do not introduce a Skia-first renderer or a planned renderer migration.

### Media

- codecs remain in a separate Rust worker process;
- the worker communicates through versioned semantic messages and managed leases;
- large image payloads do not become base64 or JSON;
- Atlas remains functional if the worker crashes and restarts.

### Catalogue

- SQLite with WAL, FTS5, foreign keys, and migrations remains the local source of truth;
- file path is a location, not the sole asset identity;
- geometry is non-destructive and revisioned;
- preview cache references are verified against asset geometry revision.

### Capture sibling

- the screenshot/HDR application is a separate executable and permission surface;
- only genuinely shared crates move into `foundation`-style boundaries;
- ScreenCaptureKit and Windows Graphics Capture remain platform-specific;
- MacShot, Flameshot, RapidRAW, ViewSkater, Shottr, and other repositories are references only. Do not copy GPL/AGPL
  code or resources.

### Delivery

- delivery is `ArtifactSet → DeliveryJob → persistent queue → ProviderExecutor → RemoteObject → optional ShareLink`;
- secrets never enter SQLite jobs, logs, React state, crash reports, or CLI argument values;
- provider side effects must use deterministic addressing, provider idempotency, or an explicit documented at-least-once
  policy;
- no shell execution for external provider tools;
- no live cloud transport without deterministic fixtures and failure classification.

## Workspace map

```text
apps/
├── desktop/                      Atlas Tauri + React desktop application
├── delivery-lab/                persistent delivery smoke and recovery CLI
└── hdr-lab/                     synthetic HDR/color-contract CLI

packages/
├── contracts/                   TypeScript semantic contracts
├── ui/                          shared Quiet Gallery UI
└── test-utils/                  frontend test helpers

crates/
├── accessibility-bridge/        bounded virtual accessibility tree
├── atlas-app/                   application-domain state
├── atlas-bench/                 benchmark contracts and output
├── cache-store/                 content-addressed preview blobs
├── capture-core/                capture/HDR platform-neutral contracts
├── catalog-store/               SQLite catalogue and migrations
├── color-core/                  color descriptions and SDR reference tone map
├── delivery-core/               artifacts, plans, capabilities, state machine
├── delivery-queue/              durable schema-v4 queue and receipts
├── delivery-runtime/            claims, execution, retry, progress, cleanup
├── geometry-core/               crop, rotation, snapping, transformations
├── library-scanner/             recursive catalogue discovery
├── media-protocol/              worker protocol and lease descriptors
├── media-worker/                decode runtime and codecs
├── platform-integration/        target platform boundaries
├── provider-filen-cli/          Filen plans and bounded no-shell runner
├── provider-local-folder/       atomic local/synchronized-folder executor
├── provider-pcloud/             validated pCloud protocol plans
├── provider-s3/                 validated S3/R2 protocol and signing plans
├── renderer-wgpu/               GPU surface, atlas, scene and crop overlay
├── secret-store/                secret references and fail-closed backend
└── viewport-engine/             camera, input, spatial scene, visibility
```

## Current product state

### Browse

Implemented in source:

- recursive JPEG/PNG scan;
- deterministic ordering and stable IDs;
- camera-driven virtual Grid window;
- 512-item catalogue pages and at most 1,024 resident assets;
- Grid and synthetic Canvas layouts;
- native picking and multiple selection;
- frame-coalesced pointer/wheel/pinch bridge;
- Rust-owned inertial movement;
- mixed-DPI logical camera model;
- rating, favorite, label, and batch rotation mutations;
- command palette and browser fallback.

Not yet target-proven:

- WebView/wgpu z-order and pointer routing;
- native raw `NSEvent`/`WM_POINTER` shims;
- 60/120 Hz frame budgets;
- large real-library memory behavior.

### Focus

Implemented in source:

- progressive 160 → 640 preview replacement;
- catalogue-global navigation independent of the resident Grid page;
- immediate neighbor prefetch;
- Focus camera fit and Browse camera restoration;
- crop-aware bounds.

Not implemented:

- 1280/2560 LOD ladder;
- full-resolution tiled rendering;
- RAW development;
- color-managed target validation.

### Geometry

Implemented in source:

- EXIF-normalized geometry;
- quarter turns and flips;
- normalized crop;
- ratio presets;
- free crop with side/corner handles;
- move, minimum dimensions, snapping, aspect lock;
- fine straighten from -45° to +45°;
- automatic valid crop contraction;
- Rust-owned hit-testing and drag lifetime;
- native crop overlay and Apply/Cancel session;
- one monotonic geometry revision.

Target work:

- compile and exercise on Retina and Windows mixed-DPI screens;
- verify pointer capture loss and cancellation;
- visually compare CPU geometry and shader UV mapping;
- add golden image fixtures.

### Accessibility

Implemented in source:

- bounded native semantic snapshot;
- focused and selected priority;
- visible logical ordering;
- DOM listbox mirror with active descendant and set position/size.

Target work:

- VoiceOver, Narrator, and NVDA announcements;
- focus transfer between chrome and viewport;
- large-selection ergonomics;
- contrast and color-blindness audit.

### Worker and cache

Implemented in source:

- separate JSONL worker process;
- protocol v2 handshake;
- generation-scoped events;
- heartbeat, startup timeout, bounded restart backoff;
- latest-wins scheduling and cancellation;
- JPEG/PNG metadata and 160/640 preview decode;
- EXIF orientation;
- file-backed leases with checksum;
- locked per-generation lease sessions;
- cache container verification;
- atomic cache publication;
- 2 GiB persistent LRU maintenance;
- shared-blob accounting and orphan grace.

Target work:

- process kill/freeze fixtures;
- multi-instance lease tests;
- worker malformed-message tests;
- memory and disk pressure;
- source-content identity beyond preview-derived cache keys.

## Delivery Runtime 0.6

### Core execution

`atlas-delivery-runtime` now provides:

- `ProviderRegistry`;
- `ProviderExecutor`;
- cooperative `CancellationToken`;
- `ProgressSink`;
- bounded exponential `RetryPolicy`;
- one-job `run_once` execution;
- exact-stage recovery;
- per-artifact receipt reuse;
- public-link receipt reuse;
- explicit remote deletion and link revocation;
- structured run outcomes.

Execution stages:

```text
Queued
→ Exporting       validate local artifacts
→ Uploading       upload only artifacts without valid receipts
→ CreatingLink    reuse or create one valid link
→ Completed
```

Failures become:

```text
RetryWait         exact failed stage + next attempt + incremented retry count
Failed            fatal or exhausted retry budget
Cancelled         cooperative terminal cancellation
Paused            operator-controlled; resume returns to claimable work
```

### Queue schema v4

`atlas-delivery-queue` now stores:

- destination and share options;
- state and exact resume stage;
- upload attempts and retry count separately;
- next attempt and last error;
- one remote object per `(job_id, artifact_id)`;
- provider/remote identity index;
- share links and revocation time.

Critical migration checks:

- v1 adds destination and retry count;
- v2/v3 add retry count and rebuild old remote-object identity;
- v4 verifies current structure;
- `PRAGMA quick_check` remains part of fixtures.

### Local provider

Runtime execution supports:

- cancellation during chunked copy;
- verified byte count and `sync_all`;
- no-clobber publish;
- synchronized/network-folder fallback when hard links are unavailable;
- replacement rollback attempt;
- deterministic artifact-UUID naming for runtime `Rename`;
- BLAKE3 comparison when a deterministic target survived but its SQLite receipt did not;
- idempotent delete.

Important remaining risk:

- crash injection is needed between moving an existing replacement to backup and publishing the new file;
- stale `.atlas-upload-*` and `.atlas-replaced-*` maintenance is not yet a complete journaled recovery system.

### Filen CLI provider

Source includes:

- CLI v0.2.7 minimum;
- explicit absolute executable;
- `--skip-update`, `--quiet`, `--json`;
- default profile or explicit auth config;
- deterministic encrypted archive path;
- private upload and trash-aware removal;
- no shell;
- null stdin;
- concurrent bounded stdout/stderr draining;
- timeout and cancellation;
- version caching;
- retry/fatal classification.

Before UI activation, add fake executables for:

1. valid version and successful JSON upload;
2. old version;
3. malformed version;
4. authentication failure;
5. transient network failure;
6. timeout;
7. cancellation;
8. stdout above limit;
9. stderr above limit;
10. child spawning a descendant that inherits pipes.

If process-tree tests fail, use a Windows Job Object and a macOS/Unix process group. Preserve the no-shell rule.

### pCloud and S3/R2

These crates contain validated plans only. They do not implement `ProviderExecutor`.

Do not connect them directly to `reqwest` before creating a common bounded transport abstraction with:

- fixed allowlisted endpoint from provider config;
- TLS only;
- request timeout;
- connect timeout;
- upload progress;
- cancellation;
- response-body limit;
- redacted diagnostics;
- retry class;
- deterministic fixture transport;
- no automatic redirect to an untrusted host.

pCloud must additionally prove:

- OAuth callback and state validation;
- US/EU API host persistence;
- token storage in OS secret store;
- multipart/PUT behavior;
- deterministic retry behavior despite `renameifexists`;
- link creation, expiration, password reference, revoke, delete;
- long-link default.

S3/R2 must additionally prove:

- SigV4 against official vectors;
- streaming body hash policy;
- conditional `If-None-Match: *` behavior;
- deterministic key for rename;
- clock-skew errors;
- R2 region `auto`;
- presigned GET maximum seven days;
- custom-domain direct URL separated from S3 endpoint URL.

## First Codex session: exact order

Do not start by editing architecture. Establish the environment and capture every failure.

```bash
node --version
npm --version
rustc --version
cargo --version
git status --short
git rev-parse HEAD

npm install
npm run doctor:strict

cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

npm run format:check
npm run lint
npm run typecheck
npm run test
npm run react:doctor
npm run build --workspace @infinite-viewer/desktop
cargo check -p infinite-viewer-desktop
```

Record output to `artifacts/validation/<date>-initial/` before making fixes.

Then run laboratories:

```bash
cargo run -p atlas-delivery-lab -- smoke-local
cargo run -p atlas-hdr-lab -- inspect-synthetic
```

Only after both compile should the Tauri shell be launched:

```bash
npm run dev --workspace @infinite-viewer/desktop
```

## Compiler-repair protocol

1. Fix syntax, missing imports, incorrect API versions, and type mismatches first.
2. Do not suppress errors with broad `allow` attributes.
3. Do not replace typed errors with strings merely to compile.
4. Do not remove tests or validators that reveal failures.
5. Keep commits narrow and rerun the affected crate test after each fix.
6. Run the complete workspace after each repair group.
7. Record external crate API corrections in the handoff or a new ADR when they alter behavior.

### Likely compile hotspots

Inspect these first:

- `crates/delivery-queue/src/lib.rs`
  - `rusqlite::Connection::unchecked_transaction` availability and borrowing;
  - v2/v3 table rebuild and index recreation;
  - SQL UUID parameter conversions;
  - schema-v4 tests.
- `crates/delivery-runtime/src/lib.rs`
  - trait-object `Arc<dyn ProviderExecutor>` bounds;
  - error conversion in tests;
  - `Option::is_none_or` versus configured MSRV;
  - Clippy on large test functions and needless borrows.
- `crates/provider-local-folder/src/lib.rs`
  - `blake3::Hash` comparison;
  - `Uuid::as_simple` formatting;
  - Windows rename/hard-link semantics;
  - `thiserror` source-field rules in rollback errors.
- `crates/provider-filen-cli/src/lib.rs`
  - child pipe ownership and thread joins;
  - `Child::kill`/`wait` behavior on target OS;
  - poison-error mapping;
  - process output/error redaction;
  - process-tree termination.
- `apps/delivery-lab/src/main.rs`
  - temporary-directory lifetime;
  - JSON serialization of path values and run outcomes.
- existing Tauri/wgpu code
  - wgpu 29 surface acquisition and presentation APIs;
  - Tauri 2 raw-window-handle integration;
  - macOS transparency and WebView composition.

## Required target tests

### Local delivery crash matrix

Add deterministic hooks at these points:

```text
A. before opening source
B. halfway through temporary copy
C. after fsync, before publish
D. after publish, before provider return
E. after provider return, before SQLite receipt
F. after receipt, before next artifact
G. after all receipts, before completion
H. replacement after backup move, before new publish
```

Acceptance:

- no partial destination is presented as complete;
- runtime `Rename` creates at most one deterministic remote file;
- recovery reuses recorded receipts;
- no job skips its failed stage;
- `quick_check` is `ok` after every restart;
- backup/temp residue is either recovered or explicitly reported.

### Delivery concurrency

Open two queue connections and attempt simultaneous claims. Exactly one may own each job. If Atlas ever introduces a
second delivery process, add owner ID and claim lease/expiry before enabling it.

### Secrets

Implement platform stores only after tests verify:

- values never serialize;
- debug output is redacted;
- deletion is real;
- account switching does not alias references;
- logs and panic reports contain no secret;
- invalid references fail closed.

### Viewport

Run on:

- Mac mini Apple Silicon with Retina and external 1× screen;
- Windows x64 with Precision Touchpad where available;
- SDR and P3/HDR display configurations.

Capture:

- frame p50/p95/p99;
- input-to-frame latency;
- atlas bytes and occupancy;
- worker queue and restarts;
- RAM and CPU;
- idle energy;
- mixed-DPI transitions;
- sleep/resume and device loss.

## Recommended commit sequence

Use this order unless compiler failures require smaller preparatory commits:

```text
1.  fix(build): compile delivery core queue and runtime
2.  fix(build): compile local and Filen provider executors
3.  test(delivery): execute local smoke and receipt recovery
4.  test(filen): add deterministic fake CLI process matrix
5.  fix(viewport): compile Tauri wgpu surface on macOS
6.  test(viewport): record first real frame and input metrics
7.  feat(secrets): add macOS Keychain backend
8.  feat(secrets): add Windows Credential Manager backend
9.  feat(transport): add bounded redacted HTTP abstraction
10. feat(pcloud): execute OAuth upload link revoke and delete fixtures
11. test(sigv4): verify official signing vectors
12. feat(s3): execute conditional upload and presigned GET fixtures
13. feat(delivery-ui): expose semantic queue controls and progress
14. test(packaging): produce unsigned smoke bundles
15. docs(status): record verified runtime milestone
```

Do not combine live pCloud and S3 activation into one pull request.

## Definition of done for the next milestone

A milestone may be called **compiled delivery alpha** only when all of the following are true:

- `cargo fmt`, `cargo check`, `cargo test`, and `cargo clippy -D warnings` pass for the workspace;
- frontend install, lint, typecheck, test, React Doctor, and production build pass;
- local delivery lab executes successfully on macOS and Windows;
- crash recovery matrix passes for local `Rename`;
- queue migration fixtures execute through Rust tests;
- fake Filen process matrix passes on both targets;
- no raw secret appears in test logs;
- Tauri starts and the existing Browse/Focus path still functions;
- validation report includes exact SHA, OS, compiler versions, and failures fixed;
- no architecture boundary above was weakened merely to obtain green checks.

A milestone may be called **cloud delivery alpha** only after the above plus:

- OS secret stores work on both targets;
- pCloud fixture and one opt-in live account pass;
- SigV4 official vectors pass;
- S3/R2 fixture and one opt-in test bucket pass;
- public links can be revoked and remote objects deleted;
- retry, cancellation, timeout, and redaction are verified;
- the UI displays provider capabilities rather than unsupported controls.

## Known technical debts to preserve visibly

Do not silently erase these from status documents:

- no raw native macOS/Windows trackpad shim;
- Grid-only virtual pagination;
- 640 px maximum Focus LOD;
- no RAW/video pipeline;
- preview-derived cache identity;
- no target accessibility validation;
- no platform secret backend;
- no pCloud/S3 transport;
- local replacement recovery is not journal-complete;
- Filen descendant-process termination is unverified;
- no signed packaging;
- no real performance measurement.

## Files to read before editing

Start with:

```text
docs/implementation-status.md
docs/delivery-runtime-0.6.md
docs/adr/0001-native-wgpu-viewport.md
docs/adr/0002-react-is-chrome-not-render-loop.md
docs/adr/0003-media-worker-process.md
docs/adr/0016-system-secret-storage.md
docs/adr/0017-pcloud-protocol-boundary.md
docs/adr/0018-s3-r2-protocol-boundary.md
docs/adr/0019-filen-cli-private-archive.md
docs/adr/0020-persistent-delivery-execution.md
docs/adr/0021-bounded-external-processes.md
```

Then inspect the core in this order:

```text
crates/delivery-core/src/lib.rs
crates/delivery-queue/src/lib.rs
crates/delivery-runtime/src/lib.rs
crates/provider-local-folder/src/lib.rs
crates/provider-filen-cli/src/lib.rs
apps/delivery-lab/src/main.rs
```

For the desktop path:

```text
apps/desktop/src-tauri/src/viewport_host.rs
apps/desktop/src-tauri/src/media_worker_host.rs
apps/desktop/src-tauri/src/preview_cache.rs
crates/viewport-engine/src/lib.rs
crates/renderer-wgpu/src/lib.rs
apps/desktop/src/hooks/use-viewport-input.ts
apps/desktop/src/hooks/use-media-preview-pipeline.ts
```

## Commands that must remain useful

```bash
npm run validate:local
npm run doctor
npm run doctor:strict
python3 scripts/validate-workspace-manifests.py
python3 scripts/validate-rust-structure.py
python3 scripts/validate-delivery-queue.py
python3 scripts/validate-delivery-runtime.py
python3 scripts/validate-local-delivery.py
python3 scripts/validate-filen-cli-provider.py
```

Offline validators may be strengthened, but never use them to imply successful compilation.

## Security guardrails

- Never log OAuth tokens, access keys, secret keys, passwords, 2FA codes, auth-config contents, or presigned URLs.
- Treat a presigned URL as a secret until expiry.
- Redact provider response bodies before attaching them to user-visible errors.
- Bound every response body and process output.
- Do not follow arbitrary HTTP redirects with credentials.
- Do not accept a provider endpoint from an upload response unless it passes the provider allowlist.
- Never invoke Filen through a shell.
- Keep auto-update disabled inside delivery jobs.
- Secure redaction in the capture product must flatten pixels on export; blur and pixelation are not redaction.
- Do not make a project file public when it contains the unredacted capture source.

## Product guardrails

- Quiet Gallery remains image-first but must expose long operations and failures visibly.
- Delivery progress belongs in a persistent activity surface, not only a transient toast.
- The default capture workflow should eventually be “share SDR + archive HDR privately”.
- pCloud and S3/R2 can provide public links; Filen remains private archive until its machine link API is proven.
- Atlas and Capture keep separate databases and permission sets.

## Final instruction to Codex

Begin with evidence. Run the complete build and validation matrix, preserve the first failure logs, and repair the
workspace without architectural rewrites. Do not start live cloud integration until the local runtime and fake-process
matrix are green. Every claim in the next handoff must distinguish source implementation, compiled behavior, target
execution, and measured performance.
