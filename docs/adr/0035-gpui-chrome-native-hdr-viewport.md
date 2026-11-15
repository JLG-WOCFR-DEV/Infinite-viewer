# ADR 0035 — GPUI chrome over a native HDR viewport layer (v2)

- Status: accepted (2026-10-25, decision D1), M7 still to verify
- Date: 2026-10-24
- Supersedes for v2: ADR 0002. Amends for v2: ADR 0001. Both stay in force for the frozen V1 (`apps/desktop`).
- Plan: [phase 1 foundations](../plans/2026-10-24-phase-1-fondations.md)

## Context

V1 renders every image as 8-bit sRGB: each decoder ends in `to_rgba8()`, the atlas is `Rgba8UnormSrgb` and the
surface is the first sRGB format offered. Wide-gamut and HDR sources (Display P3, Rec.2020, PQ, HLG, ISO 21496-1
gain maps) lose information before they reach the screen. V1 also runs the chrome in a WebView over a native wgpu
viewport. That costs 200 Tauri commands, a contracts package, an E2E bridge, and an IPC hop for each input batch.

On 2026-10-24 the user froze new V1 Tauri lots and chose a rewrite with three goals: more than 8 bits (Rec.2020 and
HDR), GPUI for the chrome, and macOS, Windows and Linux support. Three phase 0 spikes tested the blocking
questions. None of their branches is merged.

| Spike                           | Branch and commit                            | Verdict                                                                       |
| ------------------------------- | -------------------------------------------- | ----------------------------------------------------------------------------- |
| HDR surface under a GPUI window | `claude/spike-hdr-surface-80b845` `5954b84`  | GO on macOS without a GPUI fork; Windows and Wayland compile but have not run |
| GPUI chrome capabilities        | `claude/spike-gpui-chrome-2c2096` `a8b747c`  | Conditional GO: AccessKit present, component-level gaps                       |
| HDR fidelity, file to pixels    | `claude/spike-hdr-fidelity-4f74ad` `0ab170a` | GO for the colour pipeline; codec robustness is the blocker                   |

Upstream GPUI renders every window into 8-bit targets: Metal `BGRA8Unorm`, DX11 `B8G8R8A8_UNORM`, wgpu
`Bgra8Unorm`. It has no HDR path. wgpu 30 exposes `SurfaceColorSpace` (extended sRGB linear, Display P3, BT.2100
PQ and HLG) and `DisplayHdrInfo::tone_map_headroom`.

## Decision

### Process and ownership

v2 is a single Rust application process, `apps/viewer-gpui`. Core crates are called directly: there is no IPC and
no contracts schema. Decoding stays in a separate worker process (ADR 0003). Camera, gestures, scene, culling,
picking, LOD selection and animation stay in `viewport-engine`. GPUI views send semantic commands and receive
coalesced semantic state, as React does in V1. Input events go from GPUI to the engine without a serialization
step.

### Chrome

- GPUI draws the chrome in SDR on a transparent window background.
- The dependency set is pinned exactly: `gpui-kit =0.9.1`, `gpui-pre =0.3.12` and zed
  `d2a4fb6ded7c470be25d1541281da3882495b65b` (since 2026-11-15; `gpui-kit =0.8.0`, `gpui-pre =0.3.9` and zed
  `93d745668805029476e6d7fbb19652116fed51de` before). `Cargo.lock` is committed.
- All chrome code goes through the in-house `ui-kit` crate. It is the only crate that names `gpui_component`
  types. It enforces three rules:
  - Quiet Gallery tokens;
  - an accessible name on every control;
  - text emitted as accessibility nodes.
- Accessibility uses GPUI's built-in AccessKit adapters (zed#56065): NSAccessibility, UIA and AT-SPI.
- Popovers that cover the viewport are `WindowKind::PopUp` windows. `AnchoredPopup` is not implemented on macOS
  at the pinned revision.
- Menus use `cx.set_menus` on macOS and the in-window `AppMenuBar` on Windows and Linux.

### Viewport layer

The viewport is a native layer owned by the engine and composited by the OS below the GPUI content. It has no
input, so all events reach GPUI. The `viewport-surface` crate owns this layer and depends only on
`raw-window-handle` and `wgpu =30.0.1`, the version GPUI uses on Linux.

| Platform | Layer                                                                      | Present synchronisation                                        |
| -------- | -------------------------------------------------------------------------- | -------------------------------------------------------------- |
| macOS    | Sibling `NSView` and `CAMetalLayer` below GPUI's view, EDR on              | Host `CATransaction` during live resize                        |
| Windows  | Non-topmost DirectComposition target on GPUI's HWND, fp16 scRGB swap chain | Independent commit; a shared DComp device is the planned patch |
| Wayland  | `wl_subsurface` placed below the parent, empty input region, `wp_viewport` | Sync mode while geometry changes, desync otherwise             |
| X11      | None                                                                       | The viewport renders inside GPUI in SDR                        |

The layer has two present modes:

- **Asynchronous** presents carry content changes (camera, animation) and run off GPUI's frame loop.
- **Transactional** presents carry geometry changes and are driven from GPUI's paint of the viewport element.

