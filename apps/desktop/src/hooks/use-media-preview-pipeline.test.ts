// @vitest-environment jsdom

import type {
  BrowseAsset,
  MediaWorkerStatus,
  SequencedWorkerEvent,
  ViewportSyncResult,
  ViewportVisibilitySnapshot,
} from '@infinite-viewer/contracts';
import { act, createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { useMediaPreviewPipeline } from './use-media-preview-pipeline';
import {
  cancelMediaJob,
  loadCachedPreviewIntoViewport,
  pollMediaWorkerEvents,
  readMediaWorkerStatus,
  submitPreviewJob,
  subscribePreviewCache,
} from '../services/media-worker-service';
import { readViewportVisibility } from '../services/viewport-service';
import { useDiagnosticLogStore } from '../stores/use-diagnostic-log-store';
import { useLibraryStore } from '../stores/use-library-store';
import { useMediaWorkerStore } from '../stores/use-media-worker-store';

vi.mock('../services/media-worker-service', () => ({
  cancelMediaJob: vi.fn<typeof cancelMediaJob>(),
  loadCachedPreviewIntoViewport: vi.fn<typeof loadCachedPreviewIntoViewport>(),
  pollMediaWorkerEvents: vi.fn<typeof pollMediaWorkerEvents>(),
  readMediaWorkerStatus: vi.fn<typeof readMediaWorkerStatus>(),
  submitPreviewJob: vi.fn<typeof submitPreviewJob>(),
  subscribePreviewCache: vi.fn<typeof subscribePreviewCache>(),
}));
vi.mock('../services/viewport-service', () => ({
  readViewportVisibility: vi.fn<typeof readViewportVisibility>(),
}));

const ASSET: BrowseAsset = {
  assetId: 'asset-a',
  locationKey: 'location-a',
  rootId: 'root-a',
  layoutIndex: 0,
  relativePath: 'sample.png',
  fileName: 'sample.png',
  mediaType: 'image/png',
  width: 512,
  height: 384,
  rating: 0,
  favorite: false,
  label: null,
  missing: false,
  geometryRevision: 1,
  quarterTurns: 0,
  straightenDegrees: 0,
  crop: null,
  previewCachePath: 'preview-a.rgba',
  canvasRect: null,
};
const SYNC: ViewportSyncResult = {
  ready: true,
  backend: 'test',
  adapter: 'test',
  rendererGeneration: 1,
  instanceCount: 1,
  frameIndex: 1,
  lastFrameCpuMs: 0,
};
const EMPTY_SELECTION: ReadonlyArray<string> = [];
const sync = vi.fn<(result: ViewportSyncResult) => void>();
const markCached = vi.fn<(locationKey: string, path: string | null) => void>();
let root: Root | null = null;
let container: HTMLDivElement | null = null;

function pending<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((complete, fail) => {
    resolve = complete;
    reject = fail;
  });
  return { promise, resolve, reject };
}

function Pipeline({
  assets,
  rendererGeneration,
}: {
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly rendererGeneration: number;
}) {
  useMediaPreviewPipeline({
    assets,
    layoutMode: 'grid',
    activeItemId: null,
    selectedItemIds: EMPTY_SELECTION,
    rendererGeneration,
    onViewportSync: sync,
  });
  return null;
}

async function render(assets: ReadonlyArray<BrowseAsset>, rendererGeneration = 1) {
  if (!root) {
    container = document.createElement('div');
    document.body.append(container);
    root = createRoot(container);
  }
  const mounted = root;
  await act(async () => {
    mounted.render(createElement(Pipeline, { assets, rendererGeneration }));
  });
}

async function unmount() {
  const mounted = root;
  root = null;
  if (mounted)
    await act(async () => {
      mounted.unmount();
    });
}

