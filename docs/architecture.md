# Atlas architecture

## System boundary

Atlas is deliberately split into four execution domains.

```mermaid
flowchart LR
  React[React chrome] -->|semantic commands| App[Atlas app core]
  App --> Viewport[Viewport engine]
  Viewport --> Renderer[wgpu renderer]
  App --> Catalog[SQLite catalogue]
  Catalog --> Worker[Media worker process]
  Worker --> Cache[Content-addressed cache]
  Worker -->|buffer lease descriptors| Renderer
  Viewport -->|semantic events| React
```

## Ownership matrix

| Concern                              | Owner                | Notes                                       |
| ------------------------------------ | -------------------- | ------------------------------------------- |
| Sidebar, toolbar, inspector, dialogs | React                | Accessible DOM, Base UI primitives          |
| Theme and density                    | StyleX               | No renderer concerns                        |
| UI-only state                        | Zustand              | Theme, visible panels, active tool          |
| Tauri calls and decoding             | Effect               | Typed failure channel and schema validation |
| Camera and gestures                  | Rust viewport engine | No per-frame IPC                            |
| Scene, culling and picking           | Rust viewport engine | Renderer-independent semantic model         |
| GPU resources and passes             | wgpu renderer        | Explicit budgets and recovery               |
| Metadata and search                  | catalogue store      | SQLite, WAL and FTS5                        |
| Decode and LOD generation            | media worker         | Separate process                            |
| Rotate and crop                      | geometry core        | Non-destructive and versioned               |

## Frame path

```text
Native input event
→ viewport engine mutates camera/selection
→ scene visibility query
→ GPU instance data update only when required
→ render pass
→ present
→ coalesced semantic event to React when state changed
```

The frame path never waits for React, SQLite or media decoding.

## IPC rule

Allowed:

- open a collection;
- change layout mode;
- enter Focus or Crop;
- apply a rating;
- request an export;
- receive selection and progress updates.

Forbidden:

- camera coordinates every frame;
- raw pixels or base64 previews;
- one command per wheel event;
- scene rectangles computed in JavaScript;
- synchronous disk access from render code.

## Recovery model

- A lost or outdated GPU surface is reconfigured and redrawn.
- A lost device moves the renderer to a degraded state and rebuilds resources.
- A media worker crash invalidates leases, restarts the worker and reissues only visible jobs.
- Cache corruption removes the affected entry; originals remain untouched.
- SQLite migrations are transactional and backed up before destructive changes.

## v2 terms

The GPUI rewrite (ADR 0035) keeps the ownership above, but replaces the React chrome and Tauri IPC with GPUI
views calling the core in process.

- **Viewport layer**: the native surface the engine owns. It is composited by the OS below the transparent GPUI
  window and receives no input: a sibling `CAMetalLayer` on macOS, a non-topmost DirectComposition target on
  Windows, a `wl_subsurface` on Wayland. X11 has none and renders the viewport inside GPUI in SDR.
- **Asynchronous present**: a viewport frame whose geometry is unchanged, presented by the engine without waiting
  for GPUI.
- **Transactional present**: a viewport frame that changes size or position. It is presented together with GPUI's
  frame (a host `CATransaction` on macOS, a subsurface sync commit on Wayland), so chrome and viewport never
  disagree on the boundary.
- **Working space**: linear Rec.2020 (D65), f16, unclamped, with 1.0 = 203 cd/m². Every decoder converts into it,
  and the renderer works in it.
- **Output pass**: the last pass, run per display. It applies the gain map for the current headroom, tone-maps to
  SDR with the BT.2390 EETF when the display has no headroom, and encodes the working space for the surface's
  colour space.
- **Headroom**: the ratio of the display's current peak luminance to SDR reference white, read from wgpu per
  display. It is 1.0 on an SDR display.
