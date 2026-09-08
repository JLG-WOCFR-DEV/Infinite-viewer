import { readdir, readFile } from 'node:fs/promises';
import { extname, join } from 'node:path';

const paths = {
  rootPackage: 'package.json',
  desktopPackage: 'apps/desktop/package.json',
  e2ePackage: 'tests/e2e/package.json',
  desktopManifest: 'apps/desktop/src-tauri/Cargo.toml',
  canonicalDesktopBinary: 'apps/desktop/src-tauri/src/bin/infinite-viewer.rs',
  contractsPackage: 'packages/contracts/package.json',
  uiPackage: 'packages/ui/package.json',
  uiIndex: 'packages/ui/src/index.ts',
  uiTokens: 'packages/ui/src/tokens.stylex.ts',
  uiTooltipProvider: 'packages/ui/src/tooltip-provider.tsx',
  tauriConfig: 'apps/desktop/src-tauri/tauri.conf.json',
  tauriE2EConfig: 'tests/e2e/tauri.e2e.conf.json',
  html: 'apps/desktop/index.html',
  main: 'apps/desktop/src/main.tsx',
  libraryCommands: 'apps/desktop/src-tauri/src/library_commands.rs',
  catalogMigration: 'apps/desktop/src-tauri/src/catalog_migration.rs',
  previewCache: 'apps/desktop/src-tauri/src/preview_cache.rs',
  mediaHost: 'apps/desktop/src-tauri/src/media_worker_host.rs',
  mediaWorkerManifest: 'crates/media-worker/Cargo.toml',
  canonicalMediaWorkerBinary: 'crates/media-worker/src/bin/infinite-viewer-media-worker.rs',
  viewportHost: 'apps/desktop/src-tauri/src/viewport_host.rs',
  windowsOverlay: 'apps/desktop/src-tauri/src/windows_viewport_overlay.rs',
  linuxOverlay: 'apps/desktop/src-tauri/src/linux_viewport_overlay.rs',
  capability: 'apps/desktop/src-tauri/capabilities/default.json',
  budgetSchema: 'benchmarks/budgets.schema.json',
  reportSchema: 'benchmarks/report.schema.json',
  benchmarkSummary: 'scripts/write-benchmark-summary.mjs',
  scaffoldValidator: 'scripts/validate-scaffold.mjs',
  contributing: 'CONTRIBUTING.md',
  renderer: 'crates/renderer-wgpu/src/lib.rs',
  rendererAtlas: 'crates/renderer-wgpu/src/atlas.rs',
  app: 'apps/desktop/src/app.tsx',
  applicationFrame: 'apps/desktop/src/components/application-frame.tsx',
  viewport: 'apps/desktop/src/components/viewport-region.tsx',
  status: 'apps/desktop/src/components/application-status-bar.tsx',
  desktopE2EConfig: 'tests/e2e/wdio.desktop.conf.ts',
  workstationE2EConfig: 'tests/e2e/wdio.workstation.conf.ts',
  workstationE2ESpec: 'tests/e2e/specs/workstation/native-pan-zoom.workstation.e2e.ts',
  processBenchmarkConfig: 'tests/e2e/wdio.process-benchmark.conf.ts',
  processBenchmarkSpec: 'tests/e2e/specs/workstation/native-process.workstation.e2e.ts',
  benchmarkCli: 'crates/atlas-bench/src/main.rs',
  scanner: 'crates/library-scanner/src/lib.rs',
  localGates: 'scripts/run-local-gates.mjs',
  inventory: 'docs/viewer-rebranding-inventory.md',
};

const entries = Object.fromEntries(
  await Promise.all(Object.entries(paths).map(async ([key, path]) => [key, await readFile(path, 'utf8')])),
);
const json = Object.fromEntries(
  [
    'rootPackage',
    'desktopPackage',
    'e2ePackage',
    'contractsPackage',
    'uiPackage',
    'tauriConfig',
    'tauriE2EConfig',
  ].map((key) => [key, JSON.parse(entries[key])]),
);

