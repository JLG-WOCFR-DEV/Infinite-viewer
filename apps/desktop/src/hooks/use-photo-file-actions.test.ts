import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BrowseAsset } from '@infinite-viewer/contracts';
import { usePhotoFileActions } from './use-photo-file-actions';

const mocks = vi.hoisted(() => ({
  trash:
    vi.fn<
      (payload: { assetId: string; locationKey: string }) => Promise<{ trashed: boolean; canUndo: boolean }>
    >(),
  undo: vi.fn<() => Promise<{ restored: boolean }>>(),
  remove: vi.fn<(key: string) => void>(),
  invalidate: vi.fn<() => void>(),
  fullscreen: vi.fn<() => Promise<{ fullscreen: boolean }>>(),
  state: { rootId: 'root-a', selectedLocationKey: null as string | null },
}));
vi.mock('react', () => ({
  useCallback: (fn: unknown) => fn,
  useRef: () => ({ current: false }),
  useState: (initial: unknown) => [initial, vi.fn<(value: unknown) => void>()],
}));
vi.mock('../services/photo-service', () => ({
  photoSelectionPayload: (asset: BrowseAsset | null) =>
    asset ? { assetId: asset.assetId, locationKey: asset.locationKey } : null,
  moveSelectionToTrash: mocks.trash,
  undoLastTrash: mocks.undo,
  toggleNativeFullscreen: mocks.fullscreen,
  revealInFileManager: vi.fn<() => void>(),
  copySelectionPath: vi.fn<() => void>(),
  openSelectionDefault: vi.fn<() => void>(),
  openSelectionWith: vi.fn<() => void>(),
}));
vi.mock('../stores/use-library-store', () => ({
  useLibraryStore: Object.assign(
    (select: (state: unknown) => unknown) =>
      select({
        rootId: mocks.state.rootId,
        removeResidentLocation: mocks.remove,
        invalidateBrowse: mocks.invalidate,
      }),
    { getState: () => mocks.state },
  ),
}));
vi.mock('../stores/use-ui-store', () => ({
  useUiStore: Object.assign(
    (select: (state: unknown) => unknown) => select({ setNativeFullscreen: vi.fn<() => void>() }),
    { getState: () => ({ layoutMode: 'focus' }) },
  ),
}));
const selected: BrowseAsset = {
  rootId: 'root-a',
  assetId: 'asset-a',
  locationKey: 'location-a',
  layoutIndex: 0,
  relativePath: 'image.png',
  fileName: 'image.png',
  mediaType: 'image/png',
  width: 8,
  height: 8,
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
beforeEach(() => {
  vi.clearAllMocks();
  mocks.state.rootId = 'root-a';
  mocks.state.selectedLocationKey = null;
  mocks.trash.mockResolvedValue({ trashed: true, canUndo: true });
  mocks.undo.mockResolvedValue({ restored: true });
});
describe('file action completion belongs to its browse context', () => {
  it.each(['trash', 'undo'] as const)(
    'reports a handled %s failure without an uncaught console error',
    async (operation) => {
      const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
      const warning = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
      try {
        mocks[operation].mockRejectedValueOnce(new Error('Protected source'));
        const actions = usePhotoFileActions(selected);
        if (operation === 'trash') await actions.onMoveToTrash();
        else await actions.onUndoTrash();
        expect(error).not.toHaveBeenCalled();
        expect(warning).toHaveBeenCalledOnce();
        expect(mocks.remove).not.toHaveBeenCalled();
        expect(mocks.invalidate).not.toHaveBeenCalled();
      } finally {
        error.mockRestore();
        warning.mockRestore();
      }
    },
  );
  it('does not queue another file mutation while one native operation is pending', async () => {
    let resolve!: (value: { trashed: boolean; canUndo: boolean }) => void;
    const pending = new Promise<{ trashed: boolean; canUndo: boolean }>((done) => {
      resolve = done;
    });
    mocks.trash.mockImplementationOnce(() => pending);
    const actions = usePhotoFileActions(selected);
    const first = actions.onMoveToTrash();
    await actions.onMoveToTrash();
    await actions.onUndoTrash();
    expect(mocks.trash).toHaveBeenCalledOnce();
    expect(mocks.undo).not.toHaveBeenCalled();
    resolve({ trashed: false, canUndo: false });
    await first;
    await actions.onUndoTrash();
    expect(mocks.undo).toHaveBeenCalledOnce();
  });

  it('refreshes the captured aggregate after trash without mutating the legacy root or exiting Photo', async () => {
    const complete = vi
      .fn<(focus: boolean) => Promise<'refreshed' | 'empty' | 'superseded'>>()
      .mockResolvedValue('refreshed');
    const sourceQuery = {
      beginFileAction: vi.fn<() => typeof complete>(() => complete),
      getFileActionScopeKey: () => 'query-a',
    };
    const empty = vi.fn<() => void>();
    const actions = usePhotoFileActions(selected, { sourceQuery, onEmptyPhoto: empty });
    await actions.onMoveToTrash();
    expect(sourceQuery.beginFileAction).toHaveBeenCalledOnce();
    expect(complete).toHaveBeenCalledExactlyOnceWith(true);
    expect(mocks.trash).toHaveBeenCalledExactlyOnceWith({ assetId: 'asset-a', locationKey: 'location-a' });
    expect(mocks.remove).not.toHaveBeenCalled();
    expect(empty).not.toHaveBeenCalled();
  });
  it('refreshes the current aggregate after undo, and leaves a superseded context untouched', async () => {
    const complete = vi
      .fn<(focus: boolean) => Promise<'refreshed' | 'empty' | 'superseded'>>()
      .mockResolvedValue('superseded');
    const sourceQuery = {
      beginFileAction: vi.fn<() => typeof complete>(() => complete),
      getFileActionScopeKey: () => 'query-a',
    };
    const empty = vi.fn<() => void>();
    const actions = usePhotoFileActions(selected, { sourceQuery, onEmptyPhoto: empty });
    await actions.onUndoTrash();
    expect(complete).toHaveBeenCalledExactlyOnceWith(true);
    expect(mocks.invalidate).not.toHaveBeenCalled();
    expect(empty).not.toHaveBeenCalled();
  });
  it('does not remove a resident item after the user switches to another root during trash', async () => {
    mocks.trash.mockImplementation(async () => {
      mocks.state.rootId = 'root-b';
      return { trashed: true, canUndo: true };
    });
    const empty = vi.fn<() => void>();
    await usePhotoFileActions(selected, { onEmptyPhoto: empty }).onMoveToTrash();
    expect(mocks.remove).not.toHaveBeenCalled();
    expect(empty).not.toHaveBeenCalled();
  });
});
