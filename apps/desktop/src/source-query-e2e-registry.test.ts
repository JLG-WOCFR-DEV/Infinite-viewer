import { afterEach, describe, expect, it, vi } from 'vitest';
import { SourceQueryWorkspace, type SourceQueryWorkspacePorts } from './source-query-workspace';
import {
  registerSourceQueryForE2E,
  sourceQueryForE2E,
  sourceQueryReadStateForE2E,
} from './source-query-e2e-registry';
import {
  armSourceQueryResumeBarrier,
  getSourceQueryResumeBarrier,
  holdSourceQuerySelectionForE2E,
  releaseSourceQueryResumeBarrier,
} from './source-query-resume-e2e-barrier';

const QUERY = '00000000-0000-4000-8000-000000000001';
const ROOT = '00000000-0000-4000-8000-000000000002';
const cleanups: Array<() => void> = [];
function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((complete) => {
    resolve = complete;
  });
  return { promise, resolve };
}
function fixture() {
  let revision = 7;
  let pageHold: Promise<void> | null = null;
  let fail = false;
  const query = () => ({ queryId: QUERY, revision, sourceIds: [ROOT] });
  const page = vi.fn<SourceQueryWorkspacePorts['page']>(async ({ offset }) => {
    if (pageHold) await pageHold;
    if (fail) throw new Error('page read failed');
    return { queryId: QUERY, revision, offset, total: 0, catalogTotal: 0, items: [] };
  });
  const workspace = new SourceQueryWorkspace({
    read: async () => query(),
    create: async () => query(),
    members: async () => query(),
    page,
    selection: async () =>
      holdSourceQuerySelectionForE2E(async () => ({
        queryId: QUERY,
        revision,
        total: 0,
        selectedItemIds: [],
        activeItemId: null,
        activeIndex: null,
        selectionAnchorItemId: null,
      })),
    items: async () => [],
  });
  return {
    workspace,
    page,
    advance(hold: Promise<void> | null = null) {
      revision += 1;
      pageHold = hold;
    },
    fail() {
      fail = true;
    },
  };
}
function register(workspace: SourceQueryWorkspace) {
  vi.stubEnv('MODE', 'e2e');
  const stop = registerSourceQueryForE2E(workspace);
  expect(stop).toBeTypeOf('function');
  if (stop) cleanups.push(stop);
  return stop!;
}
afterEach(() => {
  for (const stop of cleanups.splice(0).toReversed()) stop();
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});

describe('source query E2E registry without diagnostic tracing', () => {
  it('does not register or wrap the application in production, even with an override', () => {
    vi.stubEnv('MODE', 'production');
    vi.stubEnv('VITE_INFINITE_VIEWER_E2E', '1');
    const { workspace } = fixture();
    const resume = vi.spyOn(workspace, 'resume');
    expect(registerSourceQueryForE2E(workspace)).toBeUndefined();
    expect(workspace).toHaveProperty('resume', resume);
    expect(sourceQueryForE2E()).toBeNull();
  });

  it('waits for the accepted refreshed page and exposes a failed read without accepting its revision', async () => {
    const test = fixture();
    register(test.workspace);
    await test.workspace.open([ROOT]);
    const hold = deferred();
    test.advance(hold.promise);
    const refresh = test.workspace.refresh();
    try {
      await vi.waitFor(() =>
        expect(test.page).toHaveBeenLastCalledWith(expect.objectContaining({ expectedRevision: 8 })),
      );
      expect(sourceQueryReadStateForE2E()).toEqual({ revision: 7, loading: true, failed: false });
    } finally {
      hold.resolve();
    }
    await refresh;
    expect(sourceQueryReadStateForE2E()).toEqual({ revision: 8, loading: false, failed: false });
    test.advance();
    test.fail();
    await test.workspace.refresh();
    expect(sourceQueryReadStateForE2E()).toEqual({ revision: 8, loading: false, failed: true });
  });

  it('keeps the real response barrier around resume and restores the original method on unregister', async () => {
    const values = new Map<string, string>();
    vi.stubGlobal('window', {
      localStorage: {
        getItem: (key: string) => values.get(key) ?? null,
        setItem: (key: string, value: string) => {
          values.set(key, value);
        },
        removeItem: (key: string) => {
          values.delete(key);
        },
      },
    });
    const { workspace } = fixture();
    const resume = vi.spyOn(workspace, 'resume');
    const stop = register(workspace);
    armSourceQueryResumeBarrier();
    const delivered = vi.fn<(result: boolean) => void>();
    const pending = workspace
      .resume({
        version: 1,
        queryId: QUERY,
        filter: { minimumRating: null, favoriteOnly: false, label: null },
        sort: { field: 'name', direction: 'asc' },
        activeItemId: null,
        activeIndex: null,
        pageOffset: 0,
        layout: 'grid',
      })
      .then((result) => {
        delivered(result);
        return result;
      });
    await vi.waitFor(() => expect(getSourceQueryResumeBarrier().stage).toBe('waiting'));
    expect(delivered).not.toHaveBeenCalled();
    expect(releaseSourceQueryResumeBarrier()).toBe(true);
    expect(await pending).toBe(true);
    expect(delivered).toHaveBeenCalledExactlyOnceWith(true);
    expect(sourceQueryForE2E()).toBe(workspace);
    stop();
    expect(workspace).toHaveProperty('resume', resume);
    expect(sourceQueryForE2E()).toBeNull();
  });
});
