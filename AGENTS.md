# Infinite Viewer agent instructions

Internal `atlas-*`, `@atlas/*` and `ATLAS_*` names are a transitional codename. Do not rename them blindly: texture
atlases are also a legitimate renderer concept.

## Architectural boundaries

- Do not move camera, culling, picking, LOD selection or animation into React.
- Do not send per-frame camera state through Tauri IPC.
- Do not return image pixels or base64 data through Tauri commands.
- Keep Rust core crates independent of Tauri wherever practical.
- Treat the media worker as a separate process, even before it has real codecs.

## Frontend conventions

- TypeScript strict mode.
- Kebab-case filenames.
- Base UI for accessible interaction primitives.
- StyleX for component styling and theme variables.
- Zustand only for UI state local to the chrome.
- Effect at I/O and decoding boundaries.
- oxlint, oxfmt and React Doctor are required quality gates.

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
- Browser E2E is required before a handoff or push; native Tauri E2E is required locally on each affected OS for window,
  WebView, IPC or platform behavior.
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
