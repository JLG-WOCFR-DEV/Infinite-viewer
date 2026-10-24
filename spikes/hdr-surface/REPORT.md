# Phase 0 · Spike 1: native wgpu 30 HDR surface under a GPUI window

Date: 2026-10-24 · Branch `claude/spike-hdr-surface-80b845` · Measured at `b1d1f77`

## Verdict

**GO for the layering approach on macOS**, conditional on four visual checks this machine could not do (no HDR
display, no screen-recording permission). Everything that could be measured in-process passed, and it needed **no
GPUI fork**.

**Windows: provisional GO** (DirectComposition non-topmost target). The code compiles but has not run. **Linux /
Wayland: provisional GO** (`wl_subsurface` below the parent). The code compiles but has not run. **X11: SDR
fallback.**

The fallback (a GPUI fork with an external-texture primitive) is not needed. It is a bigger job than the brief
assumed: about 5–7 engineer-weeks plus ongoing rebase cost. See "Fallback cost".

| # | Question | macOS | Windows | Linux |
|---|----------|-------|---------|-------|
| 1 | Layer under GPUI, transparent over it, no flicker | **GO** (structure + presents measured; visual check pending) | untested, designed | untested, designed |
| 2 | Viewport stays in sync during resize | **GO** for window resize (236/236 frames atomic); **risk** for layout-only changes (0/98 atomic) | risk: no shared commit | GO by design (sync subsurface) |
| 3 | All input to GPUI, none to the layer | **GO** (400/400 hit tests, 0 events to the layer) | GO by construction (no HWND) | GO by construction (empty input region) |
| 4 | GPUI popup over the viewport | **GO** with `WindowKind::PopUp`; `AnchoredPopup` unsupported on macOS | untested | untested |
| 5 | DPI / display moves / headroom update | **untested**: single SDR display | untested | untested |
| 6 | HDR actually displayed | **GO by readback** (values up to 16.0, out-of-gamut negatives in the drawable); on-screen brightness untested (SDR panel, headroom 1.0) | untested | untested |

## What was built

`spikes/hdr-surface/` is a standalone Cargo project with an empty `[workspace]` table. It does not touch the root
`Cargo.toml` or `Cargo.lock`.

- **GPUI source**: `gpui-pre = "=0.3.9"` and `gpui-pre-platform = "=0.3.9"` from crates.io. This is the snapshot of
  **zed-industries/zed@93d745668805029476e6d7fbb19652116fed51de** (2026-10-10).
  - Why not a git dependency: spike 2 (gpui-chrome) uses this snapshot, so the two spikes compose. It is also
    immutable, and it avoids a multi-GB zed clone on a nearly full home disk.
  - I diffed the two files this spike depends on against the upstream rev:
    `crates/gpui_macos/src/window.rs` and `crates/gpui_apple/src/metal_renderer.rs`. Both are **byte-identical**
    (0 diff lines).
- **wgpu**: `=30.0.1` (Metal on macOS; DX12 on Windows; Vulkan on Linux). GPUI's own Linux renderer uses the same
  wgpu 30.0.1.
- **App** (`src/main.rs`): a GPUI window with a fake chrome:
  - a toolbar, a sidebar and a status bar;
  - a viewport `div` with no background, holding a `canvas` whose paint callback drives the HDR layer;
  - GPUI text labels drawn over the HDR content, a "UI white" swatch, and a popup window.
- **Pattern** (`src/pattern.wgsl`): computed in linear extended BT.709 (1.0 = reference white), encoded per colour
  space. It contains:
  - a luminance ramp 0 → max(4, 1.25 × headroom), with ticks at 1.0 and at the headroom;
  - stepped patches 0.5 … 16;
  - Display-P3 primaries and Rec.2020 primaries, each split "wide | clipped to sRGB";
  - a banding ramp 0..0.08, with the top half quantised to 8-bit sRGB and the bottom half left in f16;
  - a sweeping flicker probe, a frame-parity square, and a 2 px magenta edge to make resize mismatch visible.
- **Colour-space negotiation** (`src/hdr/mod.rs`): uses `Rgba16Float` with the first HDR space found in
  `format_capabilities`, in this order: ExtendedSrgbLinear → ExtendedDisplayP3 → ExtendedSrgb → Bt2100Pq. If none
  is offered it tries `Rgb10a2Unorm` + PQ, then falls back to SDR. The headroom comes from
  `Surface::display_hdr_info().tone_map_headroom()`.
