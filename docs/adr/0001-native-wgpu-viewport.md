# ADR 0001 — Native wgpu viewport from V1

- Status: accepted
- Date: 2026-08-07

## Context

The product requires a spatial viewport, explicit GPU memory budgets, high-frequency input, multiple LODs and a 120 Hz target. A provisional renderer would become coupled to camera, picking, cache and compositing behavior.

## Decision

The V1 viewport is implemented directly with Rust and wgpu. Skia is not a migration stage.

## Consequences

- Higher initial setup cost.
- Stable ownership of scene, resources and input.
- No planned renderer rewrite.
- The Viewport Lab is the first product milestone.
