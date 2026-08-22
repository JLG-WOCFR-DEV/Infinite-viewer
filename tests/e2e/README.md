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

The Windows WPR Power gate requires an elevated shell, a clean commit and the release E2E binary:

```powershell
$env:INFINITE_VIEWER_BENCH_MACHINE = 'controlled-machine-id'
npm run test:e2e:wpr-power
```

The default recorder is `%SystemRoot%\System32\wpr.exe`. To discriminate an OS-recorder compatibility failure from
a host ETW restriction, select another installed recorder explicitly and retain its sanitized version in the report:

```powershell
$env:INFINITE_VIEWER_WPR_PATH = 'C:\Program Files (x86)\Windows Kits\10\Windows Performance Toolkit\wpr.exe'
npm run test:e2e:wpr-power
```

The runner records through `scripts/infinite-viewer-energy.wprp`, a bounded profile containing only the Windows Energy
Estimation Engine and Power Meter Polling providers required by the gate. The dedicated
`InfiniteViewerEnergyGate` WPR instance coexists with Windows-owned DiagTrack WPR sessions; every lifecycle command
uses that exact instance and never cancels another recording. The runner exports the ETL with the inbox `tracerpt.exe`
CSV path; this avoids the observed indefinite `wpaexporter.exe` Generic Events export. WPR file-mode staging and the
final `wpr -stop` ETL use separate directories so the collector filename cannot collide with the materialized trace.
Before starting, the runner queries only its exact `Infinite Viewer Energy Collector` ETW session and stops it if a
previous failed WPR stop left it orphaned; the same targeted cleanup runs after a stop failure and never touches other
Windows collectors. The runner deletes the raw ETL before parsing and removes the bounded CSV afterward. The retained
schema-v2 JSON contains only aggregate diagnostics. A red workstation workload remains red, but the runner still
exports and parses its stopped trace first, retaining an ineligible fail-closed energy report for diagnosis.
Package-meter deltas use the documented picowatt-hour `AbsoluteEnergy` unit and 100 ns `AbsoluteTime`; only RAPL
`_PKG` channels are summed, so PP0/PP1/DRAM are not double-counted. E3 event 37 exposes application names but no exact
target PID on the tested Windows profile. Name matches are therefore diagnostic candidates only, process attribution
remains unavailable and the fail-closed gate deliberately stays open even when idle/active system energy is measured.
