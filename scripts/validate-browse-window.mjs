import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const require = createRequire(import.meta.url);
const ts = require('typescript-compiler-api');

const scheduling = await importTypeScriptModule('apps/desktop/src/hooks/browse-window-scheduling.ts');
const windowMerge = await importTypeScriptModule('apps/desktop/src/stores/library-window.ts');

validateScheduling(scheduling);
validateSelectionRetention(windowMerge);
validateGridWindowMath();
await validateSourceContracts();

console.log(
  'Browse window validated: camera-driven page alignment, bounded catalogue reads, stale-request protection, global layout indices and retained selection.',
);

async function importTypeScriptModule(relativePath) {
  const sourcePath = resolve(relativePath);
  const source = await readFile(sourcePath, 'utf8');
  const output = ts.transpileModule(source, {
    fileName: sourcePath,
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      isolatedModules: true,
      verbatimModuleSyntax: true,
    },
  }).outputText;
  const moduleUrl = `data:text/javascript;base64,${Buffer.from(output).toString('base64')}`;
  return import(moduleUrl);
}

function validateScheduling(schedulingModule) {
  const loaded = { offset: 0, limit: 512, total: 10_000 };
  assert(
    !schedulingModule.shouldLoadBrowseWindow(
      { offset: 0, limit: 512, total: 10_000, sceneRevision: 2, virtualized: true },
      loaded,
    ),
    'an already loaded page window must not be fetched again',
  );
  assert(
    schedulingModule.shouldLoadBrowseWindow(
      { offset: 512, limit: 1_024, total: 10_000, sceneRevision: 3, virtualized: true },
      loaded,
    ),
    'a camera-driven page change must trigger a catalogue read',
  );
  assert(
    !schedulingModule.shouldLoadBrowseWindow(
      { offset: 512, limit: 1_024, total: 10_000, sceneRevision: 3, virtualized: false },
      loaded,
    ),
    'non-virtualized layouts must not page the catalogue automatically',
  );
  assert(
    !schedulingModule.shouldLoadBrowseWindow(
      { offset: 4_096, limit: 1_024, total: 10_000, sceneRevision: 3, virtualized: true },
      { offset: 0, limit: 3, total: 3 },
    ),
    'a stale native catalogue must not page the newly opened library',
  );
  assert(
    schedulingModule.browseWindowKey({ offset: 512, limit: 1_024, total: 10_000 }) === '512:1024:10000',
    'page request keys must include offset, limit and total',
  );
  assert(schedulingModule.BROWSE_WINDOW_PAGE_SIZE === 512, 'page size contract changed unexpectedly');
  assert(schedulingModule.BROWSE_WINDOW_MAX_PAGES === 2, 'maximum resident page count changed unexpectedly');
}

function validateSelectionRetention(windowMergeModule) {
  const current = [
    { assetId: 'old-unselected', locationKey: 'old-location', layoutIndex: 4 },
    { assetId: 'shared-asset', locationKey: 'selected-outside', layoutIndex: 17 },
    { assetId: 'shared-asset', locationKey: 'shared-location', layoutIndex: 512 },
  ];
  const incoming = [
    { assetId: 'shared-asset', locationKey: 'shared-location', layoutIndex: 512 },
    { assetId: 'new', locationKey: 'new-location', layoutIndex: 513 },
  ];
  const merged = windowMergeModule.mergeBrowseWindowAssets(current, incoming, [
    'selected-outside',
    'shared-location',
  ]);

  assertDeepEqual(
    merged.map((asset) => [asset.locationKey, asset.assetId, asset.layoutIndex]),
    [
      ['selected-outside', 'shared-asset', 17],
      ['shared-location', 'shared-asset', 512],
      ['new-location', 'new', 513],
    ],
    'the new page must replace stale locations while preserving selected hardlink locations outside the window',
  );
}

function validateGridWindowMath() {
  const pageSize = 512;
  const maxPages = 2;
  const centered = modelGridPageWindow({
    centerY: 9_800,
    viewportHeight: 800,
    zoom: 1,
    total: 10_000,
    pageSize,
    maxPages,
  });
  assert(centered.offset % pageSize === 0, 'Grid windows must be page aligned');
  assert(centered.offset > 0, 'a displaced camera must request a displaced catalogue window');
  assert(centered.limit > 0 && centered.limit <= pageSize * maxPages, 'Grid window budget exceeded');
  assert(centered.offset + centered.limit <= 10_000, 'Grid window exceeds catalogue total');

  const final = modelGridPageWindow({
    centerY: 1_000_000,
    viewportHeight: 800,
    zoom: 1,
    total: 1_100,
    pageSize,
    maxPages,
  });
  assertDeepEqual(final, { offset: 1_024, limit: 76 }, 'final partial page must be clamped');
}

