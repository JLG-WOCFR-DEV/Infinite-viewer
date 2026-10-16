import type {
  ChosenSource,
  ScanFolderResult,
  SourceFolderBatch,
  SourceFolderIntake,
} from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';
import { SourceManagement, type SourceManagementPorts } from './source-management';

const id = (n: number) => `00000000-0000-4000-8000-${n.toString().padStart(12, '0')}`;
const source = (n: number): ChosenSource => ({
  rootId: id(n),
  name: `Dossier ${n}`,
  position: n,
  chosenAtMs: 1,
  depth: 'direct',
  available: true,
});
const sources = [source(1), source(2), source(3), source(4)];
const batch: SourceFolderBatch = {
  batchGrantId: id(50),
  sourceIds: sources.map((item) => item.rootId),
  chosenSources: sources,
  scanGrants: sources.map((item, n) => ({ rootId: item.rootId, folderGrantId: id(60 + n), depth: 'direct' })),
};
const result = (rootId: string): ScanFolderResult => ({
  rootId,
  rootPath: 'fixture',
  scanId: id(90),
  discoveredCount: 1,
  skippedCount: 0,
  issueCount: 0,
  removedLocationCount: 0,
  recoveredFromScanId: null,
  issues: [],
});
function setup(overrides: Partial<SourceManagementPorts> = {}) {
  const discard = vi.fn<SourceManagementPorts['discard']>(async () => false);
  const scan = vi.fn<SourceManagementPorts['scan']>(async (grant) => result(grant.rootId));
  const ports: SourceManagementPorts = {
    list: async () => sources,
    choose: async () => ({ batchGrantId: batch.batchGrantId, viewerOpenRevision: 7 }),
    prepare: async () => batch,
    discard,
    scan,
    remove: async (rootId) => ({
      rootId,
      removed: true,
      watchStopped: true,
      cancelledScanCount: 1,
      discardedGrantCount: 1,
      chosenSources: sources.filter((item) => item.rootId !== rootId),
    }),
    ...overrides,
  };
  return { controller: new SourceManagement(ports), discard, scan };
}
const tick = async () => {
  for (let n = 0; n < 5; n += 1) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- Flush dependent promise continuations without timers.
    await Promise.resolve();
  }
};

