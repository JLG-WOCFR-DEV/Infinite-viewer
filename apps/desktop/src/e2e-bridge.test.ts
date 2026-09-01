import type { BrowseAsset } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import { decodeE2ELibraryPayload } from './e2e-bridge';

const ROOT_ID = '00000000-0000-4000-8000-000000000001';

function asset(): BrowseAsset {
  return {
    assetId: '00000000-0000-4000-8000-000000000002',
    locationKey: '00000000-0000-4000-8000-000000000003',
    layoutIndex: 0,
    rootId: ROOT_ID,
    relativePath: 'sample.jpg',
    fileName: 'sample.jpg',
    mediaType: 'image/jpeg',
    width: 1,
    height: 1,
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
}

describe('E2E library bridge', () => {
  it('rejects a dynamically constructed library payload without an offset', () => {
    expect(() =>
      decodeE2ELibraryPayload({
        rootId: ROOT_ID,
        rootPath: 'library',
        total: 1,
        assets: [asset()],
      }),
    ).toThrow(/offset/i);
  });
});
