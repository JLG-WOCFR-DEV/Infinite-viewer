# Local patch of gpui-pre-apple 0.3.12 (D5)

Upstream crate `gpui-pre-apple` 0.3.12, checksum
`a460605ec4e8cbcc9b213462a84b1d6cc3efe4ed8f0e18669659f07b2d5c6aec`, the crates.io snapshot of
zed-industries/zed d2a4fb6ded7c470be25d1541281da3882495b65b that gpui-kit 0.9.1 pins.

GPUI's Metal renderer presents inside the current Core Animation transaction only when GPUI asks for
it: frames drawn from `displayLayer:`, that is during a window resize. Frames driven by the display
link (every layout change, a sidebar drag for instance) present asynchronously. The Infinite Viewer
viewport is a sibling `CAMetalLayer` that presents transactionally when its geometry changes, so on
those frames the chrome and the viewport reach the screen in different commits: a one-frame seam
(lot P1.4, decision D5).

This tree keeps the published crate and changes `MetalRenderer::draw` only: the frame is also
presented in the transaction when the renderer's own `CAMetalLayer` has `presentsWithTransaction`
set. `viewport-surface` (feature `transactional-host`) sets that flag on GPUI's layer for the frames
in which the viewport geometry changes, and clears it on the next frame. Without the flag, behaviour
is unchanged. The unit test `a_host_set_layer_flag_makes_the_frame_transactional` covers the rule.

History: first applied to 0.3.9 (gpui-kit 0.8.0). Between 0.3.9 and 0.3.12 upstream rewrote the
renderer on `objc2-metal` and draws display-link frames into the drawable a `CAMetalDisplayLink`
hands out; the patch is the same rule at the same place, the end of `MetalRenderer::draw` (lot C4).

Do not edit the Cargo registry copy. The workspace `[patch.crates-io]` entry points here; drop it
and this directory when upstream GPUI offers a way to present a frame transactionally, or at the
next gpui-kit upgrade if the patch no longer applies (ADR 0035, upgrades). The license remains the
upstream Apache-2.0 license in `LICENSE-APACHE`.
