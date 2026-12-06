# Local patch of gpui-fast-apple 0.1.20 (D5)

Upstream crate `gpui-fast-apple` 0.1.20, pinned by `gpui-kit` 0.12.0 (`features = ["gpui-fast"]`).

GPUI Fast's Metal renderer presents inside the current Core Animation transaction only when GPUI asks for
it (`self.presents_with_transaction`, during live window resize). Frames driven by the display link
(layout changes such as a sidebar drag) present asynchronously. The Infinite Viewer viewport is a sibling
`CAMetalLayer` that presents transactionally when its geometry changes, so on those frames the chrome and
the viewport would reach the screen in different commits (a one-frame seam, decision D5).

This tree keeps the published crate and changes `MetalRenderer::draw` only: the frame is also presented in
the transaction when the renderer's own `CAMetalLayer` has `presentsWithTransaction` set. `viewport-surface`
(feature `transactional-host`) sets that flag on GPUI's layer for frames in which the viewport geometry
changes, and clears it on the next frame. Without the flag, behaviour is unchanged. The unit test
`a_host_set_layer_flag_makes_the_frame_transactional` covers the rule.

History:
- First applied to `gpui-pre-apple` 0.3.9 (`gpui-kit` 0.8.0) and 0.3.12 (`gpui-kit` 0.9.1).
- Ported to `gpui-fast-apple` 0.1.20 (`gpui-kit` 0.12.0) during the transition to GPUI Kit + GPUI Fast.
