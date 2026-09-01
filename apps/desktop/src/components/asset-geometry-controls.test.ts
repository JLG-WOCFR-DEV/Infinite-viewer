import type { BrowseAsset } from '@infinite-viewer/contracts';
import { ViewerTooltipProvider } from '@infinite-viewer/ui';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { AssetGeometryControls } from './asset-geometry-controls';

const ASSET: BrowseAsset = {
  assetId: 'asset-1',
  locationKey: '00000000-0000-4000-8000-000000000001',
  layoutIndex: 0,
  rootId: 'root-1',
  relativePath: 'image.png',
  fileName: 'image.png',
  mediaType: 'image/png',
  width: 1_200,
  height: 800,
  rating: 0,
  favorite: false,
  label: null,
  missing: false,
  geometryRevision: 0,
  quarterTurns: 0,
  straightenDegrees: 0,
  crop: null,
  previewCachePath: null,
  canvasRect: null,
};

describe('AssetGeometryControls', () => {
  it('keeps explicit rotation icons text-free while exposing tooltip names', () => {
    const markup = renderToStaticMarkup(
      createElement(
        ViewerTooltipProvider,
        null,
        createElement(AssetGeometryControls, {
          asset: ASSET,
          displayAsset: ASSET,
          selectionCount: 1,
          saving: false,
          error: null,
          draft: null,
          editingControlsVisible: false,
          rotationControlsVisible: true,
          onRotate: () => undefined,
          onStraightenChange: () => undefined,
          onSetFreeCrop: () => undefined,
          onSetCrop: () => undefined,
          onCancelCrop: () => undefined,
          onApplyCrop: () => undefined,
        }),
      ),
    );

    const leftButton = markup.match(
      /<button\b[^>]*data-testid="geometry-rotate-left"[^>]*>([\s\S]*?)<\/button>/,
    );
    const rightButton = markup.match(
      /<button\b[^>]*data-testid="geometry-rotate-right"[^>]*>([\s\S]*?)<\/button>/,
    );

    expect(leftButton?.[0]).toContain('aria-label="Pivoter à gauche"');
    expect(rightButton?.[0]).toContain('aria-label="Pivoter à droite"');
    expect(leftButton?.[1]).not.toMatch(/gauche/i);
    expect(rightButton?.[1]).not.toMatch(/droite/i);
  });
});
