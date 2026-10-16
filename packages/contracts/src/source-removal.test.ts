import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';
import { SourceRemovalSchema } from './source-query';

const ROOT = '00000000-0000-4000-8000-000000000001';
const ack = {
  rootId: ROOT,
  removed: true,
  watchStopped: true,
  cancelledScanCount: 2,
  discardedGrantCount: 3,
  chosenSources: [],
};

describe('source removal contract', () => {
  it('accepts a path-free acknowledgement and a no-op repeat', () => {
    expect(Schema.decodeUnknownSync(SourceRemovalSchema)(ack)).toEqual(ack);
    expect(
      Schema.decodeUnknownSync(SourceRemovalSchema)({
        ...ack,
        removed: false,
        watchStopped: false,
        cancelledScanCount: 0,
        discardedGrantCount: 0,
      }).removed,
    ).toBe(false);
  });
  it.each([
    { ...ack, rootId: '/private/source' },
    { ...ack, cancelledScanCount: 49 },
    { ...ack, discardedGrantCount: 1_025 },
    { ...ack, removed: false },
    {
      ...ack,
      chosenSources: [
        { rootId: ROOT, name: 'Source', position: 0, chosenAtMs: 1, depth: 'direct', available: true },
      ],
    },
  ])('rejects invalid identity, capacity and post-removal membership %j', (invalid) => {
    expect(() => Schema.decodeUnknownSync(SourceRemovalSchema)(invalid)).toThrow(
      /SourceRemoval|rootId|cancelledScanCount|discardedGrantCount|filter|Predicate/u,
    );
  });
});
