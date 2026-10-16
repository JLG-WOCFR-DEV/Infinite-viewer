import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const require = createRequire(import.meta.url);
const ts = require('typescript-compiler-api');
const sourcePath = resolve('apps/desktop/src/stores/library-selection.ts');
const source = await readFile(sourcePath, 'utf8');
const compilerOptions = {
  target: ts.ScriptTarget.ES2022,
  module: ts.ModuleKind.ESNext,
  isolatedModules: true,
  verbatimModuleSyntax: true,
};
const identityPath = resolve('apps/desktop/src/browse-display-asset.ts');
const identityOutput = ts.transpileModule(await readFile(identityPath, 'utf8'), {
  fileName: identityPath,
  compilerOptions,
}).outputText;
const identityUrl = `data:text/javascript;base64,${Buffer.from(identityOutput).toString('base64')}`;
const output = ts
  .transpileModule(source, {
    fileName: sourcePath,
    compilerOptions,
  })
  .outputText.replace("'../browse-display-asset'", JSON.stringify(identityUrl));
const moduleUrl = `data:text/javascript;base64,${Buffer.from(output).toString('base64')}`;
const selection = await import(moduleUrl);

const locationKey = (index) => `00000000-0000-4000-8000-${index.toString().padStart(12, '0')}`;
const assets = ['a', 'b', 'c', 'd', 'e'].map((assetId, index) => ({
  assetId,
  locationKey: locationKey(index),
}));
const initial = {
  assets,
  selectedLocationKey: locationKey(1),
  selectedLocationKeys: [locationKey(1)],
  selectionAnchorLocationKey: locationKey(1),
};

const displayAssets = assets.map((asset, index) => ({ ...asset, displayItemId: locationKey(index + 20) }));
const displaySelection = selection.applyLocationSelection(
  {
    ...initial,
    assets: displayAssets,
    selectedLocationKey: null,
    selectedLocationKeys: [],
    selectionAnchorLocationKey: null,
  },
  locationKey(22),
  'replace',
);
assertSelection(displaySelection, locationKey(22), [locationKey(22)], locationKey(22));
if (displayAssets[2].locationKey !== locationKey(2))
  throw new Error('Display selection changed the real location identity.');

const moved = selection.moveLocationSelection(initial, 1, false);
assertSelection(moved, locationKey(2), [locationKey(2)], locationKey(2));

const ranged = selection.applyLocationSelection(initial, locationKey(3), 'range');
assertSelection(ranged, locationKey(3), [locationKey(1), locationKey(2), locationKey(3)], locationKey(1));

const extended = selection.moveLocationSelection({ ...initial, ...ranged }, 1, true);
assertSelection(
  extended,
  locationKey(4),
  [locationKey(1), locationKey(2), locationKey(3), locationKey(4)],
  locationKey(1),
);

const toggledOff = selection.applyLocationSelection({ ...initial, ...ranged }, locationKey(2), 'toggle');
assertSelection(toggledOff, locationKey(3), [locationKey(1), locationKey(3)], locationKey(3));

const toggledOn = selection.applyLocationSelection(initial, locationKey(4), 'toggle');
assertSelection(toggledOn, locationKey(4), [locationKey(1), locationKey(4)], locationKey(4));

const all = selection.selectAllAssets(initial);
assertSelection(
  all,
  locationKey(1),
  assets.map((asset) => asset.locationKey),
  locationKey(1),
);

const toEnd = selection.moveLocationSelectionToBoundary(initial, 'last', true);
assertSelection(
  toEnd,
  locationKey(4),
  [locationKey(1), locationKey(2), locationKey(3), locationKey(4)],
  locationKey(1),
);

const unknown = selection.applyLocationSelection(initial, 'missing', 'replace');
assertSelection(unknown, locationKey(1), [locationKey(1)], locationKey(1));

const cleared = selection.applyLocationSelection(initial, null, 'replace');
assertSelection(cleared, null, [], null);

const hardlinks = [
  { assetId: 'shared-asset', locationKey: locationKey(10) },
  { assetId: 'shared-asset', locationKey: locationKey(11) },
];
const hardlinkState = {
  assets: hardlinks,
  selectedLocationKey: locationKey(10),
  selectedLocationKeys: [locationKey(10)],
  selectionAnchorLocationKey: locationKey(10),
};
const secondHardlink = selection.applyLocationSelection(hardlinkState, locationKey(11), 'replace');
assertSelection(secondHardlink, locationKey(11), [locationKey(11)], locationKey(11));

console.log(
  'Selection validated: location identity, hardlinks, replace, toggle, ordered range, keyboard movement, boundaries, select-all and clear.',
);

function assertSelection(actual, selectedLocationKey, selectedLocationKeys, selectionAnchorLocationKey) {
  const expected = { selectedLocationKey, selectedLocationKeys, selectionAnchorLocationKey };
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`selection mismatch: ${JSON.stringify({ actual, expected })}`);
  }
}
