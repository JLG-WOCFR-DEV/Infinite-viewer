# Atlas Browse 0.3 — live camera input and virtual Grid windows

## Status

Browse 0.3 removes two limits from the previous source milestone:

1. the Rust camera now receives live pointer, wheel and pinch gestures from the desktop WebView;
2. Grid no longer requires the complete catalogue page to remain resident in React or in the native scene.

This remains a source milestone. The repository has not been compiled in the current environment because Cargo,
rustc and the frontend dependency tree are unavailable here.

## Interaction path

```text
pointer / wheel / WebKit gesture
  → logical viewport coordinates
  → requestAnimationFrame coalescing
  → one serialized Tauri input batch
  → Rust ViewportController
  → camera pan / cursor-anchored zoom
  → wgpu redraw
  → Rust-owned 120 Hz inertia ticks after pointer release
```

Pointer moves, pan deltas, zoom deltas and animation ticks are coalesced without crossing pointer-down/up
boundaries. Only one Tauri input request is allowed in flight; newer events remain queued for the next batch. A drag
suppresses the click that would otherwise trigger asset picking.

The camera operates in logical pixels. The wgpu shader applies `dpi_scale` when converting world coordinates to
the physical render target, so moving between 1× and 2× displays does not change the visible world scale.

## Input boundary

The current implementation deliberately separates two concerns:

- Rust owns camera state, velocity, friction, inertia, picking and rendering.
- The WebView currently supplies pointer, wheel and macOS WebKit gesture events.

This is not yet a direct `NSEvent` or Windows `WM_POINTER` integration. Target-machine testing must determine whether
the WebView event fidelity is sufficient. Raw platform shims remain an escalation path rather than a claim of the
current milestone.

## Camera-driven catalogue window

Grid uses a catalogue-global `layoutIndex` for every asset. The native viewport derives a requested page window
from:

- the camera world bounds;
- a 1.75× overscan region;
- the fixed Grid row and column policy;
- a 512-asset catalogue page size;
- a maximum of two resident pages.

The resulting active window contains between 1 and 1,024 catalogue assets and remains aligned to 512-asset page
boundaries except for the final partial page. React polls this semantic page request every 250 ms; it never receives
camera coordinates.

```text
Rust camera
  → world bounds
  → Grid rows
  → global asset indices
  → aligned offset + bounded limit
  → SQLite Browse page
  → semantic scene replacement
```

Only the most recent asynchronous page result is accepted. A generation counter rejects stale responses when the
camera crosses multiple page ranges before disk I/O completes. Duplicate requests for the same offset, limit and
total are suppressed.

## Selection across page changes

The new page replaces non-selected assets from the previous page. Selected assets that fall outside the current
window remain in the semantic scene so the inspector and selection model do not lose their identity. Their global
layout positions remain stable through `layoutIndex`.

Off-window retained selections do not count as GPU residents. They may render as placeholders until they return to
the active page; this prevents a large selection from consuming the entire atlas.

## Atlas residency

The initial atlas remains an eight-layer 2048 × 2048 sRGB texture array. Browse 0.3 adds explicit residency
reclamation:

- allocations belonging to assets leaving the active page are removed;
- their slots are returned to a best-fit free-slot list;
- pending uploads for evicted assets are discarded;
- a changed preview size releases the old slot before allocating a replacement;
- late previews for non-resident assets are ignored by the renderer;
- selected but off-window assets remain semantic nodes without pinning atlas memory.

The 1,024-asset page budget is chosen to stay below the worst-case square-thumbnail capacity of the initial atlas.
This is a safety bound, not a measured target-machine performance result.

## Validation available here

```bash
npm run validate:local
```

Browse 0.3 adds validation for:

- input-event coalescing and pointer boundary preservation;
- the serialized input bridge and Rust inertia loop contract;
- logical-pixel camera coordinates and explicit shader DPI conversion;
- camera-driven page alignment and final-page clamping;
- a maximum two-page / 1,024-asset residency window;
- stale page generation rejection and duplicate request suppression;
- global layout indices from SQLite pagination through the renderer;
- selected-asset retention across page replacement;
- atlas deallocation and released-slot reuse source contracts.

The Rust validation remains lexical. Cargo compilation, Clippy, formatting and GPU execution are still mandatory on
a development machine.

## Known limits

- Canvas currently uses the loaded Grid window rather than a virtual spatial board store.
- Keyboard range navigation and `Cmd/Ctrl+A` operate on the loaded window plus retained selections.
- Focus mode and 640/1280/2560 LODs are absent.
- Crop manipulation still uses ratio presets rather than direct handles.
- Disk-cache size eviction and orphan-blob reconciliation are absent.
- Raw macOS and Windows trackpad hooks are not implemented.
- No target-machine frame-time, latency, energy or memory claim has been made.

## Next slice

1. Focus mode with a 640 px priority job and progressive replacement.
2. Transactional interactive crop with Apply/Cancel and direct handles.
3. Batch classification and quarter-turn commands over ordered selection.
4. Disk-cache byte budget and orphan reconciliation.
5. Worker crash/restart integration test.
6. Virtual accessibility nodes for the visible Grid window.
