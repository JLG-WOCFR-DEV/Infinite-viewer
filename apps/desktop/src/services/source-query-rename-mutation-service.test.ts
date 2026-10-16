import { Effect, Either } from 'effect';
import { describe, expect, it, vi } from 'vitest';
import {
  createSourceQueryRenameMutator,
  type SourceQueryRenameMutationError,
} from './source-query-rename-mutation-service';

const id = (suffix: number) => `00000000-0000-4000-8000-${String(suffix).padStart(12, '0')}`;
const request = {
  queryId: id(1),
  expectedRevision: '4',
  itemIds: [id(2)],
  template: 'after.{ext}',
  filter: { minimumRating: null, favoriteOnly: false, label: null },
  sort: { field: 'name', direction: 'asc' } as const,
};
const preview = {
  queryId: id(1),
  expectedRevision: '4',
  operationId: id(5),
  previewToken: id(6),
  planHash: 'a'.repeat(64),
  analysisHash: 'b'.repeat(64),
  entryCount: 1,
  entries: [
    { rootId: id(7), assetId: id(8), locationKey: id(9), sourceName: 'before.png', targetName: 'after.png' },
  ],
};
const confirmation = {
  queryId: id(1),
  expectedRevision: '4',
  operationId: id(5),
  previewToken: id(6),
  planHash: 'a'.repeat(64),
};
type Invoke = (command: string, payload: unknown) => Promise<unknown>;

async function rejected<A>(program: Effect.Effect<A, SourceQueryRenameMutationError>) {
  const result = await Effect.runPromise(Effect.either(program));
  return Either.getOrThrow(Either.flip(result));
}

describe('aggregate mutation I/O boundary', () => {
  it('validates before I/O and rejects foreign preview contexts without silently retrying', async () => {
    const invoke = vi.fn<Invoke>(async () => preview);
    const mutator = createSourceQueryRenameMutator(invoke);
    const invalid = { ...request, rootId: id(7) };
    await expect(rejected(mutator.preview(invalid))).resolves.toMatchObject({ code: 'invalidRequest' });
    expect(invoke).not.toHaveBeenCalled();
    invoke.mockResolvedValueOnce({ ...preview, queryId: id(10) });
    await expect(rejected(mutator.preview(request))).resolves.toMatchObject({ code: 'indeterminate' });
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it('binds native mutation results to the frozen query and operation and rejects root responses', async () => {
    const invoke = vi.fn<Invoke>(async () => ({
      queryId: id(1),
      operationId: id(5),
      state: 'completed',
      revision: '8',
      entryCount: 1,
    }));
    const mutator = createSourceQueryRenameMutator(invoke);
    expect((await Effect.runPromise(mutator.execute(confirmation))).state).toBe('completed');
    invoke.mockResolvedValueOnce({
      queryId: id(1),
      operationId: id(10),
      state: 'completed',
      revision: '8',
      entryCount: 1,
    });
    await expect(rejected(mutator.execute(confirmation))).resolves.toMatchObject({ code: 'indeterminate' });
    invoke.mockResolvedValueOnce({ rootId: id(7), operationId: id(5), state: 'completed', renamedCount: 1 });
    await expect(rejected(mutator.execute(confirmation))).resolves.toMatchObject({ code: 'indeterminate' });
    expect(invoke).toHaveBeenCalledTimes(3);
  });

  it('preserves typed native failures and their cause without automatically executing again', async () => {
    const cause = { code: 'stalePreview', message: 'stale' };
    const invoke = vi.fn<Invoke>(async () => Promise.reject(cause));
    await expect(
      rejected(createSourceQueryRenameMutator(invoke).execute(confirmation)),
    ).resolves.toMatchObject({ code: 'stalePreview', cause });
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it('correlates resume authorization and rejects a backwards operation revision', async () => {
    const token = { queryId: id(1), operationId: id(5), revision: '8', resumeToken: id(6) };
    const invoke = vi.fn<Invoke>(async () => token);
    const mutator = createSourceQueryRenameMutator(invoke);
    expect(
      await Effect.runPromise(mutator.prepareResume({ queryId: id(1), operationId: id(5), revision: '8' })),
    ).toEqual(token);
    invoke.mockResolvedValueOnce({
      queryId: id(1),
      operationId: id(5),
      revision: '7',
      state: 'completed',
      entryCount: 1,
    });
    await expect(rejected(mutator.resume(token))).resolves.toMatchObject({ code: 'indeterminate' });
    expect(invoke).toHaveBeenCalledTimes(2);
  });
});