- **Platform layers**: `src/hdr/macos.rs`, `src/hdr/windows.rs`, `src/hdr/linux.rs`. Each is behind `cfg`, with the
  same small API.

### macOS: what it took

1. Open the GPUI window with `WindowBackgroundAppearance::Transparent`. This makes the window non-opaque and GPUI's
   `CAMetalLayer` non-opaque, and GPUI's Metal renderer then clears to `(0,0,0,0)`. The empty viewport `div` leaves
   a hole.
2. Take GPUI's `NSView` from `raw-window-handle`; its superview is the window's `contentView`. Insert our own
   layer-hosting `NSView` subclass with
   `addSubview:positioned:NSWindowBelow relativeTo:gpuiView`. Recorded subview order, back to front:
   `["HdrSpikePassiveView (HDR layer)", "GPUIView (GPUI)"]`.
3. Our view overrides `hitTest:` to return nil and refuses first responder. Every event selector bumps a counter
   that must stay at 0.
4. The view hosts a `CAMetalLayer` (opaque, `presentsWithTransaction = YES`) handed to
   `wgpu::SurfaceTargetUnsafe::CoreAnimationLayer`. wgpu then sets the pixel format to `RGBA16Float` (MTL format
   115), the colour space to `kCGColorSpaceExtendedLinearSRGB` and `wantsExtendedDynamicRangeContent = YES`. All
   three were read back from the layer.
5. On every GPUI paint of the viewport, on the main thread:
   - set our view frame (inside a nested `CATransaction` with actions disabled) and the layer's `contentsScale`;
   - reconfigure the surface if the device-pixel size changed;
   - render and present.

   Two facts make this synchronise:
   - wgpu-hal reads `layer.presentsWithTransaction` at acquire time, so the present is committed with the current
     CA transaction.
   - GPUI presents inside that same transaction whenever it renders from `displayLayer:`. That is its live-resize
     and `setFrame:display:` path (`gpui_macos/src/window.rs`, `display_layer`).

## Evidence (macOS)

All measurements:

- release build, M4 (Mac16,10), macOS 27.0.1 (26A434);
- one BenQ external display, 2560×1440, backing scale 1.0, EDR current = potential = 1.0;
- 3 runs, raw files in `artifacts/phase0/hdr-surface-2026-10-24/autotest-run{1,2,3}.json`. Each `-frames.json`
  holds the per-frame records. Each file includes the git SHA, machine identity, p50/p95/p99/max, sample counts and
  durations.

### Q1 Layering and flicker

- **Structure**: GPUI layer non-opaque (BGRA8, format 80); window non-opaque; HDR layer below GPUI's view in the
  same `contentView`.
- **Flicker probe**:

  | Mode | Frames presented | Failed acquisitions | Present interval p50 / p95 / p99 / max | Main-thread cost p50 / p99 |
  |------|------------------|---------------------|----------------------------------------|----------------------------|
  | GPUI-driven animation (every GPUI frame) | 99–103 | 0 | 33.3 / 50.1 / 50.4 / 52.0 ms | — |
  | Engine-owned animation (GPUI idle) | 180/180 | 0 | 16.7 / 17.8–18.2 / 18.2–18.4 / 18.7–25.9 ms | 112–192 / 248–339 µs |

  - **GPUI-driven**: GPUI itself was throttled to ~30 fps because the window could not become key. A process
    launched from the background can't take focus on macOS, and GPUI then applies its inactive-window frame
    interval. This is a GPUI behaviour, not the layer's.
  - **Engine-owned**: our own timer, non-transactional presents. GPUI painted the viewport **once** in that time.
    This is the realistic product mode for camera motion.
- **Not verified**: a screen recording or screenshot showing the composite on screen. The shell has no
  screen-recording permission (`screencapture` fails), so the pixels were never seen. See protocol step M1.

### Q2 Resize sync

| Phase | Geometry changes | Atomic with GPUI's present | Size mismatch frames | Our sync cost p50 / p95 / p99 / max |
|-------|------------------|----------------------------|----------------------|--------------------------------------|
| Window resize sweep (`setFrame:display:YES`, 240 steps at ~60 Hz) | 236 | **236** | 0 | 0.69–0.95 / 3.3–3.6 / 3.6–5.0 / 3.7–8.2 ms |
| Sidebar width sweep (layout only, 120 steps) | 98 | **0** | 0 | 0.67–1.04 / 1.0–1.7 / 1.1–2.2 / 1.1–2.3 ms |

- **Size mismatch** means the swap-chain size differs from the viewport rect GPUI laid out, in device pixels.
  Every frame matched.
