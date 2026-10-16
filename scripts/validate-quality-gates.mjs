import { readFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';

const requiredFiles = [
  'clippy.toml',
  '.oxlintrc.json',
  '.taplo.toml',
  'rustfmt.toml',
  'deny.toml',
  '.config/nextest.toml',
  'benchmarks/budgets.json',
  'benchmarks/budgets.schema.json',
  'scripts/validate-local.mjs',
  'scripts/validate-viewer-truth.mjs',
  'scripts/run-local-gates.mjs',
  'scripts/validate-local-automation.mjs',
  'scripts/validate-artifact-safety.mjs',
  'scripts/sanitize-text-artifacts.mjs',
  '.nvmrc',
  '.python-version',
  'requirements-dev.txt',
  'tests/e2e/wdio.browser.conf.ts',
  'tests/e2e/wdio.desktop.conf.ts',
  'tests/e2e/tauri.e2e.conf.json',
];
for (const path of requiredFiles) {
  assert(existsSync(path), `quality artifact is missing: ${path}`);
}

const packageJson = JSON.parse(await readFile('package.json', 'utf8'));
assert(packageJson.engines.node === '^22.18.0', 'the tested Node 22 LTS line must remain explicit');
assert((await readFile('.nvmrc', 'utf8')).trim() === '22', '.nvmrc must select the tested Node major');
assert(
  packageJson.scripts['validate:local'] === 'node scripts/validate-local.mjs',
  'concurrent local validator missing',
);
assert(
  packageJson.scripts['verify:local'] === 'node scripts/run-local-gates.mjs',
  'local gate runner missing',
);
assert(
  packageJson.scripts['validate:local-automation'] === 'node scripts/validate-local-automation.mjs',
  'local automation contract missing',
);
assert(!packageJson.scripts['validate:ci-workflows'], 'deleted hosted workflows must not be validated');
for (const script of [
  'quality:fast',
  'toml:check',
  'quality:rust',
  'quality:deps',
  'audit:frontend',
  'test:e2e:browser',
  'test:e2e:desktop',
  'bench:smoke',
  'bench:ci',
  'bench:corpus',
  'smoke:core',
  'validate:artifact-safety',
  'validate:viewer-truth',
]) {
  assert(typeof packageJson.scripts[script] === 'string', `missing npm script ${script}`);
}

const e2ePackageJson = JSON.parse(await readFile('tests/e2e/package.json', 'utf8'));
const browserRunner = await readFile('tests/e2e/scripts/run-browser-e2e.mjs', 'utf8');
const browserServer = await readFile('tests/e2e/browser-e2e-server.mjs', 'utf8');
assert(
  e2ePackageJson.scripts.test === 'npm run test:unit',
  'the workspace unit gate must not duplicate browser E2E',
);
assert(
  e2ePackageJson.scripts['test:browser'] === 'node scripts/run-browser-e2e.mjs',
  'browser E2E must remain an explicit dedicated gate',
);
assert(
  browserRunner.includes('await startBrowserE2EServer(desktopRoot, requestedPort)') &&
    browserRunner.includes('INFINITE_VIEWER_E2E_PORT: String(server.port)') &&
    browserRunner.includes('server.close()') &&
    browserServer.includes("import { createServer } from 'vite'") &&
    browserServer.includes("server: { host: '127.0.0.1', port, strictPort: true }") &&
    browserServer.includes('await server.listen()') &&
    browserServer.includes('server.httpServer?.address()') &&
    browserServer.includes('await server.close()'),
  'browser E2E must own its Vite server, await its bound port and close it after success or failure',
);
assert(
  browserRunner.includes(
    "const wdioCli = fileURLToPath(new URL('../../../node_modules/@wdio/cli/bin/wdio.js', import.meta.url));",
  ) && /spawn\(\s*process\.execPath,\s*\[wdioCli,/.test(browserRunner),
  'browser E2E must launch the hoisted WDIO CLI directly with Node',
);
assert(
  !browserRunner.includes('shell:') && !browserServer.includes('shell:'),
  'browser E2E spawns must not delegate to a platform shell',
);

const oxlint = JSON.parse(await readFile('.oxlintrc.json', 'utf8'));
assert(oxlint.options.typeAware === true, 'Oxlint type-aware mode must remain enabled');
assert(oxlint.options.maxWarnings === 0, 'Oxlint warnings must remain blocking');
assert(oxlint.rules['typescript/no-floating-promises'], 'floating promises must remain blocked');

const rustLints = await readFile('Cargo.toml', 'utf8');
for (const lint of ['unsafe_code = "forbid"', 'unwrap_used = "deny"', 'todo = "deny"']) {
  assert(rustLints.includes(lint), `missing Rust lint ${lint}`);
}
const dependencyPolicy = await readFile('deny.toml', 'utf8');
assert(
  dependencyPolicy.includes('{ crate = "notify@8.2.0", allow = [ "CC0-1.0" ] }'),
  'the notify CC0 license exception must remain scoped to the exact audited release',
);
const nextest = await readFile('.config/nextest.toml', 'utf8');
assert(nextest.includes('flaky-result = "fail"'), 'flaky Nextest retries must remain failures');
assert(nextest.includes('[profile.ci.junit]'), 'Nextest must emit JUnit evidence');
assert(
  nextest.includes("filter = 'package(infinite-viewer-desktop)'"),
  'Nextest desktop override must target the canonical Cargo package',
);
assert(!nextest.includes('package(atlas-desktop)'), 'Nextest must not target the retired desktop package');

const browserE2e = await readFile('tests/e2e/specs/browser/shell.e2e.ts', 'utf8');
assert(browserE2e.includes('AxeBuilder'), 'browser E2E must retain automated accessibility checks');
assert(browserE2e.includes('wcag2aa'), 'browser E2E must retain WCAG AA coverage');

const stableSelectorFiles = {
  'apps/desktop/src/components/application-frame.tsx': ['atlas-app'],
  'apps/desktop/src/components/application-toolbar.tsx': ['atlas-toolbar', 'command-palette-trigger'],
  'apps/desktop/src/components/viewer-options-menu.tsx': [
    'viewer-options-trigger',
    'viewer-options-menu',
    'theme-toggle',
    'interface-mode-toggle',
    'camera-reset',
  ],
  'apps/desktop/src/components/layout-switcher.tsx': ['layout-grid', 'layout-canvas', 'layout-focus'],
  'apps/desktop/src/components/focus-navigate-controls.tsx': [
    'focus-navigate-previous',
    'focus-navigate-next',
  ],
  'apps/desktop/src/components/diagnostic-console.tsx': [
    'atlas-diagnostic-console',
    'diagnostic-displayed-preview',
    'diagnostic-console-copy',
  ],
  'apps/desktop/src/components/application-status-bar.tsx': [
    'atlas-status',
    'media-worker-health',
    'renderer-backend',
    'renderer-cpu',
  ],
  'apps/desktop/src/components/viewport-region.tsx': ['atlas-viewport'],
};
const stableSelectorSources = await Promise.all(
  Object.keys(stableSelectorFiles).map(async (path) => [path, await readFile(path, 'utf8')]),
);
for (const [path, source] of stableSelectorSources) {
  for (const selector of stableSelectorFiles[path]) {
    assert(
      source.includes(`data-testid="${selector}"`),
      `stable E2E selector missing: ${selector} in ${path}`,
    );
  }
}

const desktopCargo = await readFile('apps/desktop/src-tauri/Cargo.toml', 'utf8');
const desktopRust = await readFile('apps/desktop/src-tauri/src/lib.rs', 'utf8');
assert(
  desktopCargo.includes('dep:tauri-plugin-wdio') && desktopCargo.includes('dep:tauri-plugin-wdio-webdriver'),
  'test-only Tauri plugins missing',
);
assert(desktopRust.includes('#[cfg(feature = "e2e")]'), 'WebDriver plugins must remain feature-gated');
assert(desktopRust.includes('tauri_plugin_wdio::init()'), 'WDIO bridge plugin missing');
assert(desktopRust.includes('tauri_plugin_wdio_webdriver::init()'), 'embedded WebDriver plugin missing');
const e2eConfig = await readFile('tests/e2e/tauri.e2e.conf.json', 'utf8');
assert(e2eConfig.includes('wdio:default'), 'WDIO E2E permission missing');
assert(e2eConfig.includes('wdio-webdriver:default'), 'embedded WebDriver E2E permission missing');
const productionConfig = await readFile('apps/desktop/src-tauri/tauri.conf.json', 'utf8');
assert(
  !productionConfig.includes('wdio:default'),
  'production Tauri config must not enable WDIO permissions',
);
const localValidator = await readFile('scripts/validate-local.mjs', 'utf8');
assert(localValidator.includes('sanitizeOutput'), 'local validation artifacts must sanitize host paths');
assert(
  localValidator.includes("['viewer-truth', 'node', ['scripts/validate-viewer-truth.mjs']]"),
  'Viewer truth must remain part of the fast local validator',
);
const frontendEntry = await readFile('apps/desktop/src/main.tsx', 'utf8');
assert(
  frontendEntry.includes('isE2EMode') && frontendEntry.includes("import('@wdio/tauri-plugin')"),
  'test-only frontend WDIO gate missing',
);

console.log(
  'Quality gates validated: Rust linting, Nextest/JUnit, E2E selectors, test-only WebDriver, smoke and percentile budgets.',
);

function assert(condition, message) {
  if (!condition) throw new Error(message);
}
