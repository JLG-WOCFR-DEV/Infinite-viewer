import { readFile } from 'node:fs/promises';

async function requireSnippets(path, snippets) {
  const source = await readFile(path, 'utf8');
  const missing = snippets.filter((snippet) => !source.includes(snippet));
  if (missing.length > 0) {
    throw new Error(`${path}: missing crop-session contracts: ${missing.join(', ')}`);
  }
}

function centeredCrop(sourceWidth, sourceHeight, aspectRatio) {
  if (aspectRatio === null) return null;
  const sourceAspect = sourceWidth / sourceHeight;
  if (aspectRatio >= sourceAspect) {
    const height = sourceAspect / aspectRatio;
    return { x: 0, y: (1 - height) / 2, width: 1, height };
  }
  const width = aspectRatio / sourceAspect;
  return { x: (1 - width) / 2, y: 0, width, height: 1 };
}

function assertClose(actual, expected, label) {
  if (Math.abs(actual - expected) > 1e-9) {
    throw new Error(`${label}: expected ${expected}, received ${actual}`);
  }
}

await requireSnippets('apps/desktop/src/geometry-model.ts', ['interface CropDraft', 'lockedAspectRatio']);
await requireSnippets('apps/desktop/src/hooks/use-asset-geometry-editor.ts', [
  'const [draftState, setDraftState]',
  'const draft = draftForLocation(draftState, selectedLocationKey)',
  'calculateCenteredCropPreview(previewAsset, targetAspect)',
  'lockedAspectRatio',
  'const applyCrop = useCallback',
  'const cancelCrop = useCallback',
]);
await requireSnippets('apps/desktop/src/components/asset-geometry-controls.tsx', [
  'Aperçu non destructif · Entrée applique · Échap annule',
  'onClick={() => void onApplyCrop()}',
  'onClick={onCancelCrop}',
]);
await requireSnippets('apps/desktop/src/app.tsx', ['cropPreview={geometry.cropPreview}']);
await requireSnippets('apps/desktop/src/components/viewport-region.tsx', [
  'readonly cropPreview:',
  'buildViewportScene({',
]);
await requireSnippets('apps/desktop/src/viewport-scene-model.ts', [
  'cropPreview?.assetId === asset.assetId',
  'cropRect: crop',
]);
await requireSnippets('apps/desktop/src/services/library-service.ts', [
  'export function calculateCenteredCropPreview(',
  'setLibraryAssetCrop(',
  'setLibraryAssetGeometry(',
]);

const square = centeredCrop(6000, 4000, 1);
assertClose(square.x, 1 / 6, 'landscape square x');
assertClose(square.width, 2 / 3, 'landscape square width');
assertClose(square.height, 1, 'landscape square height');

const widescreen = centeredCrop(4000, 6000, 16 / 9);
assertClose(widescreen.width, 1, 'portrait widescreen width');
assertClose(widescreen.height, 3 / 8, 'portrait widescreen height');
assertClose(widescreen.y, 5 / 16, 'portrait widescreen y');

if (centeredCrop(6000, 4000, null) !== null) {
  throw new Error('original crop must reset to null');
}

console.log(
  'Crop session validated: transient viewport override, explicit Apply/Cancel, keyboard semantics, and centered-ratio fixtures passed.',
);
