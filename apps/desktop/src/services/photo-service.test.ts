import { afterEach, describe, expect, it, vi } from 'vitest';

import {
  EMPTY_PHOTO_INSPECT_INFO,
  copySelectionPath,
  inspectSelection,
  moveSelectionToTrash,
  openSelectionDefault,
  openSelectionWith,
  photoSelectionPayload,
  revealInFileManager,
  toggleNativeFullscreen,
  undoLastTrash,
} from './photo-service';

const payload = {
  assetId: '00000000-0000-4000-8000-000000000001',
  locationKey: '00000000-0000-4000-8000-000000000002',
} as const;

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('photo file actions stay on the native side', () => {
  it('builds a selection payload without a filesystem path', () => {
    expect(photoSelectionPayload(null)).toBeNull();
    expect(
      photoSelectionPayload({
        assetId: payload.assetId,
        locationKey: payload.locationKey,
      }),
    ).toEqual(payload);
  });

  it('no-ops in the browser fallback and never invents a path', async () => {
    vi.stubGlobal('window', {});
    await expect(toggleNativeFullscreen()).resolves.toEqual({ fullscreen: false });
    await expect(revealInFileManager(payload)).resolves.toBeUndefined();
    await expect(copySelectionPath(payload)).resolves.toBeUndefined();
    await expect(openSelectionDefault(payload)).resolves.toBeUndefined();
    await expect(openSelectionWith(payload)).resolves.toBeUndefined();
    await expect(moveSelectionToTrash(payload)).resolves.toEqual({ trashed: false, canUndo: false });
    await expect(undoLastTrash()).resolves.toEqual({ restored: false });
    await expect(inspectSelection(payload)).resolves.toEqual(EMPTY_PHOTO_INSPECT_INFO);
  });
});
