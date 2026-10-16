import { resolve } from 'node:path';
import { rolldown } from 'rolldown';

const sourcePath = resolve('apps/desktop/src/hooks/preview-scheduling.ts');
// Bundle the real local imports too: the rail radius is shared with its UI model.
const bundle = await rolldown({ input: sourcePath });
const { output } = await bundle.generate({ format: 'esm' });
await bundle.close();
const code = output.find((entry) => entry.type === 'chunk')?.code;
assert(typeof code === 'string', 'preview scheduling bundle must contain JavaScript');
const moduleUrl = `data:text/javascript;base64,${Buffer.from(code).toString('base64')}`;
const scheduling = await import(moduleUrl);

const locationKey = (index) => `00000000-0000-4000-8000-${index.toString().padStart(12, '0')}`;
const assets = Array.from({ length: 120 }, (_, index) => ({
  assetId: `asset-${index}`,
  locationKey: locationKey(index),
  geometryRevision: index === 2 ? 7 : 0,
  layoutIndex: index,
  mediaType: 'image/jpeg',
}));

const fallback = scheduling.buildPreviewCandidates(assets, {
  visibleItemIds: [],
  overscanItemIds: [],
  sceneRevision: 0,
});
assert(fallback.length === 96, 'fallback window must stay bounded to 96');
assert(
  fallback.slice(0, 32).every((candidate) => candidate.priority === 'visible'),
  'fallback visible priority boundary is incorrect',
);
assert(
  fallback.slice(32).every((candidate) => candidate.priority === 'overscan'),
  'fallback overscan priority boundary is incorrect',
);

const derived = scheduling.buildPreviewCandidates(assets, {
  visibleItemIds: [locationKey(2), locationKey(1), 'missing'],
  overscanItemIds: [locationKey(1), locationKey(4), locationKey(3)],
  sceneRevision: 4,
});
assertDeepEqual(
  derived.map(({ asset, priority }) => [asset.locationKey, asset.assetId, priority]),
  [
    [locationKey(2), 'asset-2', 'visible'],
    [locationKey(1), 'asset-1', 'visible'],
    [locationKey(4), 'asset-4', 'overscan'],
    [locationKey(3), 'asset-3', 'overscan'],
  ],
  'camera-derived item candidates must preserve priority order and remove duplicates',
);

const emptyDerived = scheduling.buildPreviewCandidates(assets, {
  visibleItemIds: [],
  overscanItemIds: [],
  sceneRevision: 5,
});
assert(emptyDerived.length === 0, 'an initialized empty viewport must not use the fallback window');
assert(
  scheduling.previewKey(assets[2]) === `${locationKey(2)}:asset-2:7:160`,
  'preview keys must include location, asset, geometry revision and LOD',
);
const hardlinkA = { assetId: 'shared', locationKey: locationKey(200), geometryRevision: 0 };
const hardlinkB = { assetId: 'shared', locationKey: locationKey(201), geometryRevision: 0 };
assert(
  scheduling.previewKey(hardlinkA) !== scheduling.previewKey(hardlinkB),
  'hardlink locations must have distinct preview identities',
);
assert(scheduling.availablePreviewSlots(0) === 24, 'empty worker queue should expose all slots');
assert(scheduling.availablePreviewSlots(23) === 1, 'active jobs must reduce available slots');
assert(scheduling.availablePreviewSlots(30) === 0, 'active jobs must never produce negative slots');

const rail = scheduling.buildPreviewCandidates(
  assets,
  { sceneRevision: 1 },
  'focus',
  locationKey(0),
  [],
  false,
  null,
  0,
  true,
);
assertDeepEqual(
  rail.filter(({ lod }) => lod === 160).map(({ asset }) => asset.layoutIndex),
  [0, 1, 2, 3, 4, 5, 6, 7, 8],
  'cold Photo entry must request every bounded rail thumbnail exactly once',
);
assert(
  rail
    .filter(({ asset }) => asset.layoutIndex > 1)
    .every(({ lod, priority }) => lod === 160 && priority === 'cache'),
  'farther rail thumbnails must remain small and lower priority than Photo detail',
);

console.log(
  'Preview scheduling validated: fallback, item visibility, hardlinks, deduplication, geometry keys and active-job budget.',
);

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function assertDeepEqual(actual, expected, message) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${message}: ${JSON.stringify({ actual, expected })}`);
  }
}
