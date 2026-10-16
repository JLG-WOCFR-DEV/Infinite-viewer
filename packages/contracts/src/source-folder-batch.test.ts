import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import { SourceFolderBatchSchema } from './source-query';

const FIRST = '00000000-0000-4000-8000-000000000001';
const SECOND = '00000000-0000-4000-8000-000000000002';
const BATCH = '00000000-0000-4000-8000-000000000003';
const GRANT = '00000000-0000-4000-8000-000000000004';
const OTHER_GRANT = '00000000-0000-4000-8000-000000000005';
const batch = {
  batchGrantId: BATCH,
  sourceIds: [SECOND, FIRST],
  chosenSources: [FIRST, SECOND].map((rootId, position) => ({
    rootId,
    position,
    name: `Source ${position}`,
    chosenAtMs: 1,
    depth: 'direct',
    available: true,
  })),
  scanGrants: [
    { rootId: SECOND, depth: 'direct', folderGrantId: GRANT },
    { rootId: FIRST, depth: 'direct', folderGrantId: OTHER_GRANT },
  ],
};

describe('folder batch admission contract', () => {
  it('preserves caller order separately from persisted chosen-source order', () => {
    expect(Schema.decodeUnknownSync(SourceFolderBatchSchema)(batch)).toEqual(batch);
  });

  it.each([
    { ...batch, sourceIds: [] },
    { ...batch, sourceIds: [FIRST, FIRST] },
    { ...batch, scanGrants: [batch.scanGrants[0]] },
    { ...batch, scanGrants: batch.scanGrants.toReversed() },
    { ...batch, chosenSources: [batch.chosenSources[0]] },
    { ...batch, scanGrants: batch.scanGrants.map((grant) => ({ ...grant, folderGrantId: GRANT })) },
    { ...batch, scanGrants: batch.scanGrants.map((grant) => ({ ...grant, folderGrantId: BATCH })) },
    { ...batch, scanGrants: batch.scanGrants.map((grant) => ({ ...grant, depth: 'recursive' })) },
    { ...batch, batchGrantId: '/private/folder' },
  ])('rejects partial, duplicated or incoherent admission %#', (invalid) => {
    expect(() => Schema.decodeUnknownSync(SourceFolderBatchSchema)(invalid)).toThrow(
      /Source|Predicate|UUID|minItems/u,
    );
  });
});
