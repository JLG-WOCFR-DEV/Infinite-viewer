# Contributing to Infinite Viewer

Infinite Viewer is performance-sensitive desktop software. Changes are accepted only when they preserve the
boundaries in the architecture decision records.

## Toolchain roles

| Frontend                  | Rust                    | Purpose                                   |
| ------------------------- | ----------------------- | ----------------------------------------- |
| `oxfmt`                   | `rustfmt`               | deterministic formatting                  |
| `oxlint`                  | rustc warnings + Clippy | correctness and maintainability linting   |
| Vitest                    | unit tests + Nextest    | fast deterministic behavior               |
| WebdriverIO browser mode  | browser E2E             | React shell and accessibility flows       |
| WebdriverIO Tauri service | native E2E              | real WKWebView/WebView2 and process smoke |
| dependency audit          | `cargo-deny` + RustSec  | advisories, licenses, bans and sources    |

## Local checks

After lockfiles have been generated on a connected development machine:

```bash
npm ci
npm run verify:local -- --profile fast
```

Use `quality`, `native`, `performance` or `full` instead of `fast` when the change reaches those surfaces. Hosted
GitHub Actions and Dependabot are intentionally disabled; a push never replaces a local proof.

Plain `cargo check`, `cargo clippy`, `cargo test` and `cargo nextest run` build the workspace `default-members`
only: the V1 closure around the desktop shell, the media worker and the benchmark harness. Capture, delivery,
provider, secret-store and lab crates are checked by `npm run cargo:check:deferred` and by the `quality` and
`full` profiles; pass `--workspace` or `-p <crate>` when a change reaches them.

For viewport, cache, scheduler or rendering changes:

```bash
npm run bench:smoke
```

For UI flows:

```bash
npm run test:e2e:browser
cargo build -p infinite-viewer-desktop --features e2e
INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer npm run test:e2e:desktop
```

Use `target/debug/infinite-viewer.exe` on Windows.

## Pull requests

A pull request must include:

- the user-visible or technical problem;
- the selected approach and rejected alternatives;
- a regression test at the lowest useful layer;
- native E2E or smoke evidence when window, IPC, worker or OS behavior changes;
- performance evidence for viewport, cache, decode, scanner, IPC or rendering changes;
- screenshots only when the chrome changes;
- migration and rollback notes for catalogue or filesystem changes;
- an ADR when a durable architecture boundary changes.

## Performance evidence

Do not optimize from average FPS alone. Reports must include p50, p95, p99, maximum, sample count, measured duration,
commit, profile and hardware identity. p95 is the principal interactive gate; p99 and maximum expose tail stalls. The
portable local smoke profile is a compatibility gate, not a stable hardware baseline.

## Flaky tests

Nextest may retry once to identify nondeterminism, but `flaky-result = "fail"` keeps the job red. Quarantine requires an owner, linked issue, expiry date and narrow test filter.

## Source boundaries

- React owns the chrome and low-frequency product state.
- Rust owns camera, scene, input, picking, LOD, GPU resources, and the frame loop.
- The media worker owns decoding and derivative generation, but never the GPU.
- Geometry transformations have one canonical implementation.
