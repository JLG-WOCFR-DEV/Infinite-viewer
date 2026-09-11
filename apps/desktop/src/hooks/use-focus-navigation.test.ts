import {
  EMPTY_BROWSE_CLASSIFICATION_FILTER,
  type BrowseAsset,
  type BrowsePage,
} from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';

import {
  createFocusPageRequest,
  FocusNavigationController,
  type FocusNavigationAttempt,
} from './use-focus-navigation';
import { resolveFocusIndex } from './focus-navigate-availability';

const ROOT_ID = '00000000-0000-4000-8000-000000000001';

function asset(layoutIndex: number): BrowseAsset {
  return {
    assetId: `asset-${layoutIndex}`,
    locationKey: `location-${layoutIndex}`,
    layoutIndex,
    rootId: ROOT_ID,
    relativePath: `image-${layoutIndex}.png`,
    fileName: `image-${layoutIndex}.png`,
    mediaType: 'image/png',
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

function page(offset: number, assets: ReadonlyArray<BrowseAsset>, total = 10_000): BrowsePage {
  return { rootId: ROOT_ID, offset, total, assets };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((next) => {
    resolve = next;
  });
  return { promise, resolve };
}

function attempt(overrides: Partial<FocusNavigationAttempt> = {}): FocusNavigationAttempt {
  return {
    rootId: ROOT_ID,
    total: 10_000,
    filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
    selectedIndex: 511,
    getCatalogRevision: () => 0,
    findLoadedAsset: () => undefined,
    readPage: async () => page(510, [asset(510), asset(511), asset(512), asset(513), asset(514)]),
    onStart: vi.fn<FocusNavigationAttempt['onStart']>(),
    onPage: vi.fn<FocusNavigationAttempt['onPage']>(),
    onSelect: vi.fn<FocusNavigationAttempt['onSelect']>(),
    onError: vi.fn<FocusNavigationAttempt['onError']>(),
    ...overrides,
  };
}

describe('FocusNavigationController', () => {
  it('centres a bounded five-asset page around an unloaded target', () => {
    expect(createFocusPageRequest(10_000, 512)).toEqual({ offset: 510, limit: 5 });
    expect(createFocusPageRequest(3, 2)).toEqual({ offset: 0, limit: 3 });
    expect(createFocusPageRequest(10_000, 9_999)).toEqual({ offset: 9_995, limit: 5 });
  });

  it('selects a resident target without reading another page', async () => {
    const readPage = vi.fn<FocusNavigationAttempt['readPage']>();
    const onSelect = vi.fn<FocusNavigationAttempt['onSelect']>();
    const controller = new FocusNavigationController();
    await controller.navigateTo(512, attempt({ findLoadedAsset: () => asset(512), readPage, onSelect }));
    expect(readPage).not.toHaveBeenCalled();
    expect(onSelect).toHaveBeenCalledWith('location-512');
  });

  it('publishes only the latest page when navigation requests complete out of order', async () => {
    const first = deferred<BrowsePage>();
    const second = deferred<BrowsePage>();
    const onPage = vi.fn<FocusNavigationAttempt['onPage']>();
    const onSelect = vi.fn<FocusNavigationAttempt['onSelect']>();
    const controller = new FocusNavigationController();
    const firstNavigation = controller.navigateTo(
      512,
      attempt({ readPage: () => first.promise, onPage, onSelect }),
    );
    const secondNavigation = controller.navigateTo(
      513,
      attempt({ readPage: () => second.promise, onPage, onSelect }),
    );

    second.resolve(page(511, [asset(511), asset(512), asset(513), asset(514), asset(515)]));
    await secondNavigation;
    first.resolve(page(510, [asset(510), asset(511), asset(512), asset(513), asset(514)]));
    await firstNavigation;

    expect(onPage).toHaveBeenCalledTimes(1);
    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(onSelect).toHaveBeenCalledWith('location-513');
  });

  it('rejects a page completed after the catalogue revision changes', async () => {
    const pending = deferred<BrowsePage>();
    const onPage = vi.fn<FocusNavigationAttempt['onPage']>();
    const onSelect = vi.fn<FocusNavigationAttempt['onSelect']>();
    let revision = 0;
    const controller = new FocusNavigationController();
    const navigation = controller.navigateTo(
      512,
      attempt({ getCatalogRevision: () => revision, readPage: () => pending.promise, onPage, onSelect }),
    );
    revision = 1;
    pending.resolve(page(510, [asset(510), asset(511), asset(512), asset(513), asset(514)]));
    await navigation;
    expect(onPage).not.toHaveBeenCalled();
    expect(onSelect).not.toHaveBeenCalled();
  });

  it('keeps only the latest destination when keys repeat before pages resolve', async () => {
    const pending = Array.from({ length: 8 }, () => deferred<BrowsePage>());
    const onPage = vi.fn<FocusNavigationAttempt['onPage']>();
    const onSelect = vi.fn<FocusNavigationAttempt['onSelect']>();
    const controller = new FocusNavigationController();
    const navigations = pending.map((request, offset) =>
      controller.navigateTo(520 + offset, attempt({ readPage: () => request.promise, onPage, onSelect })),
    );

    pending[0]?.resolve(page(520, [asset(520), asset(521), asset(522)]));
    pending[3]?.resolve(page(523, [asset(523), asset(524), asset(525)]));
    pending[7]?.resolve(page(525, [asset(525), asset(526), asset(527)]));
    await navigations[7];
    pending[1]?.resolve(page(521, [asset(521), asset(522), asset(523)]));
    pending[2]?.resolve(page(522, [asset(522), asset(523), asset(524)]));
    pending[4]?.resolve(page(524, [asset(524), asset(525), asset(526)]));
    pending[5]?.resolve(page(525, [asset(525), asset(526), asset(527)]));
    pending[6]?.resolve(page(526, [asset(526), asset(527), asset(528)]));
    await Promise.all(navigations);

    expect(onPage).toHaveBeenCalledTimes(1);
    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(onSelect).toHaveBeenCalledWith('location-527');
  });

  it('drops a pending page after invalidate, as if the filter changed during a held key', async () => {
    const pending = deferred<BrowsePage>();
    const onPage = vi.fn<FocusNavigationAttempt['onPage']>();
    const onSelect = vi.fn<FocusNavigationAttempt['onSelect']>();
    const controller = new FocusNavigationController();
    const navigation = controller.navigateTo(
      512,
      attempt({ readPage: () => pending.promise, onPage, onSelect }),
    );
    controller.invalidate(null);
    pending.resolve(page(510, [asset(510), asset(511), asset(512), asset(513), asset(514)]));
    await navigation;
    expect(onPage).not.toHaveBeenCalled();
    expect(onSelect).not.toHaveBeenCalled();
  });

  it('wraps a negative catalogue index to the last image', async () => {
    const onSelect = vi.fn<FocusNavigationAttempt['onSelect']>();
    const controller = new FocusNavigationController();
    await controller.navigateTo(
      -1,
      attempt({
        total: 3,
        wrap: true,
        findLoadedAsset: (layoutIndex) => asset(layoutIndex),
        onSelect,
      }),
    );
    expect(onSelect).toHaveBeenCalledWith('location-2');
  });

  it('clamps a negative catalogue index when wrap is off', async () => {
    const onSelect = vi.fn<FocusNavigationAttempt['onSelect']>();
    const controller = new FocusNavigationController();
    await controller.navigateTo(-1, attempt({ total: 3, findLoadedAsset: () => asset(0), onSelect }));
    expect(onSelect).toHaveBeenCalledWith('location-0');
  });
});

describe('resolveFocusIndex', () => {
  it('uses Euclidean remainder so JavaScript modulo wrap is not negative', () => {
    expect(resolveFocusIndex(-1, 4, true)).toBe(3);
    expect(resolveFocusIndex(4, 4, true)).toBe(0);
    expect(resolveFocusIndex(-1, 4, false)).toBe(0);
  });
});
