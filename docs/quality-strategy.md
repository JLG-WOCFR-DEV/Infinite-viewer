# Infinite Viewer quality strategy

## Tool mapping

| Frontend role     | Rust role                                         | Gate                                        |
| ----------------- | ------------------------------------------------- | ------------------------------------------- |
| `oxfmt`           | `rustfmt` / `cargo fmt`                           | no formatting diff                          |
| `oxlint`          | rustc warnings + Clippy                           | zero warnings with all targets and features |
| Vitest            | unit/integration tests + Nextest                  | no failed or flaky tests                    |
| React Doctor      | API/architecture review + Clippy pedantic/nursery | advisory locally, reviewed before release   |
| Browser E2E       | WebdriverIO browser mode                          | shell and accessibility flows               |
| Desktop E2E       | WebdriverIO Tauri service                         | real WKWebView/WebView2 smoke               |
| Frontend coverage | `cargo-llvm-cov`                                  | report first; thresholds after baseline     |
| npm audit         | `cargo-deny` + RustSec audit                      | no known critical vulnerability             |

## Test pyramid

### L0 — static and deterministic

- Oxfmt, Oxlint and TypeScript type checking.
- `cargo fmt`, `cargo check` and Clippy.
- Workspace manifest, SQLite migration, protocol and shader contract validators.
- Dependency source, license and advisory checks.

### L1 — unit tests

- Pure geometry, selection, culling, cache, scheduler, delivery and catalogue tests.
- No wall-clock sleeps unless the test explicitly validates a timeout.
- No network or user directory access.

### L2 — integration and smoke

- SQLite migrations from every published schema.
- Worker process start, heartbeat, crash and restart.
- Local delivery publication and recovery matrix.
- Viewport input replay, surface recreation and cache invalidation.
- Tauri mock-runtime tests for IPC argument contracts.

### L3 — browser E2E

Runs against the Vite application in a real browser with Tauri calls mocked or with browser fallbacks. It verifies:

- the Quiet Gallery shell appears;
- layout switching works;
- command palette keyboard navigation works;
- side panels and theme controls work;
- accessibility roles and stable selectors are present;
- no unexpected frontend console error is emitted.

### L4 — native desktop E2E

Runs the compiled application with the WebdriverIO Tauri service on macOS and Windows. It verifies:

- process and main window startup;
- WKWebView/WebView2 content readiness;
- native invoke path and worker status;
- command palette and layout controls;
- graceful shutdown without a crash report.

### L5 — performance and soak

- Pull requests: benchmark contract and short smoke profile.
- Main branch: CI profile and stored JSON.
- Scheduled controlled machine: workstation profile, 60-second pan/zoom soak, RAM/VRAM plateau and input-to-frame measurements.

## Percentile policy

Atlas reports p50, p95, p99 and maximum. All measured observations feed a fixed-size, one-microsecond histogram; the report records the total count, quantile resolution, range and overflow count. p95 is the principal interactive performance gate; p99 and maximum diagnose tails.

A benchmark is invalid when:

- the sample count is below the profile minimum;
- the build is not optimized;
- the git SHA is missing;
- the machine identity is missing;
- the scenario configuration is absent;
- the process performed a first-time dependency build during measurement.

## Flaky test policy

Nextest may retry once in CI to identify nondeterminism, but `flaky-result = "fail"` keeps the run red. A known flaky test must be quarantined with an owner, issue, expiry date and narrow filter; blanket retries are prohibited.

## Required local commands

```bash
npm run quality:fast
npm run quality:rust
npm run test:e2e:browser
npm run bench:smoke
```

Before a milestone:

```bash
npm run quality:ci
npm run test:e2e:desktop
npm run bench:ci
```

## Additional evidence

- `docs/testing-matrix.md` defines platform and layer ownership.
- `docs/e2e-strategy.md` separates browser proof from native proof.
- `docs/benchmark-methodology.md` defines p95/p99 semantics and bounded soak sampling.

## TOML and workspace manifests

Taplo formats and validates Cargo, Nextest, rust-toolchain and repository TOML files. It complements `rustfmt`: `rustfmt` formats Rust source, while Taplo covers the configuration that controls the Rust build.

## Dependency policy

`cargo-deny` évalue le graphe des cibles distribuées : macOS Apple Silicon/Intel et Windows x64/ARM64. Les dépendances
GTK ajoutées au lockfile par Tauri pour Linux ne font pas partie de ce graphe. Les dépendances par chemin entre crates
privées sont autorisées, tandis que les versions wildcard provenant d’un registre restent interdites.

`cargo audit` analyse tout le lockfile et échoue sur les vulnérabilités. Ses avis informatifs restent visibles sans
mettre la CI en échec ; `cargo-deny` continue en parallèle de refuser les avis `unsound` et les versions yanked sur les
plateformes supportées. La chaîne transitive `tauri-utils` → `urlpattern` → `unic-*`, actuellement non maintenue, doit
être réévaluée lors de chaque mise à jour Tauri.