- **Atomic** means that when our transactional present ran, GPUI's own layer was also presenting with the
  transaction, so both land in the same compositor commit.
- **Window resizes are atomic.** A real mouse-driven live resize goes through the same GPUI path (`displayLayer:`
  with `presentsWithTransaction`). I could not script one: AppKit's resize loop reads the physical button state, and
  event posting is not permitted here (`CGPreflightPostEventAccess = false`). This is manual step M2.
- **Layout-only changes are not atomic.** For example, a sidebar animating while the window size stays fixed: GPUI
  presents asynchronously (`presentDrawable` from its display link). Our frame and GPUI's frame can then land one
  compositor frame apart at the viewport edge. Whether that is visible is untested (M3). Mitigations, cheapest
  first:
  1. Make GPUI present transactionally while the viewport rect is animating: a ~20–50 line patch exposing
     `MetalRenderer::set_presents_with_transaction` per window.
  2. Pad (overscan) the viewport by the animation's per-frame delta, so a one-frame lag shows image rather than the
     magenta edge.
  3. Accept it.
- **Cost**: the main-thread sync cost during resize includes the swap-chain reallocation and `waitUntilScheduled`.
  The p99 of ~5 ms comes out of GPUI's frame budget during resize only.
- The `present_interval` p99 values of ~180 ms in the sidebar sweep are not stalls. They are stretches where the
  sweep did not change the layout, so there was nothing to present.

### Q3 Input

- **AppKit hit-testing**: `-[NSView hitTest:]` on the window's frame view, over a 20×20 grid across the viewport,
  returned **GPUI's view for 400/400 points and the HDR view for 0**.
- **Synthetic events** dispatched through `-[NSWindow sendEvent:]` / `-[NSApplication sendEvent:]` at the viewport
  centre and at a sidebar point, so AppKit routing was exercised:

  | Event | GPUI received | HDR layer received |
  |-------|---------------|--------------------|
  | mouse down / up | 4 / 4 | 0 |
  | scroll | 6 / 6 | 0 |
  | key down / up | 4 / 4 | 0 |
  | moves | 2 of 6 move/drag events | 0 |
  | pointer events inside the viewport rect | 8 | 0 |

  The moves were at identical positions, which GPUI coalesces.
- **Pinch / rotate**: there is no public API to synthesise these. They go to the same hit-tested view (GPUI
  registers `magnifyWithEvent:`), but this is unverified, manual step M4.
- **Test gotcha**: GPUI derives the key from key code plus the active layout. On this AZERTY machine, key code 0 is
  `q`, which first hit the spike's quit binding.

### Q4 Popup

- `WindowKind::AnchoredPopup` fails on macOS in this rev with "popups are not supported on this platform".
- `WindowKind::PopUp` (an `NSWindow` at `NSPopUpWindowLevel`), placed in global coordinates over the luminance ramp,
  opened at the expected bounds (`940,372 300×190`) and rendered.
- Not verified: how it looks over EDR content (M5). It is a separate window composited by WindowServer above the
  main window, so I expect no interaction, but on an HDR display check that:
  - the popup's white stays SDR white;
  - the HDR content under it is not dimmed or tone-mapped differently.

### Q5 DPI and displays

**Untested.** There is one SDR display at scale 1.0, and changing system display settings is out of bounds for the
spike. The code path exists:

- every viewport paint reads `window.scale_factor()` and updates `contentsScale` and the drawable size;
- the headroom is re-queried every 500 ms. `display_hdr_info` resolves the `NSScreen` through our layer's delegate
  view, and a change forces a re-render.

**Product note**: wgpu returns `Occluded` while `NSWindow.occlusionState` is not visible, so nothing is presented.
The spike re-renders on its 500 ms poll. The product should observe `NSWindowDidChangeOcclusionStateNotification`,
`NSWindowDidChangeScreenNotification` and `NSApplicationDidChangeScreenParametersNotification` instead of polling.
This is manual step M6.

### Q6 HDR actually displayed

- **Readback of the real drawable**, copied out of the acquired surface texture before present (`COPY_SRC` is
  supported):
  - ramp max **3.98**;
  - stepped patches **0.5 1 1.5 2 3 4 6 8 12 16**, exact;
  - Display-P3 green = **(−0.225, 1.042, −0.079)** against clipped (0, 1, 0);
  - Rec.2020 green = **(−0.587, 1.133, −0.101)**;
  - banding row: **80** distinct levels in the 8-bit half against **974** in the f16 half, over 980 px.