beforeEach(() => {
  vi.resetAllMocks();
  vi.useFakeTimers();
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  const status = {
    ...useMediaWorkerStore.getInitialState().status,
    available: true,
    health: 'ready' as const,
  };
  useMediaWorkerStore.setState({ ...useMediaWorkerStore.getInitialState(), status }, true);
  useLibraryStore.setState({ ...useLibraryStore.getInitialState(), markPreviewCached: markCached }, true);
  useDiagnosticLogStore.setState(useDiagnosticLogStore.getInitialState(), true);
  vi.mocked(readMediaWorkerStatus).mockResolvedValue(status);
  vi.mocked(pollMediaWorkerEvents).mockResolvedValue([]);
  vi.mocked(readViewportVisibility).mockReturnValue(pending<ViewportVisibilitySnapshot>().promise);
  vi.mocked(subscribePreviewCache).mockResolvedValue(() => {});
  vi.mocked(cancelMediaJob).mockResolvedValue();
  vi.mocked(submitPreviewJob).mockResolvedValue('job-a');
});

afterEach(async () => {
  await unmount();
  container?.remove();
  container = null;
  useLibraryStore.setState(useLibraryStore.getInitialState(), true);
  useMediaWorkerStore.setState(useMediaWorkerStore.getInitialState(), true);
  useDiagnosticLogStore.setState(useDiagnosticLogStore.getInitialState(), true);
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('preview pipeline lifetime', () => {
  it('delivers a worker failure while its poll remains current', async () => {
    const event = {
      sequence: 1,
      workerGeneration: useMediaWorkerStore.getState().status.workerGeneration,
      event: { type: 'jobFailed', jobId: 'preview-job', retryable: true, code: 'queueFull' },
    } as const satisfies SequencedWorkerEvent;
    vi.mocked(pollMediaWorkerEvents).mockResolvedValueOnce([event]);
    await render([]);
    expect(useMediaWorkerStore.getState().failedJobs).toBe(1);
    expect(useMediaWorkerStore.getState().lastEvent).toEqual(event.event);
  });

  it('delivers a queued worker failure after the scene population changes during a status read', async () => {
    const previousStatus = pending<MediaWorkerStatus>();
    const replacementStatus = pending<MediaWorkerStatus>();
    const status = useMediaWorkerStore.getState().status;
    const event = {
      sequence: 1,
      workerGeneration: status.workerGeneration,
      event: { type: 'jobFailed', jobId: 'preview-job', retryable: true, code: 'queueFull' },
    } as const satisfies SequencedWorkerEvent;
    const queue: SequencedWorkerEvent[] = [event];
    vi.mocked(readMediaWorkerStatus)
      .mockReturnValueOnce(previousStatus.promise)
      .mockReturnValueOnce(replacementStatus.promise);
    // The native diagnostic queue drains when the command runs, even if its caller is later retired.
    vi.mocked(pollMediaWorkerEvents).mockImplementation(async () => queue.splice(0));
    await render([]);
    await render([ASSET]);
    await act(async () => {
      previousStatus.resolve(status);
    });
    await act(async () => {
      replacementStatus.resolve(status);
    });
    expect(useMediaWorkerStore.getState().failedJobs).toBe(1);
    expect(useMediaWorkerStore.getState().lastEvent).toEqual(event.event);
    expect(useMediaWorkerStore.getState().lastFailure).toEqual({ code: 'queueFull', retryable: true });
    expect(queue).toEqual([]);
  });

  it('delivers an already drained event whose reply arrives after a scene population change', async () => {
    const reply = pending<ReadonlyArray<SequencedWorkerEvent>>();
    const event = {
      sequence: 1,
      workerGeneration: useMediaWorkerStore.getState().status.workerGeneration,
      event: { type: 'jobFailed', jobId: 'preview-job', retryable: true, code: 'decodeFailed' },
    } as const satisfies SequencedWorkerEvent;
    vi.mocked(pollMediaWorkerEvents).mockReturnValueOnce(reply.promise);
    await render([]);
    expect(pollMediaWorkerEvents).toHaveBeenCalledOnce();
    await render([ASSET]);
    await act(async () => {
      reply.resolve([event]);
    });
    expect(useMediaWorkerStore.getState().failedJobs).toBe(1);
    expect(useMediaWorkerStore.getState().lastEvent).toEqual(event.event);
    expect(pollMediaWorkerEvents).toHaveBeenCalledOnce();
  });

  it('does not drain worker events after an unmounted status read completes', async () => {
    const reply = pending<MediaWorkerStatus>();
    const status = useMediaWorkerStore.getState().status;
    vi.mocked(readMediaWorkerStatus).mockReturnValueOnce(reply.promise);
    await render([]);
    await unmount();
    await act(async () => {
      reply.resolve(status);
    });
    expect(pollMediaWorkerEvents).not.toHaveBeenCalled();
    expect(useMediaWorkerStore.getState().lastEvent).toBeNull();
  });

  it('wakes an idle worker poll when assets arrive and keeps one active poll timer', async () => {
    await render([]);
    expect(readMediaWorkerStatus).toHaveBeenCalledOnce();
    await render([ASSET]);
    expect(readMediaWorkerStatus).toHaveBeenCalledTimes(2);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(349);
    });
    expect(readMediaWorkerStatus).toHaveBeenCalledTimes(2);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(readMediaWorkerStatus).toHaveBeenCalledTimes(3);
  });

  it('publishes a cache hit while its scene remains current', async () => {
    const cache = pending<ViewportSyncResult | null>();
    vi.mocked(loadCachedPreviewIntoViewport).mockReturnValue(cache.promise);
    await render([ASSET]);
    expect(loadCachedPreviewIntoViewport).toHaveBeenCalledOnce();
    await act(async () => {
      cache.resolve(SYNC);
    });
    expect(sync).toHaveBeenCalledExactlyOnceWith(SYNC);
    expect(submitPreviewJob).not.toHaveBeenCalled();
  });

  it.each(['hit', 'miss', 'failure'] as const)(
    'ignores a cache %s completed after unmount',
    async (outcome) => {
      const cache = pending<ViewportSyncResult | null>();
      vi.mocked(loadCachedPreviewIntoViewport).mockReturnValue(cache.promise);
      await render([ASSET]);
      expect(loadCachedPreviewIntoViewport).toHaveBeenCalledOnce();
      await unmount();
      await act(async () => {
        if (outcome === 'failure') cache.reject(new Error('cache unavailable'));
        else cache.resolve(outcome === 'hit' ? SYNC : null);
      });
      expect(sync).not.toHaveBeenCalled();
      expect(markCached).not.toHaveBeenCalled();
      expect(submitPreviewJob).not.toHaveBeenCalled();
    },
  );

  it('cancels a job whose submission completes after unmount', async () => {
    const submitted = pending<string>();
    vi.mocked(loadCachedPreviewIntoViewport).mockResolvedValue(null);
    vi.mocked(submitPreviewJob).mockReturnValue(submitted.promise);
    await render([ASSET]);
    expect(submitPreviewJob).toHaveBeenCalledOnce();
    await unmount();
    await act(async () => {
      submitted.resolve('late-job');
    });
    expect(cancelMediaJob).toHaveBeenCalledExactlyOnceWith('late-job');
  });

  it('does not publish a previous library cache hit into its replacement', async () => {
    const cache = pending<ViewportSyncResult | null>();
    const replacement = { ...ASSET, assetId: 'asset-b', locationKey: 'location-b', rootId: 'root-b' };
    const nextSync = { ...SYNC, frameIndex: 2 };
    vi.mocked(loadCachedPreviewIntoViewport).mockImplementation(({ assetId }) =>
      assetId === ASSET.assetId ? cache.promise : Promise.resolve(nextSync),
    );
    await render([ASSET]);
    await render([replacement]);
    expect(sync).toHaveBeenCalledExactlyOnceWith(nextSync);
    await act(async () => {
      cache.resolve(SYNC);
    });
    expect(sync).toHaveBeenCalledExactlyOnceWith(nextSync);
  });

  it.each(['hit', 'miss'] as const)(
    'keeps a current cache %s across a worker status refresh',
    async (outcome) => {
      const cache = pending<ViewportSyncResult | null>();
      vi.mocked(loadCachedPreviewIntoViewport).mockReturnValue(cache.promise);
      await render([ASSET]);
      await act(async () => {
        useMediaWorkerStore.getState().setStatus({ ...useMediaWorkerStore.getState().status });
      });
      await act(async () => {
        cache.resolve(outcome === 'hit' ? SYNC : null);
      });
      expect(loadCachedPreviewIntoViewport).toHaveBeenCalledOnce();
      expect(sync.mock.calls).toEqual(outcome === 'hit' ? [[SYNC]] : []);
      expect(submitPreviewJob).toHaveBeenCalledTimes(outcome === 'miss' ? 1 : 0);
    },
  );

  it('does not let an old failure invalidate a new request for the same asset', async () => {
    const oldCache = pending<ViewportSyncResult | null>();
    const newCache = pending<ViewportSyncResult | null>();
    vi.mocked(loadCachedPreviewIntoViewport)
      .mockReturnValueOnce(oldCache.promise)
      .mockReturnValueOnce(newCache.promise);
    await render([ASSET]);
    await render([]);
    await render([ASSET]);
    expect(loadCachedPreviewIntoViewport).toHaveBeenCalledTimes(2);
    await act(async () => {
      oldCache.reject(new Error('old cache failed'));
    });
    expect(markCached).not.toHaveBeenCalled();
    expect(submitPreviewJob).not.toHaveBeenCalled();
    await act(async () => {
      newCache.resolve(null);
    });
    expect(submitPreviewJob).toHaveBeenCalledOnce();
  });

  it('does not publish a cache reply from a replaced renderer', async () => {
    const oldCache = pending<ViewportSyncResult | null>();
    const nextSync = { ...SYNC, rendererGeneration: 2 };
    vi.mocked(loadCachedPreviewIntoViewport)
      .mockReturnValueOnce(oldCache.promise)
      .mockResolvedValue(nextSync);
    const assets = [ASSET];
    await render(assets);
    await render(assets, 2);
    expect(sync).toHaveBeenCalledExactlyOnceWith(nextSync);
    await act(async () => {
      oldCache.resolve(SYNC);
    });
    expect(sync).toHaveBeenCalledExactlyOnceWith(nextSync);
  });

  it('cancels a late job from a replaced worker generation', async () => {
    const submitted = pending<string>();
    vi.mocked(loadCachedPreviewIntoViewport).mockResolvedValue(null);
    vi.mocked(submitPreviewJob).mockReturnValue(submitted.promise);
    await render([ASSET]);
    expect(submitPreviewJob).toHaveBeenCalledOnce();
    await act(async () => {
      useMediaWorkerStore.getState().setStatus({
        ...useMediaWorkerStore.getState().status,
        workerGeneration: 2,
      });
    });
    await act(async () => {
      submitted.resolve('old-worker-job');
    });
    expect(cancelMediaJob).toHaveBeenCalledExactlyOnceWith('old-worker-job');
  });

  it('counts an unresolved cache request against the active job budget', async () => {
    const cache = pending<ViewportSyncResult | null>();
    const assets = Array.from({ length: 25 }, (_, index) => ({
      ...ASSET,
      assetId: `asset-${index}`,
      locationKey: `location-${index}`,
      layoutIndex: index,
    }));
    vi.mocked(loadCachedPreviewIntoViewport).mockImplementation(({ assetId }) =>
      assetId === 'asset-23' ? cache.promise : Promise.resolve(null),
    );
    vi.mocked(submitPreviewJob).mockImplementation(async ({ assetId }) => `job-${assetId}`);
    await render(assets);
    expect(loadCachedPreviewIntoViewport).toHaveBeenCalledTimes(24);
    expect(submitPreviewJob).toHaveBeenCalledTimes(23);
    await act(async () => {
      useMediaWorkerStore.getState().setStatus({ ...useMediaWorkerStore.getState().status });
    });
    expect(loadCachedPreviewIntoViewport).toHaveBeenCalledTimes(24);
    await act(async () => {
      cache.resolve(null);
    });
    expect(submitPreviewJob).toHaveBeenCalledTimes(24);
  });
});
