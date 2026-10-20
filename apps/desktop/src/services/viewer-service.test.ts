import type { ViewerSessionPage } from '@infinite-viewer/contracts';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { listen } from '@tauri-apps/api/event';

import { subscribeViewerSession } from './viewer-service';

// This file replaces imports that other unit tests can already have loaded.
vi.hoisted(() => vi.resetModules());
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn<typeof listen>() }));

function sessionPage(): ViewerSessionPage {
  return {
    publicationRevision: 1,
    snapshot: {
      sessionId: 'session-1',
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

afterEach(() => {
  vi.restoreAllMocks();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

describe('subscribeViewerSession native boundary', () => {
  it('validates publication order on native events before handing a page to the chrome', async () => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    let deliver: ((payload: unknown) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (_event, handler) => {
      deliver = (payload) => handler({ event: 'viewer://snapshot', id: 1, payload });
      return () => undefined;
    });
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const onPage = vi.fn<(page: ViewerSessionPage) => void>();
    const stop = await subscribeViewerSession(onPage);
    deliver?.({ ...sessionPage(), publicationRevision: Number.MAX_SAFE_INTEGER + 1 });
    deliver?.({ snapshot: sessionPage().snapshot, items: [] });
    expect(onPage).not.toHaveBeenCalled();
    expect(warn).toHaveBeenCalledTimes(2);
    deliver?.(sessionPage());
    expect(onPage).toHaveBeenCalledExactlyOnceWith(sessionPage());
    stop();
  });
  it('does not subscribe or reject outside Tauri', async () => {
    const onPage = vi.fn<(page: ViewerSessionPage) => void>();
    const unlisten = await subscribeViewerSession(onPage);
    expect(onPage).not.toHaveBeenCalled();
    expect(() => unlisten()).not.toThrow();
  });

  it('does not treat a browser window without internals as native', async () => {
    vi.stubGlobal('window', {});
    const onPage = vi.fn<(page: ViewerSessionPage) => void>();
    const unlisten = await subscribeViewerSession(onPage);
    expect(onPage).not.toHaveBeenCalled();
    unlisten();
    onPage(sessionPage());
    expect(onPage).toHaveBeenCalledOnce();
  });
});
