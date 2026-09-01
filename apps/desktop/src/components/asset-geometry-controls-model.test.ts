import { describe, expect, it } from 'vitest';

import { assetGeometryControlsPresentation } from './asset-geometry-controls-model';

describe('assetGeometryControlsPresentation', () => {
  it.each([
    [true, true, true, 'Rotation et retouche non destructives'],
    [false, true, true, 'Rotation non destructive'],
    [true, false, true, 'Retouche non destructive'],
    [false, false, false, ''],
  ] as const)(
    'keeps editing=%s and rotation=%s independent',
    (editingControlsVisible, rotationControlsVisible, visible, heading) => {
      expect(assetGeometryControlsPresentation(editingControlsVisible, rotationControlsVisible)).toEqual({
        visible,
        heading,
      });
    },
  );
});