describe('source management ownership and independent admission', () => {
  it('admits an external batch without opening the picker and exposes its original open intent', async () => {
    const intake = { batchGrantId: batch.batchGrantId, viewerOpenRevision: 42 };
    const choose = vi.fn<SourceManagementPorts['choose']>(async () => null);
    const prepare = vi.fn<SourceManagementPorts['prepare']>(async () => batch);
    const prepared = vi.fn<(batch: SourceFolderBatch, intake: SourceFolderIntake) => void>();
    const { controller } = setup({ choose, prepare });
    expect(await controller.ingest(intake, async () => undefined, prepared)).toEqual(batch.sourceIds);
    expect(choose).not.toHaveBeenCalled();
    expect(prepare).toHaveBeenCalledExactlyOnceWith(intake.batchGrantId);
    expect(prepared).toHaveBeenCalledExactlyOnceWith(batch, intake);
  });

  it('discards a batch exactly once when preparation fails', async () => {
    const { controller, discard, scan } = setup({
      prepare: async () => {
        throw new Error('Source access lost');
      },
    });
    expect(await controller.add(async () => undefined)).toEqual([]);
    expect(scan).not.toHaveBeenCalled();
    expect(discard).toHaveBeenCalledExactlyOnceWith(batch.batchGrantId);
    expect(controller.getSnapshot()).toMatchObject({ stage: 'idle', error: 'Source access lost' });
  });

  it('discards a picker response received after stop without preparing it', async () => {
    const picker = Promise.withResolvers<SourceFolderIntake | null>();
    const prepare = vi.fn<SourceManagementPorts['prepare']>(async () => batch);
    const { controller, discard, scan } = setup({ choose: () => picker.promise, prepare });
    const adding = controller.add(async () => undefined);
    controller.stop();
    picker.resolve({ batchGrantId: batch.batchGrantId, viewerOpenRevision: 7 });
    expect(await adding).toEqual([]);
    expect(prepare).not.toHaveBeenCalled();
    expect(scan).not.toHaveBeenCalled();
    expect(discard).toHaveBeenCalledExactlyOnceWith(batch.batchGrantId);
  });

  it('rejects and releases an external batch while another admission is running', async () => {
    const picker = Promise.withResolvers<SourceFolderIntake | null>();
    const { controller, discard, scan } = setup({ choose: () => picker.promise });
    const adding = controller.add(async () => undefined);
    const incoming = { batchGrantId: id(99), viewerOpenRevision: 8 };
    expect(await controller.ingest(incoming, async () => undefined)).toEqual([]);
    expect(discard).toHaveBeenCalledExactlyOnceWith(incoming.batchGrantId);
    expect(controller.getSnapshot().error).toContain('déjà en cours');
    picker.resolve(null);
    await adding;
    expect(scan).not.toHaveBeenCalled();
  });

  it('bounds admission to two scans and returns successes in picker order rather than completion order', async () => {
    const pending = sources.map(() => Promise.withResolvers<ScanFolderResult>());
    const requests: string[] = [];
    const { controller, discard } = setup({
      scan: (grant) => {
        requests.push(grant.rootId);
        return pending[Number(grant.rootId.slice(-1)) - 1]!.promise;
      },
    });
    const opened: string[] = [];
    const adding = controller.add(async (scan) => {
      opened.push(scan.rootId);
    });
    await tick();
    expect(requests).toEqual([id(1), id(2)]);
    pending[1]!.resolve(result(id(2)));
    await tick();
    expect(requests).toEqual([id(1), id(2), id(3)]);
    pending[2]!.resolve(result(id(3)));
    await tick();
    expect(requests).toHaveLength(4);
    pending[3]!.resolve(result(id(4)));
    pending[0]!.resolve(result(id(1)));
    expect(await adding).toEqual(batch.sourceIds);
    expect(opened[0]).toBe(id(2));
    expect(controller.getSnapshot().stage).toBe('idle');
    expect(discard).toHaveBeenCalledTimes(5);
  });

  it('keeps a failed source visible while the other worker completes remaining sources', async () => {
    const { controller } = setup({
      scan: async (grant) => {
        if (grant.rootId === id(1)) throw new Error('slow disk unavailable');
        return result(grant.rootId);
      },
    });
    expect(await controller.add(async () => undefined)).toEqual([id(2), id(3), id(4)]);
    expect(controller.getSnapshot().scans[0]).toMatchObject({
      rootId: id(1),
      state: 'error',
      error: 'slow disk unavailable',
    });
    expect(controller.getSnapshot().sources).toEqual(sources);
  });

  it('removes and aborts one source without accepting its late completion or blocking other roots', async () => {
    const pending = Promise.withResolvers<ScanFolderResult>();
    let signal: AbortSignal | undefined;
    const { controller } = setup({
      scan: (grant, _progress, abort) => {
        if (grant.rootId !== id(1)) return Promise.resolve(result(grant.rootId));
        signal = abort;
        return pending.promise;
      },
    });
    const completed = vi.fn<(value: ScanFolderResult) => Promise<void>>(async () => undefined);
    const adding = controller.add(completed);
    await tick();
    const removed = vi.fn<(rootId: string) => Promise<void>>(async () => undefined);
    await controller.remove(id(1), removed);
    expect(signal?.aborted).toBe(true);
    expect(removed).toHaveBeenCalledExactlyOnceWith(id(1));
    pending.resolve(result(id(1)));
    expect(await adding).toEqual([id(2), id(3), id(4)]);
    expect(completed.mock.calls.map(([value]) => value.rootId)).not.toContain(id(1));
  });

  it('does not let a list read started during removal restore the removed source', async () => {
    const removal = Promise.withResolvers<Awaited<ReturnType<SourceManagementPorts['remove']>>>();
    const listing = Promise.withResolvers<ReadonlyArray<ChosenSource>>();
    const { controller } = setup({ list: () => listing.promise, remove: () => removal.promise });
    const removing = controller.remove(id(1), async () => undefined);
    const refreshing = controller.refresh();
    removal.resolve({
      rootId: id(1),
      removed: true,
      watchStopped: true,
      cancelledScanCount: 0,
      discardedGrantCount: 0,
      chosenSources: sources.slice(1),
    });
    await removing;
    listing.resolve(sources);
    await refreshing;
    expect(controller.getSnapshot().sources).toEqual(sources.slice(1));
    expect(controller.getSnapshot().loading).toBe(false);
  });

  it('discards a late preparation after stop and never starts scans or opens a root', async () => {
    const preparation = Promise.withResolvers<SourceFolderBatch>();
    const { controller, scan, discard } = setup({ prepare: () => preparation.promise });
    const complete = vi.fn<(value: ScanFolderResult) => Promise<void>>(async () => undefined);
    const adding = controller.add(complete);
    await tick();
    controller.stop();
    preparation.resolve(batch);
    expect(await adding).toEqual([]);
    expect(scan).not.toHaveBeenCalled();
    expect(complete).not.toHaveBeenCalled();
    expect(discard.mock.calls.map(([grant]) => grant)).toEqual([
      ...batch.scanGrants.map((grant) => grant.folderGrantId),
      batch.batchGrantId,
    ]);
  });

  it('ignores a late removal acknowledgement after stop', async () => {
    const pending = Promise.withResolvers<Awaited<ReturnType<SourceManagementPorts['remove']>>>();
    const { controller } = setup({ remove: () => pending.promise });
    await controller.refresh();
    const removed = vi.fn<(rootId: string) => Promise<void>>(async () => undefined);
    const removing = controller.remove(id(1), removed);
    controller.stop();
    pending.resolve({
      rootId: id(1),
      removed: true,
      watchStopped: true,
      cancelledScanCount: 0,
      discardedGrantCount: 0,
      chosenSources: sources.slice(1),
    });
    await removing;
    expect(removed).not.toHaveBeenCalled();
    expect(controller.getSnapshot().removingRootId).toBeNull();
  });

  it('treats picker cancellation as an idle state and prevents duplicate picker requests', async () => {
    const picker = Promise.withResolvers<SourceFolderIntake | null>();
    const choose = vi.fn<SourceManagementPorts['choose']>(() => picker.promise);
    const { controller, scan } = setup({ choose });
    const adding = controller.add(async () => undefined);
    expect(await controller.add(async () => undefined)).toEqual([]);
    picker.resolve(null);
    expect(await adding).toEqual([]);
    expect(choose).toHaveBeenCalledTimes(1);
    expect(scan).not.toHaveBeenCalled();
    expect(controller.getSnapshot()).toMatchObject({ stage: 'idle', error: null });
  });
});
