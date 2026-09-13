import type { ViewerSessionPage } from '@infinite-viewer/contracts';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { subscribeViewerSession } from './viewer-service';

function sessionPage(): ViewerSessionPage {
  return {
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
  vi.unstubAllGlobals();
});

describe('subscribeViewerSession native boundary', () => {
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
