import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const require = createRequire(import.meta.url);
const ts = require('typescript-compiler-api');
const sourcePath = resolve('apps/desktop/src/hooks/preview-scheduling.ts');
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
const scheduling = await import(moduleUrl);

const locationKey = (index) => `00000000-0000-4000-8000-${index.toString().padStart(12, '0')}`;
const assets = Array.from({ length: 120 }, (_, index) => ({
  assetId: `asset-${index}`,
  locationKey: locationKey(index),
  geometryRevision: index === 2 ? 7 : 0,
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