- **Conclusion from readback**: the values above 1.0 and the out-of-gamut values do reach the EDR layer's
  drawable.
- **Not verified on screen**: whether those values look brighter than UI white. This panel's EDR headroom is 1.0,
  so macOS clips at 1.0. That needs an XDR/HDR display (M7).

## Windows (code compiled, not run)

**Design**:

- GPUI on Windows already composes through DirectComposition:
  - `WS_EX_NOREDIRECTIONBITMAP`;
  - a premultiplied B8G8R8A8 swap chain on a **topmost** `IDCompositionTarget`;
  - for transparent backgrounds, it clears to `[0,0,0,0]`.
- An HWND can carry one topmost and one non-topmost target. The spike creates its own DComp device and a
  **non-topmost** target on GPUI's HWND, then hands our visual to wgpu (`SurfaceTargetUnsafe::CompositionVisual`).
  wgpu (DX12) makes an fp16 composition swap chain and sets `DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709` (scRGB).
- Offsets are in client physical pixels. We `Commit()` after each present or reconfigure.

**Input**: a visual is not a window, so nothing can hit-test it. All messages stay on GPUI's HWND. A child HWND is
not needed.

**Risks**:

1. **No shared commit.** GPUI's DX11 present and its DComp commit are independent of ours, so expect up to one DWM
   frame of mismatch on resize. Plan B is a small GPUI patch exposing its `IDCompositionDevice` and visual, so our
   visual joins GPUI's tree and a single `Commit()` covers both. That is roughly the macOS transaction model, about
   1–2 days.
2. GPUI's `SetWindowCompositionAttribute` accent (state 2 for Transparent): check that DWM's backdrop does not paint
   over the non-topmost target.
3. HDR only when Windows "Use HDR" is on. In SDR mode DWM clamps scRGB. The headroom comes from
   `max_nits / sdr_white_nits` (DXGI, reported by wgpu).

**Check**: `cargo check --target x86_64-pc-windows-gnu` **passes** with no warnings.

- Caveat: `gpui-pre-platform` forces GPUI's `windows-manifest` feature, whose build script needs a MinGW `windres`.
  It is not installed here, so the check used a stub `x86_64-w64-mingw32-windres` on `PATH` (check only; nothing is
  linked).
- A real build needs `windres` (MinGW) or an MSVC host.

## Linux (code compiled, not run)

**Wayland design**:

- Connect to GPUI's `wl_display` (`Backend::from_foreign_display`, with its own event queue) and wrap GPUI's
  `wl_surface`.
- Create a child `wl_surface` with an **empty input region**, a `wl_subsurface` and `place_below(parent)`.
- Use `wp_viewport.set_destination` for fractional scales.
- While geometry changes, the subsurface is in **sync** mode: our Vulkan present is cached until GPUI's next parent
  commit, and `set_position` is parent-committed state. So geometry and content are atomic with the chrome. The
  macOS sync gap for layout-only changes does not exist here.
- Otherwise the subsurface is in **desync** mode, so engine-owned frames show without a GPUI commit.

**HDR**: wgpu/Vulkan advertises HDR colour spaces only when the driver exposes `VK_EXT_swapchain_colorspace` for
Wayland. That requires a compositor with `wp_color_management_v1` and a recent Mesa or NVIDIA driver. Otherwise the
negotiation falls back to SDR on its own.

**X11**: there is no "child below parent" equivalent. `create()` returns an error, and the product would render the
viewport inside GPUI (SDR). On Linux, GPUI's renderer is the same wgpu 30, so a shared-device fallback is cheap
there.

**Check**: `cargo check --target x86_64-unknown-linux-gnu` **passes** with no warnings. I added the rust-std target
with `rustup target add x86_64-unknown-linux-gnu`.

- Not linked: no `libwayland-client`, Vulkan loader or sysroot for a cross link.
- Not run: no Linux machine.

## Fallback cost: GPUI fork with an external-texture primitive

Not needed on current evidence. The estimate:

- **Base problem**: every GPUI backend renders the whole window into **8-bit** targets: Metal `BGRA8Unorm`, DX11
  `DXGI_FORMAT_B8G8R8A8_UNORM`, wgpu `Bgra8Unorm`. An external texture alone therefore cannot produce HDR. The
  window swap chain itself must become f16 with an extended colour space.
