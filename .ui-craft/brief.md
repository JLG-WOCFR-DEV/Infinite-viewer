# Infinite Viewer UI brief

## Product

Infinite Viewer is a local-first macOS and Windows desktop tool for viewing large image libraries, capturing the screen
and safely organizing files. The current product slice is the viewer; capture and deterministic renaming follow.

## Primary user and job

Photographers, designers and technical users need to scan, compare, classify and transform many images without losing
context or waiting on chrome. The image is the work; the interface is a quiet instrument around it.

## Desired feeling

Fast, calm, precise and trustworthy. Density may be professional, but hierarchy and keyboard behavior must remain
obvious. Native integration matters more than visual symmetry between platforms.

## Direction: Quiet Gallery

- Neutral, image-first surfaces with one restrained pastel-yellow accent.
- Compact toolbar, narrow supporting panels and a canvas that owns visual attention.
- Light and dark themes from every milestone.
- Typography uses the existing Geist/system stack; metadata uses the mono stack sparingly.
- Use spacing and alignment before adding containers, dividers or shadows.
- Treat a dialog, toolbar or side panel as one surface, not as a stack of rounded rectangles. List and command rows
  have no frame, border or resting background; at most the single hovered, focused or selected row receives a quiet
  active background.
- Motion is brief feedback only, interruptible and disabled or simplified for reduced motion.

## Anti-goals

- Decorative gradients, glassmorphism, glow, purple accents or dashboard-style card grids.
- Repeated bordered controls, nested cards, native WebKit button bevels or a radius applied merely to make every row
  look like a component.
- Web marketing patterns inside the desktop shell.
- Custom interaction primitives where Base UI already supplies focus, keyboard and dismissal behavior.
- React state or DOM work in the renderer’s per-frame path.

## Platform constraints

- macOS and Windows may use different window, input, capture and GPU integrations behind narrow Rust contracts.
- Stable `data-testid` values are public test contracts even while visible Atlas branding is removed.
- All controls need accessible names, visible focus and native keyboard semantics.

## Learned constraints

- Keep Quiet Gallery as the default chrome, but offer a persistent optional spatial interface inspired by the shipped
  Atlas for macOS product: a quieter left rail, an image-dominant canvas and floating view controls. The optional
  composition must reuse the same renderer and commands, preserve light/dark themes and never hide a core capability.
