# Local patch of tauri-plugin-wdio-webdriver 1.4.0

Upstream crate `tauri-plugin-wdio-webdriver` 1.4.0, checksum
`52c5e97428174a52b7f4357bbc4535fcce52c6a06c8ee7a379502f7cda1b6045`.
That version is still the newest publish on crates.io as of 28 September 2026, and `main`
of <https://github.com/webdriverio/desktop-mobile> has the same gap.

WebdriverIO implements `element.doubleClick()` as one pointer action sequence: move, down,
up, pause 10 ms, down, up. The 1.4.0 actions handler synthesizes a `click` on a primary
release that lands on its press, because a script-created `mousedown`/`mouseup` does not
make the WebView synthesize `click`. It never synthesizes `dblclick`. React's
`onDoubleClick` listens for `dblclick`, so Photo fit/100 % stays on fit under the native
driver. The same gesture works for a real macOS double-click and under ChromeDriver.

This tree keeps the published crate and adds:

- `primary_release_is_double_click`, using the WebDriver action timeline and a 500 ms
  interval at the same viewport point;
- a `dblclick` with `detail: 2` after the second primary click, and `detail: 2` on that
  click as well;
- a move that changes the pointer position cancels the pending first click;
- Android and iOS touch dispatch ignore the extra click/dblclick events so the match stays
  exhaustive. The down/up pair is unchanged. Those targets already omitted `Click`.

Do not edit the Cargo registry copy. The workspace `[patch.crates-io]` entry points here.
The license remains the upstream MIT license in `LICENSE`.