- **macOS**:
  - The existing `surface()` element asserts NV12 (`420YpCbCr8BiPlanarFullRange`) video buffers, so it is not
    reusable as is.
  - The work: an IOSurface-backed `RGBA16Float` primitive; the GPUI layer switched to `RGBA16Float` +
    `kCGColorSpaceExtendedSRGB` (encoded, which keeps UI shader maths and blending unchanged) + EDR; a sampling
    shader that encodes extended sRGB.
  - **~1–1.5 weeks.**
- **Windows**:
  - `draw_surfaces` is an empty stub.
  - The work: DX12→DX11 shared NT handle and fence; an fp16 swap chain. DXGI fp16 is linear-only (scRGB), so all UI
    shaders must output linear values, which changes text and alpha blending.
  - **~2–3 weeks**, plus visual regressions in text.
- **Linux**:
  - The wgpu renderer drops surfaces ("macOS-only for video").
  - The work: expose GPUI's wgpu 30 device and queue, sample our texture directly, and pick an HDR swap-chain colour
    space.
  - **~1–1.5 weeks.**
- **Structural costs**:
  - Every viewport frame becomes a GPUI frame, with the inactive-window throttle and full-scene re-render seen
    above.
  - We would own a fork of a crate that changes weekly.
- **Total: ~5–7 engineer-weeks plus continuous rebase.** The layering approach needs no fork on macOS and at most
  small patches: macOS transactional presents for layout animations, and Windows shared DComp device.

## Risks

1. **Visual composite unverified.** No screen recording was possible on this machine. Steps M1–M3 must pass before
   the decision is final.
2. **On-screen HDR unverified.** No HDR display here (M7). If EDR does not pass through a non-opaque window, the
   design changes. I expect it does, but have not seen it.
3. **macOS layout-only animations** can be one compositor frame out of step (measured as non-atomic, visibility
   untested).
4. **Windows** has no shared commit between GPUI and our DComp device.
5. **GPUI API churn.** We rely on:
   - `raw-window-handle` giving GPUI's `NSView`, HWND and `wl_surface`;
   - `WindowBackgroundAppearance::Transparent` clearing to alpha 0;
   - GPUI presenting from `displayLayer:` during resize.

   Each is a small surface to re-verify on every GPUI bump.
6. `AnchoredPopup` is not implemented on macOS in this GPUI rev; plain `PopUp` windows work.
7. Main-thread cost during resize: p99 ~5 ms when reconfiguring the swap chain every frame.

## Recommended approach

1. Keep GPUI as the SDR chrome with a transparent background, and put the viewport in an OS-composited native layer
   below it, owned by the engine:
   - macOS: a sibling `NSView`/`CAMetalLayer` below GPUI's view;
   - Windows: a non-topmost DComp target;
   - Wayland: a sync/desync `wl_subsurface` below the parent;
   - X11: SDR inside GPUI.
2. Run two present modes:
   - **engine-owned asynchronous presents** for content (camera, animation), off GPUI's frame loop;
   - **transactional / sync presents only for frames that change the viewport geometry**, driven from GPUI's paint
     of the viewport element. The spike's `set_transactional` toggles this per frame.
3. Budget the two small patches only if M3 (macOS) or W2 (Windows) shows a visible seam.
4. Use `Rgba16Float` + `ExtendedSrgbLinear` as the working space on macOS and Windows. Use PQ/HLG only where the
   platform offers nothing linear (Wayland drivers often expose `Bt2100Pq` only).

## Manual test protocol

**Build and run (macOS)**:

```bash
cd spikes/hdr-surface && cargo build --release && ./target/release/hdr-surface-spike
```

- Keys: `s` sidebar, `a` animate, `p` popup, `r` readback, `d` dump JSON (to `target/spike-out/manual.json`, or
  `$SPIKE_OUT`), `Esc` quit.
- Scripted run: `SPIKE_AUTOTEST=1 SPIKE_OUT=<dir> ./target/release/hdr-surface-spike`.

### macOS (run on an XDR MacBook Pro or with an HDR external display; and once on an SDR display)

- **M1 Layering**:
  - You see the test pattern in the viewport; the toolbar, sidebar and status bar are opaque around it; GPUI's
    labels are legible over the pattern.
  - The magenta 2 px edge is flush with the sidebar and toolbar borders.
  - Record 10 s with QuickTime (60 fps) while pressing `a`. Step through the frames: the sweeping bar must never
    vanish, and the chrome must never flash.
