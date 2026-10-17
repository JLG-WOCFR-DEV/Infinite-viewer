import type { ViewerSessionPage, ViewerSessionRetirement } from '@infinite-viewer/contracts';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  applyViewerSessionPage,
  retireActiveViewerSession,
  attachViewerSessionListener,
  type ViewerSessionListenerAttempt,
} from './use-viewer-session';
import { useViewerStore } from '../stores/use-viewer-store';
import { useLibraryStore } from '../stores/use-library-store';
import * as viewerService from '../services/viewer-service';

let publicationRevision = 0;
beforeEach(() => {
  publicationRevision = 0;
  useViewerStore.setState({ snapshot: null, publicationRevision: 0 });
});
function sessionPage(sessionId: string): ViewerSessionPage {
  return {
    publicationRevision: ++publicationRevision,
    snapshot: {
      sessionId,
      contentRevision: 1,
      sequence: 1,
      contextKind: 'folder',
      mode: 'photo',
      requestedItemId: null,
      presentedItemId: null,
      total: 0,
      index: null,
      orderReady: true,
      canPrevious: false,
      canNext: false,
      loading: 'ready',
    },
    items: [],
  };
}

it('ignores a queued page from a retired file session after a source takes ownership', async () => {
  const previous = sessionPage('retired-file-session');
  applyViewerSessionPage(previous);
  expect(useViewerStore.getState().snapshot?.sessionId).toBe('retired-file-session');
  await retireActiveViewerSession();
  expect(useLibraryStore.getState().rootId).toBeNull();
  useLibraryStore.getState().setLibrary({
    rootId: 'current-real-root',
    rootPath: 'Current',
    total: 0,
    offset: 0,
    assets: [],
    issues: [],
    scanSummary: null,
  });
  applyViewerSessionPage(previous);
  expect(useViewerStore.getState().snapshot).toBeNull();
  expect(useLibraryStore.getState().rootId).toBe('current-real-root');
  applyViewerSessionPage(sessionPage('new-file-session'));
  expect(useViewerStore.getState().snapshot?.sessionId).toBe('new-file-session');
  useViewerStore.setState({ snapshot: null, publicationRevision: 0 });
});

it('preserves a new file session delivered before retirement acknowledgement', async () => {
  const previous = sessionPage('previous-retirement-race');
  const fence = ++publicationRevision;
  const next = sessionPage('next-retirement-race');
  const acknowledgement = deferred<ViewerSessionRetirement | null>();
  const retire = vi.spyOn(viewerService, 'retireViewerSession').mockReturnValueOnce(acknowledgement.promise);
  try {
    applyViewerSessionPage(previous);
    const closing = retireActiveViewerSession();
    applyViewerSessionPage(next);
    acknowledgement.resolve({ retiredSessionId: previous.snapshot.sessionId, publicationRevision: fence });
    await closing;
    expect(useViewerStore.getState().snapshot?.sessionId).toBe(next.snapshot.sessionId);
    expect(useLibraryStore.getState().rootId).toBe(next.snapshot.sessionId);
    applyViewerSessionPage(previous);
    expect(useViewerStore.getState().snapshot?.sessionId).toBe(next.snapshot.sessionId);
  } finally {
    retire.mockRestore();
    useViewerStore.setState({ snapshot: null, publicationRevision: 0 });
  }
});

function deferred<T>(): {
  readonly promise: Promise<T>;
  readonly resolve: (value: T) => void;
  readonly reject: (error: unknown) => void;
} {
  let resolvePromise: ((value: T) => void) | null = null;
  let rejectPromise: ((error: unknown) => void) | null = null;
  const promise = new Promise<T>((resolve, reject) => {
    resolvePromise = resolve;
    rejectPromise = reject;
  });
  return {
    promise,
    resolve: (value) => {
      if (!resolvePromise) throw new TypeError('Deferred promise is not initialized.');
      resolvePromise(value);
    },
    reject: (error) => {
      if (!rejectPromise) throw new TypeError('Deferred promise is not initialized.');
      rejectPromise(error);
    },
  };
}

function attempt(overrides: Partial<ViewerSessionListenerAttempt> = {}): ViewerSessionListenerAttempt {
  return {
    isCurrent: () => true,
    subscribe: async () => () => undefined,
    applyPage: vi.fn<ViewerSessionListenerAttempt['applyPage']>(),
    onSubscribeError: vi.fn<ViewerSessionListenerAttempt['onSubscribeError']>(),
    ...overrides,
  };
}

describe('attachViewerSessionListener', () => {
  it('unsubscribes when the listener resolves after unmount and ignores the late page', async () => {
    const subscription = deferred<() => void>();
    const unlisten = vi.fn<() => void>();
    let deliver: ((page: ViewerSessionPage) => void) | undefined;
    const run = attempt({
      isCurrent: () => false,
      subscribe: async (onPage) => {
        deliver = onPage;
        return subscription.promise;
      },
    });

    const attached = attachViewerSessionListener(run);
    subscription.resolve(unlisten);
    const stop = await attached;

    expect(unlisten).toHaveBeenCalledOnce();
    deliver?.(sessionPage('late'));
    expect(run.applyPage).not.toHaveBeenCalled();
    stop();
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it('does not apply a snapshot delivered after the owner unmounts', async () => {
    let deliver: ((page: ViewerSessionPage) => void) | undefined;
    const unlisten = vi.fn<() => void>();
    let current = true;
    const run = attempt({
      isCurrent: () => current,
      subscribe: async (onPage) => {
        deliver = onPage;
        return unlisten;
      },
    });

    const stop = await attachViewerSessionListener(run);
    current = false;
    stop();
    deliver?.(sessionPage('stale'));

    expect(unlisten).toHaveBeenCalledOnce();
    expect(run.applyPage).not.toHaveBeenCalled();
  });

  it('reports a subscription failure only while the owner is mounted', async () => {
    const mounted = attempt({
      subscribe: async () => {
        throw new Error('listen failed');
      },
    });
    await attachViewerSessionListener(mounted);
    expect(mounted.onSubscribeError).toHaveBeenCalledWith(
      expect.objectContaining({ message: 'listen failed' }),
    );

    const unmounted = attempt({
      isCurrent: () => false,
      subscribe: async () => {
        throw new Error('listen failed after unmount');
      },
    });
    await attachViewerSessionListener(unmounted);
    expect(unmounted.onSubscribeError).not.toHaveBeenCalled();
  });

  it('keeps only the latest mount during a development remount', async () => {
    const firstUnlisten = vi.fn<() => void>();
    const secondUnlisten = vi.fn<() => void>();
    const firstSubscribe = deferred<() => void>();
    let secondDeliver: ((page: ViewerSessionPage) => void) | undefined;
    let firstCurrent = true;
    const first = attempt({
      isCurrent: () => firstCurrent,
      subscribe: async () => firstSubscribe.promise,
    });
    const second = attempt({
      subscribe: async (onPage) => {
        secondDeliver = onPage;
        return secondUnlisten;
      },
    });

    const firstAttached = attachViewerSessionListener(first);
    firstCurrent = false;
    const secondStop = await attachViewerSessionListener(second);
    firstSubscribe.resolve(firstUnlisten);
    await firstAttached;

    expect(firstUnlisten).toHaveBeenCalledOnce();
    const secondPage = sessionPage('second');
    secondDeliver?.(secondPage);
    expect(first.applyPage).not.toHaveBeenCalled();
    expect(second.applyPage).toHaveBeenCalledWith(secondPage);
    secondStop();
    expect(secondUnlisten).toHaveBeenCalledOnce();
  });
});
