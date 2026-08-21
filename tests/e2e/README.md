# Infinite Viewer E2E

Two layers are intentionally separated:

- `test:browser`: fast Chrome tests against Vite; no Rust binary is required.
- `test:desktop`: WebDriver tests against a Tauri binary built with Cargo feature `e2e`.

Native setup:

```bash
cargo build -p infinite-viewer-desktop --features e2e
INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer npm run test:e2e:desktop
```

On Windows use `target/debug/infinite-viewer.exe`. The transitional `atlas-desktop(.exe)` binary remains available when Cargo builds all binary targets. The `e2e` feature includes the embedded WebDriver server; production builds do not. Test selectors are stable product contracts and must not encode CSS structure.
