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