- **M2 Live resize**:
  - Drag the bottom-right corner quickly for ~5 s, then press `d`. In the JSON, the `interactive` phase must show
    `live_resize_frames > 0`, `geometry_change_with_host_transaction == geometry_change_frames` and
    `size_mismatch_frames == 0`.
  - Screen-record the drag. Frame by frame, no gap or overlap may appear between the magenta edge and the GPUI
    chrome.
- **M3 Layout-only change**: press `s` repeatedly while recording, and look at the magenta edge next to the sidebar
  during the transition. Any one-frame seam: note it; it is the case mitigation 1 addresses.
- **M4 Input**:
  - Trackpad: pinch, two-finger scroll, rotate, click, right-click over the viewport, and type. The status bar's GPUI
    counters rise (pinch included).
  - "HDR layer received" stays **0**.
- **M5 Popup**: press `p`.
  - The popup appears over the ramp with rounded corners and no black rectangle behind it.
  - Its "UI white" equals the toolbar's "UI white".
  - The HDR ramp around it keeps its brightness.
- **M6 DPI / displays**:
  - Drag the window between a Retina and a 1× display, and between SDR and HDR displays.
  - The pattern stays sharp (no blur from a stale `contentsScale`), and the headroom text in the toolbar updates
    within ~0.5 s.
  - With Night Shift and auto-brightness on, change the brightness: the headroom follows and the red tick moves.
- **M7 HDR on screen**:
  - On an XDR/HDR display, the ramp right of the black 1.0 tick is visibly brighter than the toolbar's "UI white".
  - Patches 2–16 increase in brightness up to the headroom (red tick), then clip.
  - The P3 halves differ visibly on a P3 panel; the Rec.2020 halves differ more.
  - The f16 half of the banding ramp is smoother than the 8-bit half (zoom in with the Accessibility zoom).

### Windows 11 (HDR display; run once with "Use HDR" on, once off)

1. Build on Windows with `cargo build --release`. With MinGW, `windres` must be on `PATH`; MSVC needs nothing extra.
2. **W1**: the pattern is visible under the chrome.
   - If the viewport is black or transparent to the desktop, check DComp: `CreateTargetForHwnd(non-topmost)` must
     have succeeded (stderr).
   - If GPUI's accent backdrop paints over it, record that.
3. **W2**: resize by dragging the border, and Win+Arrow snap.
   - Record with a 60 fps capture (Xbox Game Bar records HDR) and step through.
   - A one-frame seam at the viewport edge confirms risk 1 and justifies the shared-DComp-device patch.
4. **W3**: mouse, wheel, touchpad pinch, pen and keyboard all reach GPUI (status bar), and the pattern never steals
   focus or the cursor.
5. **W4**: popup (`p`) over the pattern.
6. **W5**: move between monitors with different scaling (100% / 150%). The pattern stays sharp and the headroom
   updates. (Windows reports nits; headroom = `max_nits / sdr_white_nits`.)
7. **W6**: with HDR on, the ramp above 1.0 is brighter than UI white. Changing the "SDR content brightness" slider
   changes the 1.0 tick's brightness, but not the peak.

### Linux

1. Build with Wayland dev packages installed: `cargo build --release`. GNOME 48+ or KDE Plasma 6.x with HDR enabled,
   recent Mesa or NVIDIA.
2. **L1**: the pattern shows under the chrome (subsurface below parent). If it is drawn **over** the chrome, the
   compositor ignored `place_below(parent)`.
3. **L2**: resize interactively. No seam expected (sync mode); record one with the compositor's recorder to confirm.
4. **L3**: pointer, scroll, touchpad pinch and keyboard all go to GPUI. Clicks on the viewport must not focus or
   activate anything else (empty input region).
5. **L4**: popup over the pattern.
6. **L5**:
   - Fractional scaling at 125% / 150%: the pattern is sharp (viewporter).
   - Move between monitors.
7. **L6**: stderr / readback shows the negotiated colour space.
   - HDR space (`ExtendedSrgbLinear` or `Bt2100Pq`): the ramp above 1.0 is brighter than UI white.
   - `Srgb`: record the compositor and driver versions.
8. **L7 (X11 session)**: the app starts, shows the chrome, and reports "HDR layer failed: X11 session … SDR
   fallback". That is the expected behaviour for the spike.

## Files

- Code: `spikes/hdr-surface/src/{main.rs,report.rs,pattern.wgsl,hdr/{mod,macos,windows,linux}.rs}`.
- Measurements: `artifacts/phase0/hdr-surface-2026-10-24/autotest-run{1,2,3}.json` (summaries) and
  `autotest-run{1,2,3}-frames.json` (raw per-frame records).
