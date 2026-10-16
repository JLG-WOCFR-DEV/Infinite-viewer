import { beforeEach, afterEach, describe, expect, it, vi } from 'vitest';

import {
  EMPTY_PHOTO_INSPECT_INFO,
  copySelectionPath,
  inspectSelection,
  moveSelectionToTrash,
  openSelectionDefault,
  openSelectionWith,
  photoSelectionPayload,
  revealInFileManager,
  runPhotoFileAction,
  installPhotoServiceE2EAdapter,
  toggleNativeFullscreen,
  undoLastTrash,
} from './photo-service';

const payload = {
  assetId: '00000000-0000-4000-8000-000000000001',
  locationKey: '00000000-0000-4000-8000-000000000002',
} as const;

beforeEach(() => {
  vi.stubEnv('VITE_INFINITE_VIEWER_E2E', '1');
});

afterEach(() => {
  vi.unstubAllGlobals();
  installPhotoServiceE2EAdapter(null);
  vi.unstubAllEnvs();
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

const invokeMock = vi.hoisted(() =>
  vi.fn<(command: string, args: { payload: typeof payload }) => Promise<unknown>>(),
);
vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));

describe('context menu clipboard commands', () => {
  it('sends only a validated selection to the native command', async () => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    invokeMock.mockResolvedValue(undefined);
    const actions = ['copyImage', 'copyName', 'copyFile'] as const;
    await Promise.all(actions.map((action) => runPhotoFileAction(action, payload)));
    for (const action of actions) {
      expect(invokeMock).toHaveBeenCalledWith(
        { copyImage: 'photo_copy_image', copyName: 'photo_copy_name', copyFile: 'photo_copy_file' }[action],
        { payload },
      );
    }
  });

  it('rejects invalid selections before invoking and does not report a browser copy as success', async () => {
    invokeMock.mockClear();
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    await expect(runPhotoFileAction('copyFile', { ...payload, locationKey: 'bad-id' })).rejects.toThrow(
      /UUID/u,
    );
    expect(invokeMock).not.toHaveBeenCalled();
    vi.stubGlobal('window', {});
    await expect(runPhotoFileAction('copyImage', payload)).rejects.toThrow('desktop');
  });

  it('uses the real native clipboard even when an E2E browser adapter is installed', async () => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    const adapter = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
    installPhotoServiceE2EAdapter({ fileAction: adapter });
    invokeMock.mockResolvedValue(undefined);
    await runPhotoFileAction('copyImage', payload);
    expect(adapter).not.toHaveBeenCalled();
    expect(invokeMock).toHaveBeenLastCalledWith('photo_copy_image', { payload });
  });

  it('propagates native copy failures for the visible status message', async () => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    invokeMock.mockRejectedValueOnce(new Error('clipboard busy'));
    await expect(runPhotoFileAction('copyName', payload)).rejects.toThrow('clipboard busy');
  });
});

describe('validated native trash and restore boundaries', () => {
  it('uses native commands ahead of the browser adapter and strips unrelated response fields', async () => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    const adapter = vi.fn<() => Promise<unknown>>().mockResolvedValue({ trashed: false, canUndo: false });
    installPhotoServiceE2EAdapter({ moveToTrash: adapter });
    invokeMock.mockResolvedValueOnce({ trashed: true, canUndo: true, privatePath: 'fixture-private' });
    expect(await moveSelectionToTrash(payload)).toEqual({ trashed: true, canUndo: true });
    expect(adapter).not.toHaveBeenCalled();
    expect(invokeMock).toHaveBeenLastCalledWith('photo_move_to_trash', { payload });
    invokeMock.mockResolvedValueOnce({ restored: true });
    expect(await undoLastTrash()).toEqual({ restored: true });
    expect(invokeMock).toHaveBeenLastCalledWith('photo_undo_trash');
  });
  it('rejects invalid input before I/O and malformed mutation results', async () => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    invokeMock.mockClear();
    await expect(moveSelectionToTrash({ ...payload, locationKey: 'bad-id' })).rejects.toThrow(/UUID/u);
    expect(invokeMock).not.toHaveBeenCalled();
    invokeMock.mockResolvedValueOnce({ trashed: 'yes', canUndo: true });
    await expect(moveSelectionToTrash(payload)).rejects.toThrow(/boolean/u);
    invokeMock.mockResolvedValueOnce({ restored: 'yes' });
    await expect(undoLastTrash()).rejects.toThrow(/boolean/u);
  });
});
