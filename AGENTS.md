# Infinite Viewer agent instructions

Internal `atlas-*`, `@atlas/*` and `ATLAS_*` names are a transitional codename. Do not rename them blindly: texture
atlases are also a legitimate renderer concept.

## V1 freeze

- Since 2026-10-24 the Tauri V1 (`apps/desktop`, `packages/`) is frozen: no new features or lots. Only fixes in
  reusable Rust crates continue, each with its regression test. A shell change is allowed only when such a fix needs
  it to compile, and must not change behaviour. See `docs/plans/2026-10-24-phase-1-fondations.md`. The fast gates
  decode every fixture of the repository through the V1 and compare the result with recorded hashes
  (`crates/media-worker/tests/v1_bytes.rs`): record them again only for an intended change or a system update, and say
  which in the commit.
- The V1 rules below stay in force for `apps/desktop` and `packages/`. The v2 section applies to
  `apps/viewer-gpui` and the v2 crates.

## Architectural boundaries

- Do not move camera, culling, picking, LOD selection or animation into React.
- Do not send per-frame camera state through Tauri IPC.
- Do not return image pixels or base64 data through Tauri commands.
- Keep Rust core crates independent of Tauri wherever practical.
- Treat the media worker as a separate process, even before it has real codecs.

## V1 frontend conventions (`apps/desktop`)

- TypeScript strict mode.
- Kebab-case filenames.
- Base UI for accessible interaction primitives.
- StyleX for component styling and theme variables.
- Zustand only for UI state local to the chrome.
- Effect at I/O and decoding boundaries.
- oxlint, oxfmt and React Doctor are required quality gates.

## v2 (`apps/viewer-gpui` and v2 crates)

ADR 0035 is the reference.

- Camera, gestures, culling, picking, LOD selection and animation live in `viewport-engine`, never in a GPUI view
  or entity. Views send semantic commands and render coalesced semantic state.
- Image pixels never enter chrome state. Decoded images move between the media worker, the cache and the renderer
  only.
- Chrome code imports `ui-kit`, never `gpui_component` or `gpui_kit` directly. Only `crates/ui-kit` may name
  those types.
- Every interactive control has an accessible name. Visible text goes through `ui-kit` `text()` or `label()` so
  it becomes an accessibility node.
- GPUI element IDs used by tests are public test contracts, like `data-testid` in V1. The versioned AX tree
  snapshot and the macOS focus walk (`shell.macos-focus.txt`) are tests: explain every diff.
- A focusable control's accessibility node must track the focus handle that actually receives keyboard focus:
  GPUI announces only that element. Wrap a GPUI Component control in `ui-kit` when its node and its focus differ.
- Headless tests outside `ui-kit` use `ui_kit::testing` (feature `test-support`). Register a container with
  `.test_support()` before a test queries it; the test layer never sees `Text` nodes, so state a test reads goes in
  an accessible name.
- Plain-key shortcuts (no ⌘/Ctrl/Alt) are bound in the pane context only, never where text is typed.
- Popovers over the viewport are `WindowKind::PopUp` windows.
- `viewport-surface` and the core crates do not depend on GPUI. They take `raw-window-handle` handles.
- GPUI, gpui-kit and wgpu versions are pinned with `=`. An upgrade is its own change, at most monthly, gated as
  described in ADR 0035.
- Rust filenames are `snake_case` and every module sits at the path rustc resolves, without `#[path]`; this holds
  for all of `crates/` since P1.7. Integration tests and benches go in `tests/` and `benches/`. A white-box test
  that needs private items is a `tests` (or `bench`) child module of the code it covers, in that module's
  directory.
- Use `tracing` for diagnostics, never `println!` or `eprintln!` outside tests. A binary may still print its report
  or its fatal exit error. Errors at crate boundaries are typed.
- The colour working space is f16 linear Rec.2020 with 1.0 = 203 cd/m². A codec wrapper never narrows to 8 bits.
  Each wrapper has a test with a fixture deeper than 8 bits.
