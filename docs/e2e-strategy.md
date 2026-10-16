# E2E strategy

Atlas separates two complementary E2E suites.

## Browser suite

The browser suite launches Vite and drives Chrome headlessly. It is the fast pull-request gate for:

- Quiet Gallery landmarks;
- Grid/Canvas switching;
- command palette visibility and filtering;
- light/dark theme switching;
- accessibility roles and stable selectors.

It does not prove native IPC, window composition, wgpu surface creation, worker startup or OS integration.

## Native desktop suite

The native suite builds the canonical `infinite-viewer-desktop` Cargo package and its `infinite-viewer` binary through the Tauri CLI with Cargo feature `e2e` and `tests/e2e/tauri.e2e.conf.json`. The compatibility binary `atlas-desktop` remains available without becoming the test default. The feature registers both `tauri-plugin-wdio` and `tauri-plugin-wdio-webdriver`; the dedicated configuration grants their permissions, enables the global Tauri API and builds the frontend in Vite `e2e` mode. In development and unit-test modes, `VITE_INFINITE_VIEWER_E2E=1` is the canonical override and `VITE_ATLAS_E2E=1` remains accepted for compatibility. Production and unknown modes reject both overrides. Production builds select only the default capability and do not register either test plugin.

The `validate:production-frontend` local gate builds the actual frontend twice without replacing `dist`:
production with both overrides enabled, then explicit `e2e` mode with both overrides disabled. It checks
the emitted JavaScript and module inventory: production must omit the bridge, fixture adapters, query
registry, WDIO plugin and global control object; the explicit E2E build must retain its controls.
Both `quality` and `full` profiles include this gate. Its report is written to
`artifacts/validation/production-frontend.json`. This frontend check does not replace verification of
Cargo features, native commands and capabilities in the final application package.

WebdriverIO launches the real binary through the embedded provider and drives WKWebView on macOS or WebView2 on Windows. The test suite uses the Tauri bridge for at least one real IPC assertion, not merely DOM clicks.

macOS UI qualification requires an unlocked interactive session. The native bundle preparation, each
ordinary scenario, each restart phase and explicit foreground activation check the root `IOConsoleLocked`
flag through a bounded read-only `ioreg` call. A locked, unreadable or ambiguous state fails explicitly;
it never becomes a skip, retry or successful qualification. The probe retains only the platform, lock
flag and probe status, without account/session registry data. If the session locks during focus acquisition,
the failure preserves that state alongside AppKit and DOM diagnostics. The harness never unlocks the Mac,
changes sleep/security preferences or extends the focus deadline. Other platforms keep their own native
qualification requirements; the macOS probe does not certify their session availability.

The first smoke contract is deliberately small:

1. process starts;
2. main WebView becomes ready;
3. toolbar, viewport boundary and status area exist;
4. layout and theme actions remain responsive;
5. command palette opens;
6. process exits without a crash.

Later native suites will add worker heartbeat, catalogue fixture import, cached preview display, surface recreation, mixed-DPI window movement and sleep/resume scenarios.

## Selector policy

`data-testid` names describe product landmarks or commands, not DOM structure. StyleX class names, icon SVG paths and localized visible text are not stable selectors.

## Automated accessibility

Browser E2E runs Axe against the React chrome using WCAG A/AA tags. This complements, but does not replace, manual VoiceOver, Narrator and keyboard testing of the virtual GPU viewport.
