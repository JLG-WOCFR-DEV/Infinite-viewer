import { describe, expect, it } from 'vitest';

import { formatScanSummary } from './scan-summary';

describe('formatScanSummary', () => {
  it('always reports indexed files and omits zero skipped or removed counts', () => {
    expect(
      formatScanSummary({
        discoveredCount: 3,
        skippedCount: 0,
        removedLocationCount: 0,
        recoveredFromScanId: null,
      }),
    ).toBe('3 indexées');
  });

  it('uses singular French nouns for a single file', () => {
    expect(
      formatScanSummary({
        discoveredCount: 1,
        skippedCount: 1,
        removedLocationCount: 1,
        recoveredFromScanId: null,
      }),
    ).toBe('1 indexée · 1 ignorée · 1 disparue');
  });

  it('appends reprise when the scan recovered an interrupted lease', () => {
    expect(
      formatScanSummary({
        discoveredCount: 12,
        skippedCount: 2,
        removedLocationCount: 4,
        recoveredFromScanId: '00000000-0000-4000-8000-000000000099',
      }),
    ).toBe('12 indexées · 2 ignorées · 4 disparues · reprise');
  });
});
