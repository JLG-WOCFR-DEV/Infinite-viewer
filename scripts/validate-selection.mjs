import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const require = createRequire(import.meta.url);
const ts = require('typescript');
const sourcePath = resolve('apps/desktop/src/stores/library-selection.ts');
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
const selection = await import(moduleUrl);

const assets = ['a', 'b', 'c', 'd', 'e'].map((assetId) => ({ assetId }));
const initial = {
  assets,
  selectedAssetId: 'b',
  selectedAssetIds: ['b'],
  selectionAnchorId: 'b',
};

const moved = selection.moveAssetSelection(initial, 1, false);
assertSelection(moved, 'c', ['c'], 'c');

const ranged = selection.applyAssetSelection(initial, 'd', 'range');
assertSelection(ranged, 'd', ['b', 'c', 'd'], 'b');

const extended = selection.moveAssetSelection({ ...initial, ...ranged }, 1, true);
assertSelection(extended, 'e', ['b', 'c', 'd', 'e'], 'b');

const toggledOff = selection.applyAssetSelection({ ...initial, ...ranged }, 'c', 'toggle');
assertSelection(toggledOff, 'd', ['b', 'd'], 'd');

const toggledOn = selection.applyAssetSelection(initial, 'e', 'toggle');
assertSelection(toggledOn, 'e', ['b', 'e'], 'e');

const all = selection.selectAllAssets(initial);
assertSelection(all, 'b', ['a', 'b', 'c', 'd', 'e'], 'b');

const toEnd = selection.moveAssetSelectionToBoundary(initial, 'last', true);
assertSelection(toEnd, 'e', ['b', 'c', 'd', 'e'], 'b');

const unknown = selection.applyAssetSelection(initial, 'missing', 'replace');
assertSelection(unknown, 'b', ['b'], 'b');

const cleared = selection.applyAssetSelection(initial, null, 'replace');
assertSelection(cleared, null, [], null);

console.log(
  'Selection validated: replace, toggle, ordered range, keyboard movement, boundaries, select-all and clear.',
);

function assertSelection(actual, selectedAssetId, selectedAssetIds, selectionAnchorId) {
  const expected = { selectedAssetId, selectedAssetIds, selectionAnchorId };
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`selection mismatch: ${JSON.stringify({ actual, expected })}`);
  }
}
