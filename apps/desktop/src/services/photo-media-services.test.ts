import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { startPhotoPlayback, controlPhotoPlayback } from './photo-playback-service';
import { readPhotoColor, previewPhotoColor, exportPhotoCopy } from './photo-edit-service';
const invokeMock = vi.hoisted(() => vi.fn<(...args: unknown[]) => Promise<unknown>>());
vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));
const payload = {
  assetId: '00000000-0000-4000-8000-000000000001',
  locationKey: '00000000-0000-4000-8000-000000000002',
};
beforeEach(() => {
  invokeMock.mockReset();
  vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
});
afterEach(() => vi.unstubAllGlobals());
describe('native Photo playback and edits', () => {
  it('sends selection and controls only, and validates native metadata', async () => {
    const metadata = { frame: 0, frames: 2, playing: true, speed: 1, width: 3, height: 2 };
    invokeMock.mockResolvedValue(metadata);
    await expect(startPhotoPlayback(payload)).resolves.toEqual(metadata);
    expect(invokeMock).toHaveBeenCalledWith('photo_playback_start', { payload });
    await controlPhotoPlayback('seek', 1);
    expect(invokeMock).toHaveBeenCalledWith('photo_playback_action', { action: 'seek', value: 1 });
    invokeMock.mockResolvedValue({ ...metadata, frames: 0 });
    await expect(controlPhotoPlayback('snapshot')).rejects.toThrow(/Expected|between|positive|>=|<=/u);
  });
  it('rejects out-of-range adjustments before invoking and decodes export metadata', async () => {
    await expect(previewPhotoColor(payload, [5000, 1000, 1000])).rejects.toThrow(
      /Expected|between|positive|>=|<=/u,
    );
    expect(invokeMock).not.toHaveBeenCalled();
    invokeMock.mockResolvedValue([1000, 1000, 500]);
    await expect(readPhotoColor(payload)).resolves.toEqual([1000, 1000, 500]);
    invokeMock.mockResolvedValue({ width: 2, height: 3, fileName: 'copy.png' });
    await expect(exportPhotoCopy(payload)).resolves.toEqual({ width: 2, height: 3, fileName: 'copy.png' });
    expect(invokeMock).toHaveBeenLastCalledWith('photo_export_copy', { payload });
  });
  it('does not report a browser export as successful', async () => {
    vi.stubGlobal('window', {});
    await expect(startPhotoPlayback(payload)).resolves.toBeNull();
    await expect(exportPhotoCopy(payload)).rejects.toThrow(/desktop/u);
    expect(invokeMock).not.toHaveBeenCalled();
  });
});
