# Local patch of gpui-pre-apple 0.3.9 (D5)

Upstream crate `gpui-pre-apple` 0.3.9, checksum
`b52f58893fe1a0836464428dfad2b5eaf42c9c303a9638f4c2aced5a69072a15`, the crates.io snapshot of
zed-industries/zed 93d745668805029476e6d7fbb19652116fed51de that gpui-kit 0.8.0 pins.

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

Do not edit the Cargo registry copy. The workspace `[patch.crates-io]` entry points here; drop it
and this directory when upstream GPUI offers a way to present a frame transactionally, or at the
next gpui-kit upgrade if the patch no longer applies (ADR 0035, upgrades). The license remains the
upstream Apache-2.0 license in `LICENSE-APACHE`.
