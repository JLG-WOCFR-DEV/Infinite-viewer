## Scope

<!-- Describe the user-visible and architectural change. -->

## Evidence

- [ ] `npm run quality:fast`
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] unit/integration tests
- [ ] E2E or smoke evidence when UI/native behavior changes
- [ ] benchmark JSON when viewport, cache, scanner, IPC, or rendering code changes

## Performance

<!-- Include p50, p95, p99, maximum, sample count, machine identity and baseline comparison. -->

## Risk and recovery

<!-- Describe migrations, filesystem mutations, worker crashes, rollback and platform-specific risk. -->

## Visual and accessibility review

- [ ] keyboard path
- [ ] focus visibility
- [ ] screen-reader/virtual accessibility impact
- [ ] dark/light themes
- [ ] macOS and Windows conventions
