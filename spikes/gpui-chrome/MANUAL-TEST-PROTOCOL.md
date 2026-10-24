# Manual screen-reader and IME protocol (macOS, Windows, Linux)

What the agent could not do on this machine: drive VoiceOver, type through a real OS input
method, or run on Windows/Linux. These steps close those gaps. Record each step as
pass / fail / note, with the OS build, screen-reader version and the spike git SHA.

Build once per OS from `spikes/gpui-chrome`:

```sh
cargo build --release
./target/release/gpui-chrome-spike        # Windows: target\release\gpui-chrome-spike.exe
```

macOS only, no human needed, for a before/after diff of the tree VoiceOver reads:

```sh
./target/release/gpui-chrome-spike --dump-ax ax.json
```

## A. Screen reader (VoiceOver ⌘F5, Narrator Ctrl+Win+Enter, Orca Super+Alt+S)

| # | Step | Expected (DOM-parity bar) |
|---|------|---------------------------|
| A1 | Launch, start the screen reader | Window title "Infinite Viewer — spike GPUI" announced |
| A2 | VO+U (rotor) / Narrator Caps+F7 / Orca Insert+F7 → landmarks | "Sources" (navigation), "Inspecteur" (complementary), toolbar, status |
| A3 | Tab from launch, 8 times | Sidebar toggle (toggle, on) → search field (edit, placeholder read) → palette button → theme button → inspector toggle → table → … must reach inspector "Nom" |
| A4 | In the sources tree: VO arrows / arrow keys | "Bibliothèque, row 1 of 12, expanded/collapsed, level 1"; Left collapses, announced |
| A5 | Focus the table, Down ×3 | Each move announces the row content ("IMG_000001.jpeg, JPEG, …") and "selected"; row count 100 000 announced once |
| A6 | ⌘K / Ctrl+K palette, type "bascthm" | Dialog announced; result count or first result read; Enter runs it; focus returns to where it was |
| A7 | Right-click / Shift+F10 on a row | Context menu announced as menu with 4 items; Esc returns focus to the row |
| A8 | Inspector: Favori switch, Grille switch, sliders, profile select | Switch on/off state, slider value changes with VO+arrows / arrow keys, popup announced with its label "Profil colorimétrique" |
| A9 | ⌘R rename dialog | Modal announced with title, field value read, Esc cancels, focus restored to table |
| A10 | Toggle theme (⇧⌘L) | No spurious announcements; focus unchanged |
| A11 | VO "click" on a toolbar button (VO+Space) / Narrator Caps+Enter | Triggers the action (AccessKit `Click`) |

Known failures found by the in-process probe (expect these to fail until fixed):
A3 (Tab trapped in table), A5 (rows unlabeled, no table container, no selection state),
A8 (select has no label), static text other than `text!` nodes not read.

## B. Text input

| # | Step | Expected |
|---|------|----------|
| B1 | Inspector "Note", US/ABC layout, Option+E then E | `é` (dead key shows marked `´` first) |
| B2 | French AZERTY, `^` then `e` | `ê` |
| B3 | Japanese Romaji: type `nihon`, Space, Enter | Marked kana underlined in place, candidate window next to the caret, commits `日本` |
| B4 | Same in the palette search and the rename dialog | Same; Enter while composing must not run the command / confirm the dialog |
| B5 | Windows: Microsoft IME (Japanese); Linux: IBus/Fcitx5 + Mozc on Wayland and X11 | As B3; candidate window position correct at 100 % and 200 % scale |
| B6 | Emoji picker (⌃⌘Space / Win+.) | Inserts the emoji |

## C. Platform chrome

| # | Step | Expected |
|---|------|----------|
| C1 | macOS: menu bar shows Infinite Viewer / Fichier / Présentation / Aller / Aide | Items run their actions, shortcuts shown |
| C2 | Windows/Linux: no native menu bar from `cx.set_menus` | Needs gpui-component `AppMenuBar` (drawn, in-window); check it is reachable with F10/Alt |
| C3 | Light/dark switch while system appearance is the other mode | Content follows the app theme; macOS title bar does not (see REPORT) |
| C4 | Linux: run on Wayland and X11 sessions; Windows: DX11 on an Intel iGPU VM | Window opens, text crisp, resize smooth |
