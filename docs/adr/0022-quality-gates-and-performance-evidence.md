# ADR 0022 — Quality gates and performance evidence

## Status

Accepted.

ADR 0023 replaces hosted-CI orchestration with local-only execution. The quality and evidence requirements below are
unchanged.

## Decision

Atlas uses a layered quality system. No single tool is treated as proof that the desktop product works.

1. `rustfmt` is the Rust formatter and is the direct equivalent of the formatting role played by `oxfmt`.
2. Clippy plus compiler warnings form the Rust lint gate and are the direct equivalent of the correctness role played by `oxlint`.
3. `cargo-nextest` is the primary Rust test runner in the local quality profile; doctests remain a separate
   `cargo test --doc` step.
4. Vitest covers TypeScript units and Tauri IPC contracts with mocked APIs.
5. WebdriverIO covers browser-shell E2E in the local quality profile and native Tauri smoke tests independently on
   macOS and Windows.
6. Benchmarks emit versioned JSON with p50, p95, p99 and maximum latency. A number without the commit, profile, sample count and machine identity is not accepted as evidence.
7. Dependency policy is enforced with `cargo-deny`; vulnerability audits and lockfiles are mandatory before beta.
8. Flaky tests are failures. Retries may collect evidence but do not turn a flaky test green in a local run.

## Consequences

- Fast checks run before expensive desktop builds.
- Native smoke and E2E tests use stable `data-testid` selectors and accessibility roles, not generated class names.
- Performance gates have three depths: portable smoke, extended local soak and controlled workstation.
- Portable smoke budgets are deliberately looser than workstation budgets because raw microbenchmarks are noisy.
- Any benchmark regression must include the raw JSON artifact before a threshold is changed.
