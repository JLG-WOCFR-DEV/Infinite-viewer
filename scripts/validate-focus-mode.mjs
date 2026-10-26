import { readdir, readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { rolldown } from 'rolldown';

const scheduling = await loadTypeScriptModule('apps/desktop/src/hooks/preview-scheduling.ts');

const locationKey = (index) => `00000000-0000-4000-8000-${index.toString().padStart(12, '0')}`;
const assets = [
  {
    assetId: 'asset-a',
    locationKey: locationKey(0),
    geometryRevision: 3,
    missing: false,
    layoutIndex: 0,
  },
  {
    assetId: 'asset-b',
    locationKey: locationKey(1),
    geometryRevision: 0,
    missing: false,
    layoutIndex: 1,
  },
  {
    assetId: 'asset-c',
    locationKey: locationKey(2),
    geometryRevision: 1,
    missing: false,
    layoutIndex: 2,
  },
];
const focus = scheduling.buildPreviewCandidates(
  assets,
  {
    visibleItemIds: [],
    overscanItemIds: [],
    sceneRevision: 12,
    viewportCssWidth: 0,
    viewportCssHeight: 0,
    dpiScale: 1,
  },
  'focus',
  locationKey(1),
);
assert(
  focus.length === 5,
  'Focus without a viewport must keep 160 on the active image and both neighbour pairs',
);
assertDeepEqual(
  focus.map(({ asset, priority, lod }) => [asset.locationKey, asset.assetId, priority, lod]),
  [
    [locationKey(1), 'asset-b', 'focus', 160],
    [locationKey(0), 'asset-a', 'predicted', 160],
    [locationKey(0), 'asset-a', 'predicted', 640],
    [locationKey(2), 'asset-c', 'predicted', 160],
    [locationKey(2), 'asset-c', 'predicted', 640],
  ],
  'Focus scheduling order is incorrect',
);
const retina = scheduling.buildPreviewCandidates(
  assets.map((asset) => ({
    ...asset,
    width: 4000,
    height: 3000,
    mediaType: 'image/jpeg',
    quarterTurns: 0,
    crop: null,
  })),
  {
    visibleItemIds: [],
    overscanItemIds: [],
    sceneRevision: 12,
    viewportCssWidth: 1800,
    viewportCssHeight: 1200,
    dpiScale: 2,
  },
  'focus',
  locationKey(1),
  [],
  false,
  { cssWidth: 1800, cssHeight: 1200, dpiScale: 2, fitMarginCss: 16 },
);
assert(
  retina[0].lod === 160 && retina[1].lod === 3115 && retina[1].lod !== 4096,
  'Retina Fit must request a screen-sized decode instead of 4096',
);
assert(
  scheduling.previewKey(assets[1], 160) !== scheduling.previewKey(assets[1], 640),
  'LOD must participate in the preview identity',
);

const viewportContract = await readFile(resolve('packages/contracts/src/viewport.ts'), 'utf8');
const renderer = await readFile(resolve('crates/renderer-wgpu/src/lib.rs'), 'utf8');
const host = await readFile(resolve('apps/desktop/src-tauri/src/viewport_host.rs'), 'utf8');
const uiStore = await readFile(resolve('apps/desktop/src/stores/use-ui-store.ts'), 'utf8');
const app = await readFile(resolve('apps/desktop/src/app.tsx'), 'utf8');
const focusNavigation = await readFile(resolve('apps/desktop/src/hooks/use-focus-navigation.ts'), 'utf8');
const catalogSources = (await readdir(resolve('crates/catalog-store/src'), { recursive: true }))
  .filter((file) => file.endsWith('.rs'))
  .toSorted();
const catalog = (
  await Promise.all(catalogSources.map((file) => readFile(resolve('crates/catalog-store/src', file), 'utf8')))
).join('\n');

assert(
  viewportContract.includes("Schema.Literal('grid', 'canvas', 'compare', 'focus')"),
  'Compare/Focus layout contract missing',
);
assert(viewportContract.includes('active: Schema.Boolean'), 'Active scene asset contract missing');
assert(viewportContract.includes('itemId: Schema.UUID'), 'Focus item identity contract missing');
assert(renderer.includes('LayoutMode::Focus'), 'Focus renderer path missing');
assert(renderer.includes('FOCUS_PREVIEW_LOD: u16 = 640'), 'Focus LOD constant missing');
assert(renderer.includes('scene_node_asset_indices'), 'Focus visibility mapping missing');
assert(renderer.includes('struct PreviewKey'), 'Multi-LOD atlas key missing');
assert(host.includes('camera_bookmarks'), 'Browse/Focus camera bookmarks missing');
assert(host.includes('fit_world_rect'), 'Focus fit-to-view path missing');
assert(uiStore.includes('enterFocus'), 'Focus UI entry action missing');
assert(uiStore.includes('exitFocus'), 'Focus UI exit action missing');
assert(app.includes('onItemActivate={activateFocus}'), 'Double-click item activation path missing');
assert(app.includes('useFocusNavigation({'), 'Extracted Focus navigation owner is not wired');
assert(focusNavigation.includes('private generation = 0'), 'Stale Focus navigation guard missing');
assert(
  focusNavigation.includes('const request = createFocusPageRequest(attempt.total, targetIndex)') &&
    focusNavigation.includes('const page = await attempt.readPage(') &&
    focusNavigation.includes('request.offset,') &&
    focusNavigation.includes('request.limit,'),
  'Bounded Focus page read missing',
);
assert(focusNavigation.includes("boundary === 'first' ? 0 : total - 1"), 'Focus boundary navigation missing');
assert(
  focusNavigation.includes('attempt.onPage(page, expectedCatalogRevision)'),
  'Focus resident page revision fence missing',
);
assert(
  focusNavigation.includes('attempt.getCatalogRevision() !== expectedCatalogRevision'),
  'Stale Focus page guard missing',
);
assert(
  focusNavigation.includes('attempt.onSelect(target.locationKey)'),
  'Focus selection must use locations',
);
assert(host.includes('stable_asset_key(&asset.item_id)'), 'Focus renderer identity must use item IDs');
assert(
  host.includes('payload.layout_mode == LayoutMode::Focus && asset.active'),
  'Active Focus asset residency override missing',
);
assert(catalog.includes('pub fn cache_entry_path'), 'Exact LOD cache lookup missing');

console.log(
  'Focus mode validated: UI transitions, global bounded navigation, neighbour prefetch, active scene residency, camera restoration, progressive 160 then screen-sized Fit decode and exact cache lookup.',
);

async function loadTypeScriptModule(path) {
  const bundle = await rolldown({ input: resolve(path) });
  const { output } = await bundle.generate({ format: 'esm' });
  await bundle.close();
  const code = output.find((entry) => entry.type === 'chunk')?.code;
  assert(typeof code === 'string', 'Focus scheduling bundle must contain JavaScript');
  return import(`data:text/javascript;base64,${Buffer.from(code).toString('base64')}`);
}

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function assertDeepEqual(actual, expected, message) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${message}: ${JSON.stringify({ actual, expected })}`);
  }
}
