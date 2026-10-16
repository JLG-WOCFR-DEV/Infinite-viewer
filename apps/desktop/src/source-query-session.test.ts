import type { SourceQuery, SourceQueryPage, SourceQueryPageRequest } from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';
import {
  SourceQuerySession,
  sourceQueryViewportContext,
  type SourceQueryReader,
} from './source-query-session';

const A = '00000000-0000-4000-8000-000000000001';
const B = '00000000-0000-4000-8000-000000000002';
const ROOT = '00000000-0000-4000-8000-000000000003';
const header = (queryId = A, revision = 1): SourceQuery => ({ queryId, revision, sourceIds: [ROOT] });
const page = (request: SourceQueryPageRequest, total = 0): SourceQueryPage => ({
  queryId: request.queryId,
  revision: request.expectedRevision,
  offset: request.offset,
  total,
  catalogTotal: total,
  items: [],
});
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (cause: unknown) => void;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

describe('source query session ownership', () => {
  it('rereads the authoritative result revision after a mutation and retains the requested window size', async () => {
    let revision = 1;
    const read = vi.fn<SourceQueryReader['read']>(async () => header(A, revision));
    const fetch = vi.fn<SourceQueryReader['page']>(async (request) => page(request));
    const session = new SourceQuerySession({ read, page: fetch });
    await session.open(A, undefined, 1024);
    revision = 8;
    await session.refresh();
    expect(read).toHaveBeenCalledTimes(2);
    expect(fetch.mock.calls[1]?.[0]).toMatchObject({ queryId: A, expectedRevision: 8, limit: 1024 });
    expect(sourceQueryViewportContext(session.getSnapshot())).toMatchObject({ queryId: A, revision: 8 });
  });

  it('does not page or publish a delayed header after another query opens', async () => {
    const old = deferred<SourceQuery>();
    const fetch = vi.fn<SourceQueryReader['page']>(async (request) => page(request));
    const session = new SourceQuerySession({
      read: (id) => (id === A ? old.promise : Promise.resolve(header(B))),
      page: fetch,
    });
    const opening = session.open(A);
    await session.open(B);
    old.resolve(header(A));
    await opening;
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(session.getSnapshot().page?.queryId).toBe(B);
  });

  it('keeps the newest native window when an older page arrives later', async () => {
    const old = deferred<SourceQueryPage>();
    let first = true;
    const session = new SourceQuerySession({
      read: async () => header(),
      page: async (request) => {
        if (first) {
          first = false;
          return old.promise;
        }
        return page(request);
      },
    });
    const opening = session.open(A);
    await Promise.resolve();
    await session.load(512, 512);
    old.resolve({ queryId: A, revision: 1, offset: 0, total: 0, catalogTotal: 0, items: [] });
    await opening;
    expect(session.getSnapshot().page?.offset).toBe(512);
  });

  it('does not publish a late failure after the session closes', async () => {
    const old = deferred<SourceQuery>();
    const session = new SourceQuerySession({
      read: () => old.promise,
      page: async (request) => page(request),
    });
    const opening = session.open(A);
    session.close();
    old.reject(new Error('late failure'));
    await opening;
    expect(session.getSnapshot()).toMatchObject({ queryId: null, page: null, error: null, loading: false });
  });

  it('reaches a surviving window after the result shrinks without merging per-root pages', async () => {
    const fetch = vi.fn<SourceQueryReader['page']>(async (request) => page(request, 20));
    const session = new SourceQuerySession({ read: async () => header(), page: fetch });
    await session.open(A);
    await session.load(100, 8);
    expect(fetch.mock.calls.slice(-2).map(([request]) => request.offset)).toEqual([100, 12]);
    expect(session.getSnapshot().page?.offset).toBe(12);
  });

  it('surfaces stale native rejection without converting it into a retry', async () => {
    const fetch = vi.fn<SourceQueryReader['page']>(async () => {
      throw new Error('revision changed');
    });
    const session = new SourceQuerySession({ read: async () => header(), page: fetch });
    await session.open(A);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(session.getSnapshot()).toMatchObject({ error: 'revision changed', loading: false, page: null });
    expect(sourceQueryViewportContext(session.getSnapshot())).toBeNull();
  });
});
