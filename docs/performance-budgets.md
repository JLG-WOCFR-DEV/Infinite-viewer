# Performance budgets

## Primary targets

| Metric                    |           Target |          Invalidating threshold |
| ------------------------- | ---------------: | ------------------------------: |
| Frame CPU p50             |           ≤ 5 ms |                          > 6 ms |
| Frame CPU p95             |        ≤ 8.33 ms |                         > 10 ms |
| Frame CPU p99             |          ≤ 12 ms |                      > 16.67 ms |
| Input-to-photon at 120 Hz |          < 16 ms |                         ≥ 24 ms |
| Idle CPU                  | approximately 0% | continuous repaint while static |
| First placeholder         |         < 100 ms |                        > 250 ms |
| Warm 1,000-item grid      |         < 500 ms |                           > 1 s |
| GPU uploads per frame     |         budgeted |           unbounded queue drain |
| Memory after stress       |   stable plateau |                monotonic growth |

## Viewport Lab scenes

- 10,000 synthetic nodes for development.
- 50,000 nodes as the default gate.
- 100,000 nodes as the stress tier.
- 1,000 selected nodes.
- 100 moving nodes.
- 2,000 visible thumbnails at minimum zoom.

## Required stress scenarios

1. Pan continuously for 60 seconds.
2. Alternate minimum and maximum zoom without pausing.
3. Move the window between 1× and 2× DPI displays.
4. Resize continuously for 30 seconds.
5. Simulate a 256 MB GPU texture budget.
6. Simulate missing assets and stale cache entries.
7. Suspend and resume the machine.
8. Recreate the surface after `Lost` or `Outdated`.
9. Run with high system RAM pressure.
10. Run from a deliberately slow external volume.

## Benchmark output

Every automated scenario emits JSON containing:

```json
{
  "scenario": "pan-50k",
  "machine": "identifier",
  "build": "git-sha",
  "frames": 7200,
  "frameCpuMs": { "p50": 4.2, "p95": 7.8, "p99": 10.5 },
  "inputLatencyMs": { "p50": 7.4, "p99": 14.1 },
  "memory": { "ramPeakMb": 810, "gpuBudgetMb": 512 },
  "droppedFrames": 3
}
```

A benchmark result without the git SHA, hardware identifier and scenario configuration is not accepted as evidence.

## Automated profiles

Machine-readable thresholds live in `benchmarks/budgets.json`. Pull requests use the smoke profile; the CI and workstation profiles add duration floors. Raw reports conform to `benchmarks/report.schema.json` and are uploaded as immutable CI artifacts.

A threshold change requires the previous and proposed JSON evidence plus an explanation of whether the change represents noise, hardware migration, measurement correction or an accepted product regression.

## Runtime frame telemetry

The native renderer keeps a fixed 2,048-frame histogram at 50 µs resolution. `viewport_benchmark_snapshot` exposes recent p50, p95, p99 and maximum CPU frame preparation times. This diagnostic window is bounded and performs no per-frame allocation; controlled-hardware benchmark workflows remain the release gate.