requireEqual(json.rootPackage.name, 'infinite-viewer', 'root package identity');
requireEqual(json.tauriConfig.productName, 'Infinite Viewer', 'Tauri product name');
requireEqual(json.tauriConfig.identifier, 'fr.jlgwocfr.infinite-viewer', 'Tauri production identifier');
requireEqual(json.tauriConfig.app?.windows?.[0]?.title, 'Infinite Viewer', 'Tauri main-window title');
requireEqual(json.tauriE2EConfig.identifier, 'fr.jlgwocfr.infinite-viewer.e2e', 'Tauri E2E identifier');
requireIncludes(entries.html, '<title>Infinite Viewer</title>', paths.html);

requireEqual(json.desktopPackage.name, '@infinite-viewer/desktop', 'canonical desktop workspace');
requireEqual(json.e2ePackage.name, '@infinite-viewer/e2e', 'canonical E2E workspace');
requireEqual(json.contractsPackage.name, '@infinite-viewer/contracts', 'canonical contracts workspace');
requireEqual(json.uiPackage.name, '@infinite-viewer/ui', 'canonical UI workspace');
requireIncludes(entries.rootPackage, '@infinite-viewer/desktop', paths.rootPackage);
requireExcludes(entries.rootPackage, '@atlas/', paths.rootPackage);
requireIncludes(entries.desktopManifest, 'name = "infinite-viewer-desktop"', paths.desktopManifest);
requireIncludes(entries.desktopManifest, 'default-run = "infinite-viewer"', paths.desktopManifest);
requireIncludes(entries.canonicalDesktopBinary, 'atlas_desktop_lib::run()', paths.canonicalDesktopBinary);
requireIncludes(entries.localGates, 'target/debug/infinite-viewer.exe', paths.localGates);

const canonicalRustPackages = {
  'apps/desktop/src-tauri/Cargo.toml': 'infinite-viewer-desktop',
  'crates/accessibility-bridge/Cargo.toml': 'infinite-viewer-accessibility-bridge',
  'crates/atlas-app/Cargo.toml': 'infinite-viewer-app',
  'crates/atlas-bench/Cargo.toml': 'infinite-viewer-bench',
  'crates/cache-store/Cargo.toml': 'infinite-viewer-cache-store',
  'crates/catalog-store/Cargo.toml': 'infinite-viewer-catalog-store',
  'crates/geometry-core/Cargo.toml': 'infinite-viewer-geometry-core',
  'crates/library-scanner/Cargo.toml': 'infinite-viewer-library-scanner',
  'crates/media-protocol/Cargo.toml': 'infinite-viewer-media-protocol',
  'crates/media-worker/Cargo.toml': 'infinite-viewer-media-worker',
  'crates/native-file-id/Cargo.toml': 'infinite-viewer-native-file-id',
  'crates/native-path-key/Cargo.toml': 'infinite-viewer-native-path-key',
  'crates/platform-integration/Cargo.toml': 'infinite-viewer-platform-integration',
  'crates/reconciliation-core/Cargo.toml': 'infinite-viewer-reconciliation-core',
  'crates/rename-core/Cargo.toml': 'infinite-viewer-rename-core',
  'crates/rename-fs/Cargo.toml': 'infinite-viewer-rename-fs',
  'crates/rename-runtime/Cargo.toml': 'infinite-viewer-rename-runtime',
  'crates/renderer-wgpu/Cargo.toml': 'infinite-viewer-renderer-wgpu',
  'crates/viewport-engine/Cargo.toml': 'infinite-viewer-viewport-engine',
  'crates/viewer-session/Cargo.toml': 'infinite-viewer-viewer-session',
};
await Promise.all(
  Object.entries(canonicalRustPackages).map(async ([manifest, packageName]) => {
    const source = await readFile(manifest, 'utf8');
    requireMatch(source, new RegExp(`^\\[package\\]\\r?\\nname = "${packageName}"$`, 'mu'), manifest);
  }),
);

