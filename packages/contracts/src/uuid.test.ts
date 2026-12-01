import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import { RenameOperationSummarySchema } from './rename';
import { UuidSchema } from './uuid';

describe('UuidSchema', () => {
  it('accepts every identifier shape Effect 3 Schema.UUID accepted', () => {
    const decode = Schema.decodeUnknownSync(UuidSchema);
    for (const id of [
      '00000000-0000-4000-8000-000000000001',
      '11111111-1111-1111-1111-111111111111',
      'ABCDEF01-2345-6789-ABCD-EF0123456789',
      '00000000-0000-0000-0000-000000000000',
    ]) {
      expect(decode(id)).toBe(id);
    }
  });

  it('rejects malformed identifiers', () => {
    const decode = Schema.decodeUnknownSync(UuidSchema);
    for (const id of [
      '',
      'root-1',
      '00000000-0000-4000-8000-00000000000',
      '0000000g-0000-4000-8000-000000000001',
    ]) {
      expect(() => decode(id)).toThrow(/UUID/);
    }
  });

  it('keeps a legacy rename journal summary with non-RFC identifiers loadable', () => {
    const summary = Schema.decodeUnknownSync(RenameOperationSummarySchema)({
      operationId: '11111111-1111-1111-1111-111111111111',
      rootId: '22222222-2222-2222-2222-222222222222',
      kind: 'forward',
      parentOperationId: null,
      state: 'completed',
      entryCount: 1,
      revision: '1',
      createdAtMs: '1000',
      updatedAtMs: '2000',
      availableAction: 'undo',
    });
    expect(summary.operationId).toBe('11111111-1111-1111-1111-111111111111');
  });
});
