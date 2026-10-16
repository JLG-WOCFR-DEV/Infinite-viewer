import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';
import { SourceScanStatesSchema, SourceScanCancellationSchema, SourceScanResultSchema } from './source-scan';

const ROOT = '00000000-0000-4000-8000-000000000001';
const SCAN = '00000000-0000-4000-8000-000000000002';
const GENERATION = '00000000-0000-4000-8000-000000000003';
const OTHER = '00000000-0000-4000-8000-000000000004';
const entry = { rootId: ROOT, scanId: SCAN, generationId: GENERATION, state: 'queued' };

describe('source scan admission contracts', () => {
  it('represents queued legacy requests and explicit source generations', () => {
    expect(
      Schema.decodeUnknownSync(SourceScanStatesSchema)([
        entry,
        { rootId: null, scanId: OTHER, generationId: SCAN, state: 'running' },
      ]),
    ).toHaveLength(2);
  });
  it.each(
    [
      [entry, entry],
      [entry, { ...entry, scanId: OTHER }],
      [
        entry,
        { ...entry, scanId: OTHER, generationId: OTHER },
        { ...entry, scanId: GENERATION, generationId: SCAN },
      ],
      [{ ...entry, rootId: '/private/source' }],
      [{ ...entry, state: 'finished' }],
    ].map((requests) => ({ requests })),
  )('rejects duplicate generations, excessive source work and invalid identities %#', ({ requests }) => {
    expect(() => Schema.decodeUnknownSync(SourceScanStatesSchema)(requests)).toThrow(
      /Predicate|Literal|UUID/u,
    );
  });
  it('rejects more than 48 pending or running requests', () => {
    const requests = Array.from({ length: 49 }, (_, index) => ({
      rootId: null,
      scanId: `00000000-0000-4000-8000-${String(index).padStart(12, '0')}`,
      generationId: `00000001-0000-4000-8000-${String(index).padStart(12, '0')}`,
      state: 'queued',
    }));
    expect(() => Schema.decodeUnknownSync(SourceScanStatesSchema)(requests)).toThrow(/maxItems/u);
  });
  it('requires cancellation to affect only the acknowledged source', () => {
    const cancellation = {
      rootId: ROOT,
      requests: [{ ...entry, state: 'cancelling' }],
      discardedGrantCount: 1,
    };
    expect(Schema.decodeUnknownSync(SourceScanCancellationSchema)(cancellation)).toEqual(cancellation);
    expect(() =>
      Schema.decodeUnknownSync(SourceScanCancellationSchema)({ ...cancellation, rootId: OTHER }),
    ).toThrow(/Predicate/u);
    expect(() =>
      Schema.decodeUnknownSync(SourceScanCancellationSchema)({ ...cancellation, requests: [entry] }),
    ).toThrow(/Predicate/u);
    expect(() =>
      Schema.decodeUnknownSync(SourceScanCancellationSchema)({ ...cancellation, discardedGrantCount: 1025 }),
    ).toThrow(/between/u);
  });
  it('rejects paths in the native scan result root identity', () => {
    expect(() =>
      Schema.decodeUnknownSync(SourceScanResultSchema)({
        generationId: GENERATION,
        result: {
          rootId: '/private/source',
          scanId: SCAN,
          rootPath: 'Source',
          discoveredCount: 0,
          skippedCount: 0,
          issueCount: 0,
          removedLocationCount: 0,
          recoveredFromScanId: null,
          issues: [],
        },
      }),
    ).toThrow(/UUID/u);
  });
});
