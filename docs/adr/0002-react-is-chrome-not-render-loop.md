# ADR 0002 — React owns the chrome, not the render loop

- Status: accepted
- Date: 2026-08-07

## Decision

React owns the sidebar, toolbar, inspector, dialogs, menus, onboarding and progress surfaces. Rust owns camera, gestures, scene, culling, picking, animations and drawing.

React and Rust communicate through semantic commands and coalesced events. Per-frame IPC is prohibited.

## Consequences

- The UI remains fast to iterate and accessible.
- Native input remains low-latency.
- Overlays that must track the scene at frame frequency are drawn by wgpu.
- DOM popovers are reserved for low-frequency semantic anchors.
