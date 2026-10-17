import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import { ViewerSnapshotSchema, ViewerSessionRetirementSchema } from './viewer';

it('requires a bounded publication fence for native retirement', () => {
  const decode = Schema.decodeUnknownSync(ViewerSessionRetirementSchema);
  expect(
    decode({ retiredSessionId: null, publicationRevision: Number.MAX_SAFE_INTEGER }).publicationRevision,
  ).toBe(Number.MAX_SAFE_INTEGER);
  for (const revision of [0, -1, 1.5, Number.NaN, Number.MAX_SAFE_INTEGER + 1]) {
    expect(() => decode({ retiredSessionId: null, publicationRevision: revision })).toThrow(
      /publicationRevision/,
    );
  }
  expect(() => decode({ retiredSessionId: null })).toThrow(/publicationRevision/);
});

describe('ViewerSnapshotSchema', () => {
  it('accepts an enumerating folder session with an unknown total', () => {
    const snapshot = Schema.decodeUnknownSync(ViewerSnapshotSchema)({
      sessionId: 'session-1',
      contentRevision: 0,
      sequence: 1,
      contextKind: 'folder',
      mode: 'photo',
      requestedItemId: 'item-1',
      presentedItemId: null,
      total: null,
      index: null,
      orderReady: false,
      canPrevious: false,
      canNext: false,
      loading: 'enumerating',
    });
    expect(snapshot.total).toBeNull();
    expect(snapshot.orderReady).toBe(false);
    expect(snapshot.loading).toBe('enumerating');
  });

  it('rejects a negative total instead of treating unknown as zero', () => {
    expect(() =>
      Schema.decodeUnknownSync(ViewerSnapshotSchema)({
        sessionId: 'session-1',
        contentRevision: 1,
        sequence: 2,
        contextKind: 'folder',
        mode: 'photo',
        requestedItemId: 'item-1',
        presentedItemId: 'item-1',
        total: -1,
        index: 1,
        orderReady: true,
        canPrevious: false,
        canNext: false,
        loading: 'ready',
      }),
    ).toThrow(/nonNegative|greater than or equal|Expected/);
  });

  it('accepts a 1-based index when the folder order is ready', () => {
    const snapshot = Schema.decodeUnknownSync(ViewerSnapshotSchema)({
      sessionId: 'session-1',
      contentRevision: 1,
      sequence: 2,
      contextKind: 'folder',
      mode: 'photo',
      requestedItemId: 'item-1',
      presentedItemId: 'item-1',
      total: 12,
      index: 4,
      orderReady: true,
      canPrevious: true,
      canNext: true,
      loading: 'ready',
    });
    expect(snapshot.index).toBe(4);
    expect(snapshot.total).toBe(12);
  });
});
