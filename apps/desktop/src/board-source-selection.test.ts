import { expect, it } from 'vitest';
import { canAppendBoardSource, captureBoardSourceSelection } from './board-source-selection';
const id = (i: number) => `d0000000-0000-4000-8000-${String(i).padStart(12, '0')}`;
it('captures up to 50000 off-page identities in caller order without assets', () => {
  const ids = Array.from({ length: 50_000 }, (_, i) => id(50_000 - i));
  const scope = { kind: 'library' as const, rootId: id(90_000), ready: true, ids };
  const selection = captureBoardSourceSelection(scope);
  expect(selection).toEqual({ kind: 'library', rootId: id(90_000), locationIds: ids });
  ids[0] = id(70_000);
  expect(selection?.kind === 'library' && selection.locationIds[0]).toBe(id(50_000));
  expect(canAppendBoardSource({ ...scope, ids: [...ids, id(80_000)] })).toBe(false);
  for (const unavailable of [
    { ...scope, ready: false },
    { ...scope, rootId: null },
    { ...scope, ids: [] },
  ])
    expect(captureBoardSourceSelection(unavailable)).toBeNull();
});
it('captures the query revision, view and display IDs independently of later source changes', () => {
  const context = {
    queryId: id(90_000),
    revision: 7,
    filter: { minimumRating: 3, favoriteOnly: true, label: null },
    sort: { field: 'name' as const, direction: 'desc' as const },
  };
  const ids = Array.from({ length: 5_001 }, (_, i) => id(i + 1));
  const scope = { kind: 'query' as const, ready: true, context, ids };
  const expected = structuredClone({
    kind: 'query',
    queryId: context.queryId,
    expectedRevision: 7,
    filter: context.filter,
    sort: context.sort,
    itemIds: ids,
  });
  const selection = captureBoardSourceSelection(scope);
  context.revision = 8;
  context.filter.minimumRating = 5;
  ids.length = 0;
  expect(selection).toEqual(expected);
  expect(captureBoardSourceSelection({ ...scope, context: null })).toBeNull();
  expect(captureBoardSourceSelection({ ...scope, ids: [id(1)], ready: false })).toBeNull();
});
