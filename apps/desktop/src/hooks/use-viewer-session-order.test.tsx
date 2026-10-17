// @vitest-environment jsdom
import type { ViewerSessionPage } from '@infinite-viewer/contracts';
import { act, createElement, useEffect } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import * as service from '../services/viewer-service';
import { useLibraryStore } from '../stores/use-library-store';
import { useViewerStore } from '../stores/use-viewer-store';
import { applyViewerSessionPage, retireActiveViewerSession, useViewerSession } from './use-viewer-session';

vi.mock('../services/viewer-service', () => ({
  consumePendingViewerOpen: vi.fn<typeof service.consumePendingViewerOpen>(),
  chooseViewerImage: vi.fn<typeof service.chooseViewerImage>(),
  navigateViewer: vi.fn<typeof service.navigateViewer>(),
  subscribeViewerSession: vi.fn<typeof service.subscribeViewerSession>(),
  retireViewerSession: vi.fn<typeof service.retireViewerSession>(),
}));

function page(sessionId: string, sequence: number, publicationRevision = sequence): ViewerSessionPage {
  return {
    publicationRevision,
    snapshot: {
      sessionId,
      sequence,
      contentRevision: 1,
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
let root: Root;
let container: HTMLDivElement;
let session: ReturnType<typeof useViewerSession>;
function Surface() {
  const current = useViewerSession();
  useEffect(() => {
    session = current;
  }, [current]);
  return null;
}
beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  useViewerStore.setState({ snapshot: null, publicationRevision: 0 });
  vi.mocked(service.subscribeViewerSession).mockResolvedValue(() => undefined);
  vi.mocked(service.consumePendingViewerOpen).mockResolvedValue(null);
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useViewerStore.setState({ snapshot: null, publicationRevision: 0 });
  vi.unstubAllGlobals();
});

it('does not replace a newer chosen file with the delayed startup response', async () => {
  const pending = Promise.withResolvers<ViewerSessionPage | null>();
  vi.mocked(service.consumePendingViewerOpen).mockReturnValue(pending.promise);
  const chosen = page('chosen-after-startup', 1, 2);
  vi.mocked(service.chooseViewerImage).mockResolvedValue(chosen);
  await act(async () => root.render(createElement(Surface)));
  await act(async () => session.openImage());
  expect(useViewerStore.getState().snapshot?.sessionId).toBe(chosen.snapshot.sessionId);
  await act(async () => pending.resolve(page('old-startup-file', 1)));
  expect(useViewerStore.getState().snapshot?.sessionId).toBe(chosen.snapshot.sessionId);
  expect(useLibraryStore.getState().rootId).toBe(chosen.snapshot.sessionId);
});

it('keeps the source chosen after retirement even when the old file was never shown', async () => {
  const pending = Promise.withResolvers<ViewerSessionPage | null>();
  vi.mocked(service.consumePendingViewerOpen).mockReturnValue(pending.promise);
  vi.mocked(service.retireViewerSession).mockResolvedValue({
    publicationRevision: 5,
    retiredSessionId: 'unseen-file',
  });
  await act(async () => root.render(createElement(Surface)));
  await act(async () => retireActiveViewerSession());
  useLibraryStore.getState().setLibrary({
    rootId: 'chosen-source',
    rootPath: 'Source',
    total: 0,
    offset: 0,
    assets: [],
    issues: [],
    scanSummary: null,
  });
  await act(async () => pending.resolve(page('unseen-file', 1, 4)));
  expect(useViewerStore.getState().snapshot).toBeNull();
  expect(useLibraryStore.getState().rootId).toBe('chosen-source');
  applyViewerSessionPage(page('new-explicit-file', 1, 6));
  expect(useViewerStore.getState().snapshot?.sessionId).toBe('new-explicit-file');
});

it('keeps the newest metadata even when navigation sequence is unchanged', () => {
  const asset = {
    rootId: 'metadata-file',
    assetId: 'item',
    locationKey: 'item',
    layoutIndex: 0,
    relativePath: 'image.png',
    fileName: 'image.png',
    mediaType: 'image/png',
    width: 8,
    height: 6,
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
  applyViewerSessionPage({ ...page('metadata-file', 1, 3), items: [asset] });
  applyViewerSessionPage({ ...page('metadata-file', 1, 2), items: [{ ...asset, width: 4, height: 3 }] });
  expect(useLibraryStore.getState().assets[0]?.width).toBe(8);
});

it('does not reapply the same event and command acknowledgement', () => {
  const published = page('duplicated-file', 1);
  const changed = vi.fn<() => void>();
  const stop = useLibraryStore.subscribe(changed);
  try {
    applyViewerSessionPage(published);
    changed.mockClear();
    applyViewerSessionPage(published);
    expect(changed).not.toHaveBeenCalled();
  } finally {
    stop();
  }
});

it('applies a late current-session update through the real subscription boundary', async () => {
  let deliver: ((page: ViewerSessionPage) => void) | undefined;
  vi.mocked(service.subscribeViewerSession).mockImplementation(async (onPage) => {
    deliver = onPage;
    return () => undefined;
  });
  await act(async () => root.render(createElement(Surface)));
  await act(async () => deliver?.(page('event-file', 3, 9)));
  await act(async () => deliver?.(page('event-file', 2, 8)));
  expect(useViewerStore.getState().snapshot?.sequence).toBe(3);
});

it('does not roll back a newer navigation snapshot when an older event arrives', () => {
  const newer = page('same-file-session', 7);
  applyViewerSessionPage(newer);
  applyViewerSessionPage(page('same-file-session', 4));
  expect(useViewerStore.getState().snapshot).toEqual(newer.snapshot);
});