- Decoding runs in `decode-worker`, a separate process, and pixels cross in shared memory through `media-transport`,
  which links no codec. The app never depends on `media-decode`. The V1 `media-worker` and `media-protocol` stay as
  they are: they are in the frozen closure.
- Bump `preview_cache::PIPELINE_VERSION` whenever decoding or colour conversion changes a file's samples, or the
  cache entry format changes: cached previews are otherwise served stale.
- libdav1d is linked statically from `target/libdav1d/`: run `sh scripts/build-libdav1d.sh` once per checkout
  before building the v2 crates. It downloads pinned, checksummed sources; never link a system libdav1d instead.

## Visual direction

- Quiet Gallery: image first, compact professional density.
- No decorative gradients, glassmorphism or purple accents.
- Light and dark themes from the first milestone.
- Pastel yellow is reserved for active state, focus and selection.

## Quality and evidence

- All quality automation is local-only. Do not add or enable GitHub Actions, Dependabot or another hosted runner without
  the user's explicit approval.
- Rust formatting is owned by `rustfmt`; linting is owned by rustc warnings and Clippy.
- Do not silence a workspace lint globally to fix one module. Use a narrow, justified local allowance only when the conversion is intentional.
- Every bug fix needs a regression test at the lowest useful layer.
- V1: browser E2E is required before a handoff or push; native Tauri E2E is required locally on each affected OS for
  window, WebView, IPC or platform behavior.
- v2: `npm run quality:v2` (profile `v2`) is required before a handoff or push. It runs the headless GPUI tests and AX
  snapshot, then drives the app (layer autotest with per-platform checks, startup and memory benchmark, plus the
  `NSAccessibility` snapshot on macOS), which needs an unlocked session and an otherwise idle machine. The app takes
  the foreground, so on macOS every launch waits for 60 s without keyboard or pointer input and the first input closes
  it: never work around this to get a green run, and set `INFINITE_VIEWER_V2_TAKE_FOCUS=1` only when the person at the
  Mac asks for it. Its report says what it covered: tests run and skipped, and whether the photo corpus was there. Set `INFINITE_VIEWER_V2_CORPUS` to
  the corpus folder: a run without it did not check decoding on photos, and is not evidence for a change of the
  decoders or of colour conversion. Before a session on another OS, `scripts/v2-cross-clippy.sh linux|windows`
  type-checks its `cfg` code from macOS. For window, layer, input or platform changes, also run the relevant manual
  checks locally on each affected OS.
- Stable `data-testid` attributes are public test contracts. Do not bind E2E tests to generated StyleX classes.
- Flaky tests stay red. A retry may collect evidence but cannot convert nondeterminism into a pass.
- Viewport, cache, scheduler and rendering changes require optimized benchmark JSON with p50, p95, p99, maximum, sample count, duration, git SHA and machine identity.
- Never loosen a performance budget without attaching the old and new raw reports and explaining the regression.
- Generated artifacts belong under `artifacts/` and must not contain secrets, OAuth tokens, local library paths or source image bytes.

## Development servers

- Always use Portly (`portly ...`) to start, stop, restart, inspect, or keep local development servers running.
- Start with `portly status`. Use `portly status --details` only for the full inventory and metrics, and `--json` only for machine-readable fields. Reuse a healthy managed server; if an in-scope server is running outside Portly, register it and use `portly take-over <project/server> --json`.
- For long-lived or reusable work, create a project and server.
- For builds, tests, code generation, previews, demos, and other bounded one-off work, run `job_id="$(portly temp '<command>' --path <folder> --timeout 30m)"`, then `portly wait "$job_id"`. `temp` returns immediately with an ID; `wait` prints captured logs and exits with the command's real code. A timeout kills the whole process group and exits with code `124`.
- Never launch persistent development servers directly, in the background, or through another supervisor.
