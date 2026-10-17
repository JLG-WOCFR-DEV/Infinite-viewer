import { expect, it } from 'vitest';
import { Schema } from 'effect';
import { BoardCameraPublicationSchema } from './board-publication';
const id = 'd0000000-0000-4000-8000-000000000001';
const notice = {
  boardId: id,
  previousRevision: 3,
  revision: 4,
  selection: { boardId: id, revision: 4, selectedCount: 100_000, activeNodeId: null },
};
const decode = Schema.decodeUnknownSync(BoardCameraPublicationSchema);
it('accepts exact camera steps and noops and fences selection identity and revision', () => {
  expect(decode(notice)).toEqual(notice);
  expect(decode({ ...notice, previousRevision: 4, selection: null }).revision).toBe(4);
  for (const input of [
    { ...notice, previousRevision: 1 },
    { ...notice, revision: 2 },
    { ...notice, revision: Number.MAX_SAFE_INTEGER + 1 },
    { ...notice, selection: { ...notice.selection, revision: 3 } },
    { ...notice, selection: { ...notice.selection, boardId: 'd0000000-0000-4000-8000-000000000002' } },
    { ...notice, selection: { ...notice.selection, selectedCount: 100_001 } },
  ])
    expect(() => decode(input)).toThrow(/./);
});