Surface format negotiation tries `Rgba16Float` with `ExtendedSrgbLinear`, then `ExtendedDisplayP3`, then
`ExtendedSrgb`, then `Bt2100Pq`. Next it tries `Rgb10a2Unorm` with PQ, and finally SDR. The display headroom
comes from wgpu and is re-read when the window changes display.

### Colour pipeline

- Decoders produce `DecodedImage`: straight-alpha RGBA f16, linear Rec.2020 (D65), unclamped, with 1.0 = 203 cd/m²
  (BT.2408 reference white, and the convention of ImageIO's HDR decode).
- What the file declared (CICP, ICC, bit depth, content peak) is recorded separately in `SourceEncoding`. It feeds
  the cache key and the UI; the renderer never reads it.
- An ISO 21496-1 gain map stays a separate texture. The output pass applies it for the current display headroom,
  never at decode, so cache entries do not depend on a display.
- One output pass per display encodes the working space for that display's surface. Tone mapping to SDR uses the
  BT.2390 EETF on luminance.
- Thumbnails use BC7 (SDR) or BC6H (HDR). Detail levels use 512 px f16 tiles, stored with zstd.

## Consequences

- One process for chrome and core, without the WebView's helper processes. In the spike, first frame took 174 ms
  (p50) and the chrome idled at 41.6 MiB.
- The React and TypeScript chrome, `packages/contracts`, `e2e-bridge.ts`, the Tauri commands, StyleX, Base UI,
  Zustand, Effect and the browser E2E suite are not carried into v2. V1 keeps them while it stays the functional
  reference.
- The macOS layer needs no GPUI fork. Visual composition and on-screen EDR through a non-opaque window are
  unverified (manual checks M1–M7). If M7 fails, this decision is reopened.
- During a layout-only change on macOS, the layer was one compositor frame out of step: 0 of 98 frames were
  atomic in the spike, because GPUI presents display-link frames outside the Core Animation transaction. Decision
  D5 (2026-10-26) keeps a one-function patch of `gpui-pre-apple` (`third_party/gpui-pre-apple`, `PATCH.md`): the
  renderer also presents in the transaction when its layer asks, and the viewport asks on geometry changes. Layout
  changes and window resizes are then 100 % atomic in the autotest; M3 confirms it on screen.
- Windows has no shared commit between GPUI and the layer. If W2 shows a seam, a GPUI patch exposes its DComp
  device.
- Linux HDR depends on the compositor (`wp_color_management_v1`) and the driver. X11 is SDR only.
- GPUI breaks its API weekly. Upgrades are scheduled at most once a month, one gpui-kit minor at a time. Each
  upgrade is gated by the headless UI tests, the AX tree snapshot, the surface autotest and a short VoiceOver pass,
  and reapplies the D5 patch (or drops it once GPUI offers transactional presents).
- GPUI may ask for a newer Rust than the workspace pins. `gpui-pre-macos` 0.3.12 needs Rust 1.98 for three calls,
  and the toolchain (1.96.0) is shared with the frozen V1: a second local patch (`third_party/gpui-pre-macos`,
  `PATCH.md`) rewrites those calls and goes away when the toolchain moves (decision D23, 2026-11-15: keep the
  patch rather than move the toolchain under the frozen V1).
  `gpui-pre` has a single publisher; the fallback is a git dependency on the same zed revision.
- Every codec wrapper must change its output stage: `to_rgba8()` disappears, and each wrapper gets a test with a
  fixture deeper than 8 bits. `avif-rust` 0.0.6 and `jxl-oxide` 0.12 fail on valid 24 MP files. That is a V1
  defect too, fixed during the freeze.
- Decided on 2026-10-30 (D10, D11): v2 decodes AV1 with libdav1d, a C library that ships inside the app (static or
  as a signed dylib), with `avif-rust`'s container parser and ImageIO as the macOS fallback. `jxl-oxide` moves to
  0.12.6 with its `rayon` pool. The measurements are in `docs/plans/2026-10-28-d10-d11-mesures.md`.
- f16 doubles decoded and GPU memory. Only visible detail tiles are f16; thumbnails stay block-compressed.
- The catalogue schema is unchanged, so V1 catalogues open in v2.

## Open check after acceptance

The user accepted this ADR and the v2 section of `AGENTS.md` on 2026-10-25 (decision D1). These checks are still
open:

- **M7** must pass on an HDR or XDR display before lot P1.4 ends. If it fails, this ADR is reopened.
- M1–M3 must pass, or each visible seam must have a decided patch.

## Evidence required before phase 1 exits

- The `viewport-surface` autotest report on macOS shows:
  - 100 % atomic frames on window resize;
  - zero input events received by the layer;
  - the layout-only atomic rate, measured and published.
- `apps/viewer-gpui` launches on macOS, Windows 11 and Wayland and shows the chrome over the layer. X11 shows the
  SDR fallback.
- Headless GPUI UI tests and the versioned AX tree snapshot pass.
- Startup, memory and binary-size benchmark JSON with p50, p95, p99, maximum, sample count, duration, git SHA and
  machine identity.
