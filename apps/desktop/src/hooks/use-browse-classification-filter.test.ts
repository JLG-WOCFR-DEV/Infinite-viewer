import type { BrowsePage } from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';

import { BrowseFilterLoadController, type BrowseFilterLoadAttempt } from './use-browse-classification-filter';

const FILTER = { minimumRating: null, favoriteOnly: false, label: null } as const;

function deferred<T>(): {
  readonly promise: Promise<T>;
  readonly resolve: (value: T) => void;
} {
  let resolvePromise: ((value: T) => void) | null = null;
  const promise = new Promise<T>((resolve) => {
    resolvePromise = resolve;
  });
  return {
    promise,
    resolve: (value) => {
      if (!resolvePromise) throw new TypeError('Deferred promise is not initialized.');
      resolvePromise(value);
    },
  };
}

function pageFor(rootId: string): BrowsePage {
  return { rootId, offset: 0, total: 0, assets: [] };
}

function createAttempt(overrides: Partial<BrowseFilterLoadAttempt> = {}): BrowseFilterLoadAttempt {
  return {
    rootId: 'root',
    libraryReady: true,
    catalogRevision: 1,
    filter: FILTER,
    readPage: vi.fn<BrowseFilterLoadAttempt['readPage']>(async (rootId) => pageFor(rootId)),
    onIdle: vi.fn<BrowseFilterLoadAttempt['onIdle']>(),
    onLoading: vi.fn<BrowseFilterLoadAttempt['onLoading']>(),
    onPage: vi.fn<BrowseFilterLoadAttempt['onPage']>(),
    onError: vi.fn<BrowseFilterLoadAttempt['onError']>(),
    onSettled: vi.fn<BrowseFilterLoadAttempt['onSettled']>(),
    ...overrides,
  };
}

describe('BrowseFilterLoadController', () => {
  it('prevents a superseded filter request from publishing or settling stale state', async () => {
    const first = deferred<BrowsePage>();
    const second = deferred<BrowsePage>();
    const onPage = vi.fn<BrowseFilterLoadAttempt['onPage']>();
    const onSettled = vi.fn<BrowseFilterLoadAttempt['onSettled']>();
    const controller = new BrowseFilterLoadController();
    const firstAttempt = createAttempt({
      rootId: 'first-root',
      catalogRevision: 1,
      readPage: async () => first.promise,
      onPage,
      onSettled,
    });
    const secondAttempt = createAttempt({
      rootId: 'second-root',
      catalogRevision: 2,
      readPage: async () => second.promise,
      onPage,
      onSettled,
    });

    const firstLoad = controller.load(firstAttempt);
    const secondLoad = controller.load(secondAttempt);
    second.resolve(pageFor('second-root'));
    await secondLoad;
    first.resolve(pageFor('first-root'));
    await firstLoad;

    expect(onPage).toHaveBeenCalledTimes(1);
    expect(onPage).toHaveBeenCalledWith(pageFor('second-root'), 2);
    expect(onSettled).toHaveBeenCalledTimes(1);
  });

  it('clears transient state without reading when no ready root exists', async () => {
    const attempt = createAttempt({ rootId: null });
    const controller = new BrowseFilterLoadController();

    await controller.load(attempt);

    expect(attempt.onIdle).toHaveBeenCalledTimes(1);
    expect(attempt.readPage).not.toHaveBeenCalled();
    expect(attempt.onLoading).not.toHaveBeenCalled();
  });

  it('reports the current request error and settles its loading state', async () => {
    const attempt = createAttempt({
      readPage: async () => {
        throw new Error('catalog unavailable');
      },
    });
    const controller = new BrowseFilterLoadController();

    await controller.load(attempt);

    expect(attempt.onError).toHaveBeenCalledWith('catalog unavailable');
    expect(attempt.onSettled).toHaveBeenCalledTimes(1);
    expect(attempt.onPage).not.toHaveBeenCalled();
  });
});
