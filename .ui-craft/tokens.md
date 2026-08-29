# Infinite Viewer UI tokens

The executable token source is `packages/ui/src/tokens.stylex.ts`. This document records intent; do not duplicate it as
another runtime theme.

## Color roles

- `canvas`, `chrome`, `surface`, `surfaceRaised`, `surfaceSelected`: neutral depth ladder.
- `text`, `textMuted`, `border`: content and structure.
- `accent`, `accentStrong`, `accentText`: pastel yellow, reserved for selection, active state and focus.
- `danger`, `warning`: semantic status only.
- `focus`: visible keyboard focus.
- `shadow`: elevated overlays such as the command palette and tooltips.

## Geometry and layout

- Radii: 6, 10 and 14 px. Nested surfaces keep the inner radius no larger than the outer radius.
- Toolbar: 48 px. Status bar: 28 px. Sidebar: 232 px. Inspector: 280 px.
- Optional spatial chrome: toolbar 44 px, status bar 26 px, sidebar 204 px and inspector 268 px; the renderer keeps
  the remaining area and the floating view dock does not change its bounds.
- Small controls use 32 px visual bounds; expand hit targets where the surrounding density permits.
- Modal and popover layers use Base UI primitives and the existing semantic z-index ordering.

## Typography

- UI: Geist, Inter, then system sans-serif fallbacks.
- Technical values: Geist Mono, then native monospace fallbacks.
- Avoid adding a display face: images, not headings, are the primary visual content.