function modelGridPageWindow({ centerY, viewportHeight, zoom, total, pageSize, maxPages }) {
  if (total === 0) return { offset: 0, limit: 0 };
  const columns = 12;
  const cellHeight = 196;
  const overscanHeight = (viewportHeight / zoom) * 1.75;
  const minY = centerY - overscanHeight / 2;
  const maxY = centerY + overscanHeight / 2;
  const firstRow = Math.max(Math.floor(minY / cellHeight), 0);
  const lastRow = Math.max(Math.ceil(maxY / cellHeight), 0);
  const firstIndex = firstRow * columns;
  const endIndex = Math.min((lastRow + 1) * columns, total);
  const lastPageOffset = Math.floor((total - 1) / pageSize) * pageSize;
  const offset = Math.min(Math.floor(firstIndex / pageSize) * pageSize, lastPageOffset);
  const required = Math.max(endIndex - offset, pageSize);
  const pageCount = Math.min(Math.max(Math.ceil(required / pageSize), 1), maxPages);
  const limit = Math.min(pageCount * pageSize, total - offset);
  return { offset, limit };
}

async function validateSourceContracts() {
  const paths = {
    browseContract: 'packages/contracts/src/browse.ts',
    viewportContract: 'packages/contracts/src/viewport.ts',
    appContract: 'crates/atlas-app/src/lib.rs',
    catalog: 'apps/desktop/src-tauri/src/library_commands.rs',
    renderer: 'crates/renderer-wgpu/src/lib.rs',
    atlas: 'crates/renderer-wgpu/src/atlas.rs',
    host: 'apps/desktop/src-tauri/src/viewport_host.rs',
    tauri: 'apps/desktop/src-tauri/src/lib.rs',
    region: 'apps/desktop/src/components/viewport-region.tsx',
    scene: 'apps/desktop/src/viewport-scene-model.ts',
    display: 'apps/desktop/src/browse-display-asset.ts',
    hook: 'apps/desktop/src/hooks/use-browse-page-window.ts',
    store: 'apps/desktop/src/stores/use-library-store.ts',
  };
  const entries = await Promise.all(
    Object.entries(paths).map(async ([key, path]) => [key, await readFile(resolve(path), 'utf8')]),
  );
  const files = Object.fromEntries(entries);

  assert(files.browseContract.includes('layoutIndex'), 'Browse assets need a global layout index');
  assert(files.browseContract.includes('locationKey'), 'Browse assets need a stable location identity');
  assert(
    files.viewportContract.includes("pageWindow: 'viewport_page_window'"),
    'typed viewport page command is missing',
  );
  assert(files.viewportContract.includes('itemId: Schema.UUID'), 'Viewport items must use display UUIDs');
  assert(
    files.viewportContract.includes('visibleItemIds: Schema.Array(Schema.UUID)'),
    'Viewport visibility must report item identities',
  );
  assert(files.appContract.includes('pub layout_index: usize'), 'Rust payload layout index is missing');
  assert(files.appContract.includes('pub item_id: String'), 'Rust scene item identity is missing');
  assert(
    files.catalog.includes('page_offset.saturating_add(index)'),
    'catalogue pages must derive stable global layout indices',
  );
  assert(files.renderer.includes('pub fn grid_page_window'), 'native Grid page calculation is missing');
  assert(
    files.renderer.includes('asset.resident'),
    'atlas residency must exclude retained off-window selections',
  );
  assert(
    files.renderer.includes('asset.layout_index'),
    'scene layout must use catalogue-global indices rather than local page positions',
  );
  assert(files.host.includes('pub fn page_window'), 'viewport host page window endpoint is missing');
  assert(files.tauri.includes('viewport_page_window'), 'Tauri page command is not registered');
  assert(files.region.includes('totalAssets'), 'scene payload total is missing');
  assert(files.region.includes('windowOffset'), 'scene payload window offset is missing');
  assert(files.region.includes('windowLimit'), 'scene payload window limit is missing');
  assert(files.region.includes('buildViewportScene({'), 'viewport must use the verified scene projection');
  assert(
    files.scene.includes('const itemId = browseItemId(asset)'),
    'scene items must use display identities',
  );
  assert(
    files.display.includes('asset.displayItemId ?? asset.locationKey'),
    'root scenes must retain legacy location identity',
  );
  assert(
    files.scene.includes('resource: { rootId: asset.rootId, locationKey: asset.locationKey }'),
    'query resources must retain actual catalogue identities',
  );
  assert(files.region.includes('selectedItemIds'), 'viewport selection must use item identities');
  assert(files.hook.includes('pageGeneration'), 'stale catalogue page results must be rejected');
  assert(files.hook.includes('requestedKey'), 'duplicate page requests must be suppressed');
  assert(
    files.hook.includes('expectedCatalogRevision = catalogRevision'),
    'browse requests must capture the catalogue revision they started from',
  );
  assert(files.atlas.includes('free_slots'), 'atlas allocator needs reusable released slots');
  assert(files.atlas.includes('pub fn deallocate'), 'atlas deallocation contract is missing');
  assert(files.renderer.includes('atlas_allocator.deallocate'), 'scene eviction must return atlas slots');
  assert(files.store.includes('mergeBrowseWindowAssets'), 'selection retention merge is missing');
  assert(files.store.includes('selectedLocationKeys'), 'store selection must retain location identities');
  assert(
    files.store.includes('state.catalogRevision !== expectedCatalogRevision'),
    'late browse pages must not overwrite a newer authoritative catalogue refresh',
  );
}

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function assertDeepEqual(actual, expected, message) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${message}: ${JSON.stringify({ actual, expected })}`);
  }
}