for (const key of ['desktopE2EConfig', 'workstationE2EConfig', 'processBenchmarkConfig']) {
  requirePrecedes(entries[key], 'INFINITE_VIEWER_E2E_BINARY', 'ATLAS_E2E_BINARY', paths[key]);
}
requirePrecedes(entries.main, 'VITE_INFINITE_VIEWER_E2E', 'VITE_ATLAS_E2E', paths.main);
requireIncludes(
  entries.catalogMigration,
  'CANONICAL_DATABASE_NAME: &str = "infinite-viewer.sqlite3"',
  paths.catalogMigration,
);
requireIncludes(
  entries.catalogMigration,
  'LEGACY_DATABASE_NAME: &str = "atlas.sqlite3"',
  paths.catalogMigration,
);
requireIncludes(entries.libraryCommands, 'canonical_catalog_path', paths.libraryCommands);
requirePrecedes(
  entries.mediaHost,
  'INFINITE_VIEWER_MEDIA_WORKER_PATH',
  'ATLAS_MEDIA_WORKER_PATH',
  paths.mediaHost,
);
requireIncludes(entries.mediaHost, 'env::temp_dir().join("infinite-viewer")', paths.mediaHost);
for (const key of [
  'benchmarkCli',
  'scanner',
  'localGates',
  'workstationE2EConfig',
  'workstationE2ESpec',
  'processBenchmarkConfig',
  'processBenchmarkSpec',
]) {
  requirePrecedes(entries[key], 'INFINITE_VIEWER_BENCH_MACHINE', 'ATLAS_BENCH_MACHINE', paths[key]);
}
for (const key of ['workstationE2EConfig', 'workstationE2ESpec']) {
  requirePrecedes(
    entries[key],
    'INFINITE_VIEWER_WORKSTATION_BENCH_OUTPUT',
    'ATLAS_WORKSTATION_BENCH_OUTPUT',
    paths[key],
  );
}
for (const key of ['processBenchmarkConfig', 'processBenchmarkSpec']) {
  requirePrecedes(
    entries[key],
    'INFINITE_VIEWER_PROCESS_BENCH_OUTPUT',
    'ATLAS_PROCESS_BENCH_OUTPUT',
    paths[key],
  );
}
requirePrecedes(
  entries.scanner,
  'INFINITE_VIEWER_SCAN_SPOOL_BENCH_OUTPUT',
  'ATLAS_SCAN_SPOOL_BENCH_OUTPUT',
  paths.scanner,
);
requireIncludes(entries.mediaHost, '"atlas-media-worker.exe"', paths.mediaHost);
requireIncludes(entries.mediaHost, '"atlas-media-worker"', paths.mediaHost);
requireIncludes(
  entries.mediaWorkerManifest,
  'name = "infinite-viewer-media-worker"',
  paths.mediaWorkerManifest,
);
requireIncludes(
  entries.mediaWorkerManifest,
  'default-run = "infinite-viewer-media-worker"',
  paths.mediaWorkerManifest,
);
requireIncludes(entries.canonicalMediaWorkerBinary, 'run_cli', paths.canonicalMediaWorkerBinary);
requirePrecedes(
  entries.mediaHost,
  '"infinite-viewer-media-worker.exe"',
  '"atlas-media-worker.exe"',
  paths.mediaHost,
);
requirePrecedes(entries.mediaHost, '"infinite-viewer-media-worker"', '"atlas-media-worker"', paths.mediaHost);

requireIncludes(entries.applicationFrame, 'data-testid="atlas-app"', paths.applicationFrame);
requireIncludes(entries.viewport, 'data-testid="atlas-viewport"', paths.viewport);
requireIncludes(entries.status, 'data-testid="atlas-status"', paths.status);
requireIncludes(entries.uiIndex, 'ViewerTooltipProvider', paths.uiIndex);
requireIncludes(entries.uiTokens, 'viewerTokens', paths.uiTokens);
requireIncludes(entries.uiTokens, 'viewerLightTheme', paths.uiTokens);
requireIncludes(entries.uiTooltipProvider, 'ViewerTooltipProvider', paths.uiTooltipProvider);
for (const key of ['uiIndex', 'uiTokens', 'uiTooltipProvider']) {
  requireExcludes(entries[key], 'AtlasTooltipProvider', paths[key]);
  requireExcludes(entries[key], 'atlasTokens', paths[key]);
  requireExcludes(entries[key], 'atlasLightTheme', paths[key]);
}

