import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const require = createRequire(import.meta.url);
const ts = require('typescript');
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

const assets = Array.from({ length: 120 }, (_, index) => ({
  assetId: `asset-${index}`,
  geometryRevision: index === 2 ? 7 : 0,
}));

const fallback = scheduling.buildPreviewCandidates(assets, {
  visibleAssetIds: [],
  overscanAssetIds: [],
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
  visibleAssetIds: ['asset-2', 'asset-1', 'missing'],
  overscanAssetIds: ['asset-1', 'asset-4', 'asset-3'],
  sceneRevision: 4,
});
assertDeepEqual(
  derived.map(({ asset, priority }) => [asset.assetId, priority]),
  [
    ['asset-2', 'visible'],
    ['asset-1', 'visible'],
    ['asset-4', 'overscan'],
    ['asset-3', 'overscan'],
  ],
  'camera-derived candidates must preserve priority order and remove duplicates',
);

const emptyDerived = scheduling.buildPreviewCandidates(assets, {
  visibleAssetIds: [],
  overscanAssetIds: [],
  sceneRevision: 5,
});
assert(emptyDerived.length === 0, 'an initialized empty viewport must not use the fallback window');
assert(
  scheduling.previewKey(assets[2]) === 'asset-2:7:160',
  'preview keys must include the geometry revision and LOD',
);
assert(scheduling.availablePreviewSlots(0) === 24, 'empty worker queue should expose all slots');
assert(scheduling.availablePreviewSlots(23) === 1, 'active jobs must reduce available slots');
assert(scheduling.availablePreviewSlots(30) === 0, 'active jobs must never produce negative slots');

console.log(
  'Preview scheduling validated: fallback, camera visibility, deduplication, geometry keys and active-job budget.',
);

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function assertDeepEqual(actual, expected, message) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${message}: ${JSON.stringify({ actual, expected })}`);
  }
}
