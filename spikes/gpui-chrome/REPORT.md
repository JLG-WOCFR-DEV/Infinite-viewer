# Phase 0 · Spike 2 — Can GPUI carry the Infinite Viewer chrome?

Date: 2026-10-24 · Machine: Apple M4 (10 cores, 24 GB), macOS 27.0.1 (26A434), rustc 1.96.0 ·
Branch `claude/spike-gpui-chrome-2c2096` · Pin: `gpui-kit =0.8.0` → `gpui-component 0.8.0` →
`gpui-pre =0.3.9` (crates.io snapshot of zed `93d745668805029476e6d7fbb19652116fed51de`, 2026-10-10).

## Verdict

**GO, with conditions** — GPUI + gpui-component can carry the chrome on macOS today, and the
accessibility precondition from `docs/gpui-vs-react-chrome.md` is *no longer a blocker in
principle*: Zed merged AccessKit into GPUI on 2026-05-27 (zed#56065) with macOS, Windows and
Linux adapters, and the real NSAccessibility tree the spike exposes is populated. It is **not yet
at DOM parity**: the spike found concrete gaps (table, focus, static text) that must be fixed or
worked around, and VoiceOver/Narrator/Orca have not been driven by a human yet. Pin
`gpui-kit =0.8.0` / `gpui-pre =0.3.9` and put everything behind a thin in-house `ui-kit` crate.

| # | Criterion | Verdict | Proven here | Untested / caveat |
|---|-----------|---------|-------------|-------------------|
| 1 | Accessibility | **Conditional GO** | AccessKit → NSAccessibility tree with roles, names, values, landmarks, outline rows, focus tracking on buttons (in-process probe) | Live VoiceOver speech, Narrator, Orca; DataTable/static-text/focus gaps (below) |
| 2 | Headless testing | **GO** | 11 UI tests + 4 unit tests, stable over 6 serial + 4 parallel runs (after forcing reduced motion); stable IDs = GPUI `ElementId` (+ `.test_support()`) | No pixel assertions in our suite (gpui-kit has an opt-in Metal rendering target) |
| 3 | Costs | **GO** | 19.3 MB binary, 174 ms to first frame (p50), 41.6 MiB idle footprint, 537 s clean release / 3.7 s incremental | True cold start (no `purge`); Tauri startup/RAM not measured |
| 4 | Pinning | **GO with discipline** | Churn measured; recommendation below | Weekly upstream breakage is real; upgrades are a scheduled chore |
| 5 | Cross-platform | **Partial** | `cargo check --target x86_64-pc-windows-gnu --all-targets` passes | Windows link/run, Linux build/run, Narrator, Orca, IME on both |

## What was built (`src/`, fake data)

| Requirement | Implementation | gpui-component or in-house |
|---|---|---|
| Sources sidebar (tree) | `Tree` + `TreeState`, 12 nodes, 3 levels | component |
| Toolbar | `h_flex` + `Button` (ghost/icon/toggled/tooltip) + `Input` search | component; layout in-house |
| Virtualized list of 100 000 rows + selection | `DataTable` + `TableDelegate`, rows computed from index (no storage), search filter, trash, rename, favourites | component; delegate in-house |
| Inspector form | `Input` ×2, `Switch` ×2, `Slider` ×2, `Select` | component |
| Command palette, fuzzy | `Command`/`CommandState` hosted in a `Dialog`; **ranking is ours** (`fuzzy.rs`): accent-folding subsequence scoring, because the component only does case-insensitive substring | mixed |
| Context menu | `TableDelegate::context_menu` → `PopupMenu` with `action_context` | component |
| Native menu bar | `cx.set_menus` (NSMenu) — 5 menus | GPUI |
| ~10 shortcuts | 13 `KeyBinding`s in `lib.rs::keymap` (⌘K, ⌘,, ⌘F, ⌘R, ⌘⌫, ⌘I, ⌘B, ⇧⌘L, ⌘D, ⌘Home/End, ?, ⌘Q) | GPUI |
| Modal dialog | `WindowExt::open_dialog` (rename, trash confirm, help, about) | component |
| IME + dead keys | gpui-component `Input` over GPUI's `NSTextInputClient` | GPUI/component |
| Quiet Gallery light/dark + switching | `assets/quiet-gallery.json` (ThemeRegistry JSON, mapped from `packages/ui/src/theme-colors.ts`), `Theme::change` | in-house theme on component schema |

Built ourselves: the theme mapping, fuzzy ranking, palette→chrome command routing (dialog content
is outside the chrome's dispatch path, so `on_confirm` re-dispatches on the chrome), row
accessible names (`render_tr`), the AX probe and measurement harness.
About 1 200 lines of chrome code (`src/` minus the probe and `main.rs`) plus 300 lines of tests, written in roughly half a day including API discovery.

Screenshots (light, dark + palette, rename modal) were checked during the spike; re-create them
with `--dark`, `--run palette|rename|help`.

## 1. Accessibility

### What exists today

- **GPUI (zed main and gpui-pre 0.3.9)**: AccessKit integration since zed#56065 (2026-05-27).
  Elements with an `.id()` **and** a `.role()` become AccessKit nodes; `aria_label`,
  `aria_selected`, `aria_expanded`, `aria_toggled`, numeric value/min/max/step,
  `aria_row_index/count`, `aria_position_in_set`, `aria_keyshortcuts`, `on_a11y_action`
  (`Click`, `Increment`, `Focus`, …) and synthetic children for custom text. Platform adapters:
  `accesskit_macos 0.26` (gpui-pre-macos), `accesskit_windows 0.34` (gpui-pre-windows),
  `accesskit_unix` (gpui-pre-linux, AT-SPI over D-Bus). The tree is built only while an
  assistive client is connected (`Window::is_a11y_active`), so it costs nothing otherwise.
- **gpui-component 0.8**: roles and names on Button, Checkbox, Switch, Slider
  (`accessibility_label`), Input (`aria_label`), Select (`accessibility_label`), Tree
  (`Tree`/`TreeItem` with label, selected, expanded), List (`ListItem` with position/size of set),
  Menu/MenuBar/MenuItem, Alert, Log, Form, Breadcrumb. Its README claims AccessKit roles, names,
  states, relationships and actions "built into the interaction layer and covered by tests".
- **gpui-ce**: has the same AccessKit core (synced from zed 2026-09-03) plus extra debug APIs
  (`perform_a11y_action`, last tree export), but gpui-component does not target it.

### Evidence: the real NSAccessibility tree (in-process probe)

`--dump-ax <file>` (`src/ax_probe.rs`) sends the NSAccessibility messages an assistive client
sends, from inside the app, after activating AccessKit — i.e. exactly what VoiceOver reads.
(The shell here is not TCC-trusted for the out-of-process AX API, and computer-use was not
available, so a live VoiceOver session could not be run by the agent.) Raw dumps (in `spikes/gpui-chrome/`):
`artifacts/phase0/gpui-chrome-2026-10-24/ax-tree-before-fixes.json` and `ax-tree-after-fixes.json`.

Before app-side fixes (first build):

```
AXWindow "Infinite Viewer — spike GPUI"
  AXGroup (52 nodes below)
    AXToolbar "Barre d’outils"
      AXCheckBox/AXToggle "Afficher ou masquer la barre latérale" value=1
      AXTextField "Rechercher (nom de fichier)…"          ← name taken from placeholder
      AXButton "Palette de commandes"
      AXButton "Basculer le thème clair / sombre"
      AXCheckBox/AXToggle "Afficher ou masquer l’inspecteur" value=1
    AXGroup/AXLandmarkNavigation "Sources"
      AXOutline (12)  AXRow/AXOutlineRow "Bibliothèque" … "Archive NAS"
    AXRow ×22 (no name, no cells, no AXTable parent)      ← DataTable gap
    AXGroup/AXLandmarkComplementary "Inspecteur"
      AXTextField "Nom", AXTextField "Note (accents, 日本語…)"
      AXCheckBox/AXSwitch "Favori" value=0, "Grille de pixels" value=0
      AXSlider "Note en étoiles" value=3, AXSlider "Exposition" value=0
      AXPopUpButton value="Display P3"                    ← no name
    AXGroup/AXApplicationStatus (0 children)              ← status text invisible
```

After app-side fixes (`text!` for status/heading, `aria_label`/`accessibility_label` on
inputs and the select, row names via `TableDelegate::render_tr`):

```
    AXToolbar "Barre d’outils"
      AXTextField "Rechercher des images"
    AXRow "IMG_000000.jpeg, JPEG, 7292 × 3971, 34.6 Mo, 2014-01-13"   (×22 rendered of 100 000)
    AXGroup/AXLandmarkComplementary "Inspecteur"
      AXStaticText "Aucune sélection"
      AXTextField "Nom", AXTextField "Note"
      AXPopUpButton "Profil colorimétrique" value="Display P3"
    AXGroup/AXApplicationStatus
      AXStaticText "100000 images"
```

Each fix is one builder call; `tests/chrome.rs::rows_select_and_static_text_have_accessible_names`
guards them. Still missing after the fixes: an `AXTable`/grid parent with row count, row
selection state, and cells.

Focus order (16× Tab from launch, GPUI focus vs. AX focused element; run with the spike window
key — AccessKit reports element focus only while the window is key, so later runs with another
app frontmost report the window, as VoiceOver would):

| Tab | GPUI focus | AX focused element reported to VoiceOver |
|---|---|---|
| 1 | sidebar toggle | AXCheckBox "Afficher ou masquer la barre latérale" ✅ |
| 2 | search input | AXWindow ❌ (input's focus not mapped to its node) |
| 3–5 | palette, theme, inspector buttons | AXButton/AXCheckBox with names ✅ |
| 6–16 | **table — Tab never leaves** ❌ | AXWindow ❌ |

### Gaps (ordered by cost to the product)

1. **DataTable** (gpui-component): rows are `Role::Row` but have no name, no cells, no
   `Table`/`Grid` container, no row count, and because there is no selectable container
   `isAccessibilitySelected` is never true; the table's focus has no node (VoiceOver announces
   the window); **Tab is trapped inside the table** (`tests/chrome.rs::known_gap_tab_is_trapped_in_the_table`).
   Workaround used: row names via `TableDelegate::render_tr` (+3 lines). Real fix: wrap rows in a
   `Role::Grid` node with `aria_row_count`, active-descendant focus and Tab-out — an upstream PR
   or our own table on `gpui-base::table` (which already emits `Table`/`Row`/`Cell` roles with
   row/column indexes). Estimate: 3–5 days including tests.
2. **Static text is invisible** unless written as `text!(...)`/`Text` with an ID. Every plain
   `.child("label")` is drawn but has no node (0 `AXStaticText` in the first dump). This is a
   convention to enforce in the `ui-kit` wrapper (a `label()`/`text()` helper) and a lint-able
   rule. Labels are not linked to fields (no `labelled-by`); use `aria_label` on each control.
3. **Text input focus** is not reported as AX focus for `Input` (Tab 2 above) — needs a check in
   gpui-component's input element (likely a missing `.role()` on the focus-tracked element).
4. **Window chrome**: the macOS title bar follows the system appearance, not the app theme
   (cosmetic; `TitleBar` component or `window.set_appearance` would fix).
5. Not observed but required by the bar: live-region announcements for status changes,
   VO rotor landmarks, VO actions on table rows. Must be verified manually
   (`MANUAL-TEST-PROTOCOL.md`).

### Cost of "an AccessKit adapter"

Not needed: the adapter layer exists for all three OSes and ships in the pin. The remaining cost
is component-level semantics: (1) table grid semantics ~3–5 days, (2) text/label conventions in
`ui-kit` ~1 day + review discipline, (3) input focus mapping ~1 day upstream, (4) a manual AT
pass per OS per release (~½ day each, protocol provided). Compare with the alternative of writing
AccessKit plumbing ourselves (weeks) — that risk is retired.

## 2. Testing

- `#[gpui_kit::test]` runs on GPUI's `TestAppContext` with the test platform (no window server,
  deterministic executor); `gpui_kit::test::{TestWindowExt, TestAppContextExt, TestQueryExt,
  TestInput}` drive real hit-testing clicks, keystrokes through the production keymap,
  right-clicks, typing, and IME composition through the control's `InputHandler`.
- **`data-testid` equivalent: yes, and stable.** A GPUI `ElementId` (`.id("toolbar-search")`)
  is the identifier; scoped lookups (`window.within("dialog").click("rename-ok")`) follow GPUI's
  ID nesting. Controls from gpui-component self-register; plain containers need
  `.test_support()` (an explicit, production-safe registration; it re-evaluates computed style
  once more per frame). Queries by accessible role/label (`find_all_by_role(Role::Row)`,
  `find_by_label("Mettre à la corbeille")`) double as accessibility assertions. IDs are not
  generated class names, so they satisfy the AGENTS.md rule for public test contracts.
- **Nondeterminism found and fixed**: dialog and menu entrances animate on *wall-clock* time,
  not the test executor's clock. With animations on, the context-menu → trash test passed 5/5
  under load and then failed deterministically on an idle machine (the click hit the
  pre-animation bounds; the button moved from y=92.5 to y=156.5). The fixture now sets
  `cx.set_reduce_motion(true)`, which gpui-component honours (final positions at once). Rule for
  the product suite: reduced motion in every UI test; animation behaviour tested separately.
- Tests written (`tests/chrome.rs`, 11 UI tests, all passing; 6 consecutive runs at ~0.9 s each
  and 4 parallel runs under load at ~3.4 s each):
  100k-row virtualization + ⌘End/arrow selection syncing the inspector; search filtering
  (100 000 → 10 rows); palette accent-insensitive fuzzy search running a command; modal rename
  with `Été à Kyōto 京都.jpg`; context menu → confirm dialog → trash; form switch/slider
  state via AX role/label; dead key `´`→`é` and Japanese `にほん`→`日本` composition; shortcuts
  toggling panels and theme; help dialog; accessible names on rows/select/search; and the
  Tab-trap gap as an executable record.
- Limits: `TestInput` exercises the text-input protocol, not a real OS IME; pixels are not
  asserted (gpui-kit ships an opt-in Metal/Vulkan offscreen `rendering` target we did not adopt);
  the AX probe is the bridge between test-level roles and the platform tree.

## 3. Costs

Raw report: `spikes/gpui-chrome/artifacts/phase0/gpui-chrome-2026-10-24/costs.json` (kept inside the spike folder per the isolation rule; move to the root `artifacts/phase0/` if the spike is merged) (samples, p50/p95/p99/max,
count, git SHA, machine identity).

| Metric | GPUI spike (release, stripped) | Current Tauri app (existing local build, not rebuilt) |
|---|---|---|
| Main binary | **19.3 MB** (19 261 536 B), single process | 35.8 MB `infinite-viewer` (+ 3.9 MB file-type worker, 11.1 MB media worker); `.app` bundle 84.6 MB |
| Startup, `main()` → first frame | **p50 174 ms**, p95 480, p99 570, max 593 (n=20; first launch after build 593) | not measured |
| Startup, spawn → first frame → exit (wall) | p50 211 ms, p95 529, p99 875, max 962 (n=20) | not measured |
| Idle memory, 1280×800, 100k-row table | **physical footprint p50 41.6 MiB** (p95 41.7, max 41.7; n=5); RSS p50 107 MiB | not measured; structurally adds WebKit WebContent + GPU + Networking processes |
| Clean build | release **537 s**, debug **133 s** (fresh target dir, crates already downloaded, 10 cores) | — |
| Incremental (touch `src/chrome.rs`) | debug p50 **1.35 s** (max 3.9), release p50 **3.7 s** (max 4.7), n=3 each | — |

Notes: macOS file cache not purged (no sudo), so "first launch after build" is the closest to a
cold start. The Tauri column covers the whole viewer (wgpu viewport, codecs), the spike only the
chrome, so binary size is an upper bound for the delta, not a like-for-like comparison. The
Tauri app was not launched: it would open the user's real library; measuring its startup and
RAM is a 10-minute follow-up with the same harness pointed at its binary. Release builds use
no LTO; clean release time is dominated by `gpui-pre`, `gpui-component` and their 840 crates.

## 4. Pinning: zed main vs gpui-ce vs crates.io

| Source | State (2026-10-24) | Fit |
|---|---|---|
| `gpui` on crates.io (Zed-owned) | 0.2.2, **2025-10-22**, one year stale; no AccessKit | ✗ |
| zed `main` (git) | ~50–85 GPUI commits/month (Jun 49, Jul 81, Aug 71, Sep 85, Oct 1–24 44); 27 since our pin in 14 days | ✓ source of truth, but needs a `[patch]` for gpui-component and pulls the zed workspace |
| `gpui-pre` (crates.io) | weekly snapshot of zed main, 0.3.0 → 0.3.9 between 2026-09-03 and 2026-10-12, published by **huacnlee** (gpui-kit maintainer), not Zed; records `zed-rev` in metadata | ✓ what gpui-component pins with `=` |
| `gpui-ce` (community fork) | 0.3.0, 2026-10-20; last zed sync 2026-09-03; 623 commits since June; diverging (Parley text system, drag API, own `Application::run`) | ✗ for us: gpui-component does not build on it |
| `gpui-kit` / `gpui-component` | 0.6.0 (09-03) → 0.8.0 (10-19), 10 releases in 7 weeks, ~830 commits since June | ✓ pin with `=` |

Measured churn on what this spike uses (`churn.json`):

- Same spike source compiled against **gpui-kit 0.7.0 / gpui-pre 0.3.7** (three weeks older):
  library code compiles **unchanged except 2 calls** to `Slider::accessibility_label`, which
  0.8.0 added. Tests fail to compile (6 errors) because `TestQueryExt` and `TestInput` are new
  in 0.8.0 — the test layer we rely on is three weeks old.
- **gpui-kit 0.6.0 / gpui-pre 0.3.1** (seven weeks older) **cannot be rebuilt today** from a
  fresh resolution: caret requirements pull mismatched 0.6.x patch releases of gpui-component /
  gpui-base (14 errors inside gpui-component), and exact pins still fail. Old releases are only
  reproducible with their original `Cargo.lock`.
- Upstream since our pin (14 days): 27 GPUI commits, incl. `ScrollWheelEvent` → `ScrollEvent`
  rename, Taffy 0.13 → 0.15 (layout engine), and the macOS backend's objc2 migration. None touch
  what the spike uses, but a viewport/gesture layer would feel the scroll rename.

**Recommendation**

1. Depend on `gpui-kit = "=0.8.0"` (which pins `gpui-pre =0.3.9`, zed `93d7456`) and commit
   `Cargo.lock`. Keep the zed rev in a comment; if `gpui-pre` ever stops publishing, switch to
   `gpui = { git = "https://github.com/zed-industries/zed", rev = "93d7456…" }` plus a
   `[patch.crates-io]` mapping `gpui-pre*` → the git crates (same code, verified by the
   `zed-rev` metadata).
2. Upgrade deliberately, monthly at most, one gpui-kit minor at a time, gated by the UI test
   suite + `--dump-ax` diff + a short manual AT pass.
3. **Thin in-house `ui-kit` crate** that the app imports instead of `gpui_kit`:
   re-export only the GPUI types we use; wrap each component we adopt in a small builder that
   enforces Quiet Gallery tokens, requires an accessible name (`button(id, label)`),
   provides `text()`/`label()` that always emit `text!` nodes, registers `.test_support()` on
   containers, and owns keymap/menu registration. Keep `gpui-component` types out of app
   signatures so an upgrade or a swap to `gpui-base` (unstyled) touches only `ui-kit`.
4. Contribute the DataTable grid semantics and Input focus mapping upstream; until merged, carry
   them in `ui-kit` (render_tr labels today; own table on `gpui-base::table` if upstream stalls).

## 5. Cross-platform

- **Windows**: `cargo check --target x86_64-pc-windows-gnu --all-targets` **passes** (lib, bin,
  tests; 1 min 37 s). Needed a resource-compiler stand-in: `gpui-pre`'s build script embeds a
  Windows manifest via `embed-resource`, which wants `x86_64-w64-mingw32-windres` (not installed).
  `tools/stub-windres.sh` (passed with `RC_x86_64_pc_windows_gnu=…`) writes an empty COFF file;
  it is valid only for type-checking. Nothing was linked or run. GPUI on Windows renders with
  DirectX 11; IME via `WM_IME_COMPOSITION`; a11y via `accesskit_windows` (UIA); `cx.set_menus`
  only stores menus (no native menu bar) — use gpui-component `AppMenuBar` (drawn in-window).
- **Linux**: not verified (no Linux target or system libraries here). Source shows Wayland and
  X11 backends rendering through wgpu (Vulkan), IME via `text-input-v3` (Wayland) and XIM (X11),
  a11y via `accesskit_unix` (AT-SPI), no native menu bar (same `AppMenuBar` route).
- Manual protocol for Narrator, Orca, IME and platform chrome: `MANUAL-TEST-PROTOCOL.md`.

## Risks

1. **Single-maintainer packaging**: `gpui-pre` and gpui-kit are published by one person;
   mitigated by the git-rev fallback (same code) and by vendoring if needed.
2. **Upstream churn**: weekly breaking renames in GPUI (e.g. `ScrollWheelEvent` → `ScrollEvent`,
   Taffy 0.13 → 0.15 in the last 14 days) and frequent gpui-component API moves; mitigated by
   `=` pins + `ui-kit`.
3. **Accessibility parity is unproven by a human**: tree is good, interaction is not yet
   verified with VoiceOver/Narrator/Orca; table semantics and Tab trap are real defects today.
4. **Linux/Windows unrun**: compile-only evidence on Windows, none on Linux.
5. **HDR viewport coexistence** (spike 1/3 territory): GPUI owns the window's Metal/DX11/wgpu
   surface; layering a separate wgpu HDR surface under/over GPUI chrome is not covered here.

## Reproduce

```sh
cd spikes/gpui-chrome
cargo test                                   # 15 tests
cargo run --release -- --measure-startup     # one startup sample
cargo run -- --dump-ax ax.json               # NSAccessibility tree (macOS)
RC_x86_64_pc_windows_gnu="$PWD/tools/stub-windres.sh" cargo check --target x86_64-pc-windows-gnu --all-targets
python3 -I tools/measure.py costs.json       # costs (needs a release build)
```

Notes: Portly was used for the first build and check, then crashed twice and would not
relaunch; later bounded `cargo` commands ran directly in the foreground (no servers involved).
