import { Schema } from 'effect';
import { expect, it } from 'vitest';
import { ApplicationCloseSnapshotSchema } from './application-close';
const base = { revision: '18446744073709551615', phase: 'idle', requestId: null, target: null, error: null };
it('preserves exact u64 revisions and rejects malformed close ownership', () => {
  expect(Schema.is(ApplicationCloseSnapshotSchema)(base)).toBe(true);
  for (const revision of ['18446744073709551616', '01', '-1', '', '1e5'])
    expect(Schema.is(ApplicationCloseSnapshotSchema)({ ...base, revision })).toBe(false);
  expect(Schema.is(ApplicationCloseSnapshotSchema)({ ...base, phase: 'decision' })).toBe(false);
  expect(
    Schema.is(ApplicationCloseSnapshotSchema)({
      ...base,
      phase: 'decision',
      requestId: 'd0000000-0000-4000-8000-000000000001',
      target: 'application',
    }),
  ).toBe(true);
});
