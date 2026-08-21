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

The physical Windows display-move proof is opt-in because it fails closed unless two active monitors are present:

```powershell
npm run verify:local -- --profile native --with-windows-display-move
```

It moves the real Tauri top-level window to a second monitor and restores its original bounds. The gate records both
effective DPI values and requires the Vulkan overlay extent, three textures and three visible items to survive both
transitions. Equal DPI values prove physical monitor migration only; they do not close the mixed-DPI gate.

The isolated Windows process benchmark requires a clean release E2E binary and explicit machine/output identities:

```powershell
$env:INFINITE_VIEWER_E2E_BINARY = 'target/release/infinite-viewer.exe'
$env:INFINITE_VIEWER_BENCH_MACHINE = 'controlled-machine-id'
$env:INFINITE_VIEWER_PROCESS_BENCH_OUTPUT = 'artifacts/benchmarks/native-process-windows.json'
npm run test:e2e:process-benchmark
```

It measures a fresh process start to WebDriver-visible chrome, Grid/Canvas action-to-visible latency, the complete native process tree at idle and the release executable size. `bundleActive: false` remains explicit until B13 authorizes packaging.
