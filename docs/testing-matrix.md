# Testing matrix

## Required layers

| Layer                        | Runner                             | Trigger                     | Evidence                        |
| ---------------------------- | ---------------------------------- | --------------------------- | ------------------------------- |
| Repository contracts         | Node/Python validators             | every PR                    | console + optional artifact     |
| TOML manifests/configuration | Taplo format + schema lint         | every PR                    | zero failure                    |
| Frontend format/lint/types   | oxfmt, oxlint, TypeScript          | every PR                    | zero warning/failure            |
| Rust format/check/lint       | rustfmt, rustc, Clippy             | every PR                    | zero warning/failure            |
| Frontend units               | Vitest                             | every PR                    | test report + coverage baseline |
| Rust units/integration       | Nextest                            | every PR                    | JUnit XML                       |
| Browser E2E                  | WebdriverIO + Chrome               | every PR                    | JUnit + screenshots on failure  |
| Native desktop E2E           | embedded Tauri WebDriver           | desktop-impacting PRs, main | platform JUnit + logs           |
| Dependency policy            | cargo-deny, RustSec                | every PR/main               | advisories/licenses/sources     |
| Benchmark smoke              | optimized atlas-bench              | viewport-impacting PRs      | versioned JSON                  |
| Soak                         | core labs + CI/workstation profile | scheduled                   | JSON + memory/latency traces    |

## Platform matrix

| Behavior                     |               Linux CI |    macOS Apple Silicon |                  Windows x64 | Windows ARM64 |
| ---------------------------- | ---------------------: | ---------------------: | ---------------------------: | ------------: |
| Pure Rust core               |               required |               required |                     required |       planned |
| Browser shell                |               required |               optional |                     optional |      optional |
| Native process/WebView smoke |              secondary |               required |                     required |       planned |
| Trackpad gestures            |     not representative | required real hardware |  required Precision Touchpad |       planned |
| Display P3/HDR               |            corpus only |  required real display | required HDR-capable machine |       planned |
| Mixed DPI                    | virtual where possible |               required |                     required |       planned |
| Signed packaging             |                     no |          notarized DMG |             signed installer |       planned |

## Regression placement

Use the lowest layer that proves the bug:

1. pure function or state machine;
2. crate integration test;
3. SQLite migration or worker-process smoke;
4. browser E2E;
5. native desktop E2E;
6. controlled-machine performance test.

Do not write a slow E2E test for a rule that can be proven by a deterministic unit test. Do not replace a native smoke test with a DOM-only test when the defect is in WebView, IPC, windowing or GPU surface integration.

## Failure artifacts

A failing native or browser E2E run stores:

- JUnit XML;
- screenshot at failure;
- frontend console tail;
- backend log tail when the WDIO plugin is enabled;
- OS and WebView versions;
- commit SHA.

Artifacts must be scrubbed of access tokens, absolute personal paths, source media and OCR text.
