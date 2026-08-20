import { readdir, readFile } from 'node:fs/promises';
import { extname, join } from 'node:path';

const paths = {
  rootPackage: 'package.json',
  desktopPackage: 'apps/desktop/package.json',
  desktopManifest: 'apps/desktop/src-tauri/Cargo.toml',
  canonicalDesktopBinary: 'apps/desktop/src-tauri/src/bin/infinite-viewer.rs',
  contractsPackage: 'packages/contracts/package.json',
  uiPackage: 'packages/ui/package.json',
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
  capability: 'apps/desktop/src-tauri/capabilities/default.json',
  budgetSchema: 'benchmarks/budgets.schema.json',
  reportSchema: 'benchmarks/report.schema.json',
  benchmarkSummary: 'scripts/write-benchmark-summary.mjs',
  scaffoldValidator: 'scripts/validate-scaffold.mjs',
  contributing: 'CONTRIBUTING.md',
  renderer: 'crates/renderer-wgpu/src/lib.rs',
  rendererAtlas: 'crates/renderer-wgpu/src/atlas.rs',
  app: 'apps/desktop/src/app.tsx',
  viewport: 'apps/desktop/src/components/viewport-region.tsx',
  status: 'apps/desktop/src/components/application-status-bar.tsx',
  desktopE2EConfig: 'tests/e2e/wdio.desktop.conf.ts',
  workstationE2EConfig: 'tests/e2e/wdio.workstation.conf.ts',
  workstationE2ESpec: 'tests/e2e/specs/workstation/native-pan-zoom.workstation.e2e.ts',
  benchmarkCli: 'crates/atlas-bench/src/main.rs',
  scanner: 'crates/library-scanner/src/lib.rs',
  localGates: 'scripts/run-local-gates.mjs',
  inventory: 'docs/viewer-rebranding-inventory.md',
};

const entries = Object.fromEntries(
  await Promise.all(Object.entries(paths).map(async ([key, path]) => [key, await readFile(path, 'utf8')])),
);
const json = Object.fromEntries(
  ['rootPackage', 'desktopPackage', 'contractsPackage', 'uiPackage', 'tauriConfig', 'tauriE2EConfig'].map(
    (key) => [key, JSON.parse(entries[key])],
  ),
);

requireEqual(json.rootPackage.name, 'infinite-viewer', 'root package identity');
requireEqual(json.tauriConfig.productName, 'Infinite Viewer', 'Tauri product name');
requireEqual(json.tauriConfig.identifier, 'fr.jlgwocfr.infinite-viewer', 'Tauri production identifier');
requireEqual(json.tauriConfig.app?.windows?.[0]?.title, 'Infinite Viewer', 'Tauri main-window title');
requireEqual(json.tauriE2EConfig.identifier, 'fr.jlgwocfr.infinite-viewer.e2e', 'Tauri E2E identifier');
requireIncludes(entries.html, '<title>Infinite Viewer</title>', paths.html);

requireEqual(json.desktopPackage.name, '@atlas/desktop', 'transitional desktop workspace');
requireEqual(json.contractsPackage.name, '@atlas/contracts', 'transitional contracts workspace');
requireEqual(json.uiPackage.name, '@atlas/ui', 'transitional UI workspace');
requireIncludes(entries.desktopManifest, 'default-run = "infinite-viewer"', paths.desktopManifest);
requireIncludes(entries.canonicalDesktopBinary, 'atlas_desktop_lib::run()', paths.canonicalDesktopBinary);
requireIncludes(entries.localGates, 'target/debug/infinite-viewer.exe', paths.localGates);

for (const key of ['desktopE2EConfig', 'workstationE2EConfig']) {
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
for (const key of ['benchmarkCli', 'scanner', 'localGates', 'workstationE2EConfig', 'workstationE2ESpec']) {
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

requireIncludes(entries.app, 'data-testid="atlas-app"', paths.app);
requireIncludes(entries.viewport, 'data-testid="atlas-viewport"', paths.viewport);
requireIncludes(entries.status, 'data-testid="atlas-status"', paths.status);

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

for (const key of ['libraryCommands', 'previewCache', 'viewportHost', 'windowsOverlay']) {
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
  '## Noms transitoires à migrer avec compatibilité',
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
  for (const [index, line] of source.split(/\r?\n/u).entries()) {
    if (line.includes('Atlas') && !line.includes('AtlasTooltipProvider')) {
      throw new Error(
        `${file}:${index + 1} introduces Atlas into the frontend outside the inventoried symbol`,
      );
    }
  }
}

console.log(
  'Viewer rebranding inventory validated: Infinite Viewer is public; runtime aliases stay transitional; texture-atlas names stay technical.',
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