for (const technicalName of [
  'ATLAS_PAGE_SIZE',
  'ATLAS_PADDING',
  'ATLAS_MAX_PAGES',
  'DynamicAtlasAllocator',
]) {
  requireIncludes(entries.renderer, technicalName, paths.renderer);
}
requireIncludes(entries.rendererAtlas, 'pub struct AtlasAllocation', paths.rendererAtlas);
requireIncludes(entries.rendererAtlas, 'pub struct DynamicAtlasAllocator', paths.rendererAtlas);

for (const key of ['libraryCommands', 'previewCache', 'viewportHost', 'windowsOverlay', 'linuxOverlay']) {
  requireIncludes(entries[key], 'Infinite Viewer', paths[key]);
  requireExcludes(entries[key], 'Atlas ', paths[key]);
}
for (const key of [
  'capability',
  'budgetSchema',
  'reportSchema',
  'benchmarkSummary',
  'scaffoldValidator',
  'contributing',
]) {
  requireIncludes(entries[key], 'Infinite Viewer', paths[key]);
}

for (const heading of [
  '## Identité produit déjà canonique',
  '## Identités migrées et compatibilités conservées',
  '## Identité persistée : migration obligatoire',
  '## Noms à ne pas rebrander',
  '## Ordre B11',
]) {
  requireIncludes(entries.inventory, heading, paths.inventory);
}

const frontendFiles = await sourceFiles('apps/desktop/src');
const frontendSources = await Promise.all(
  frontendFiles.map(async (file) => ({ file, source: await readFile(file, 'utf8') })),
);
for (const { file, source } of frontendSources) {
  if (source.includes('@atlas/')) {
    throw new Error(`${file} still imports a transitional npm workspace`);
  }
  for (const [index, line] of source.split(/\r?\n/u).entries()) {
    if (line.includes('Atlas')) {
      throw new Error(
        `${file}:${index + 1} introduces Atlas into the frontend outside the inventoried symbol`,
      );
    }
  }
}

console.log(
  'Viewer rebranding inventory validated: npm/Rust packages are canonical; runtime aliases stay compatible; texture-atlas names stay technical.',
);

async function sourceFiles(directory) {
  const directoryEntries = await readdir(directory, { withFileTypes: true });
  const files = await Promise.all(
    directoryEntries.map(async (entry) => {
      const path = join(directory, entry.name);
      if (entry.isDirectory()) return sourceFiles(path);
      if (
        ['.ts', '.tsx'].includes(extname(entry.name)) &&
        !entry.name.endsWith('.test.ts') &&
        !entry.name.endsWith('.test.tsx')
      ) {
        return [path];
      }
      return [];
    }),
  );
  return files.flat();
}

function requireEqual(actual, expected, label) {
  if (actual !== expected) {
    throw new Error(`${label} must be ${JSON.stringify(expected)}, received ${JSON.stringify(actual)}`);
  }
}

function requireIncludes(text, expected, label) {
  if (!text.includes(expected)) throw new Error(`${label} is missing ${JSON.stringify(expected)}`);
}

function requireMatch(text, expected, label) {
  if (!expected.test(text)) throw new Error(`${label} does not match ${String(expected)}`);
}

function requireExcludes(text, forbidden, label) {
  if (text.includes(forbidden)) throw new Error(`${label} still contains ${JSON.stringify(forbidden)}`);
}

function requirePrecedes(text, primary, fallback, label) {
  const primaryIndex = text.indexOf(primary);
  const fallbackIndex = text.indexOf(fallback);
  if (primaryIndex < 0 || fallbackIndex < 0 || primaryIndex >= fallbackIndex) {
    throw new Error(`${label} must read ${primary} before compatibility alias ${fallback}`);
  }
}
