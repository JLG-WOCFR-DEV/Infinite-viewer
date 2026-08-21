import { describe, expect, it } from 'vitest';

import { parseNvidiaPowerCsv, summarizeGpuPower } from './gpu-power-observation';

describe('GPU power observation contract', () => {
  it('parses finite nvidia-smi draw and limit samples while rejecting diagnostics', () => {
    expect(
      parseNvidiaPowerCsv('15.25, 320.00\r\nN/A, 320.00\r\n42.50, 320.00\nwarning\n'),
    ).toEqual([
      { drawWatts: 15.25, limitWatts: 320 },
      { drawWatts: 42.5, limitWatts: 320 },
    ]);
  });

  it('preserves raw sample order and uses exact nearest-rank watt percentiles', () => {
    expect(
      summarizeGpuPower([
        { drawWatts: 30, limitWatts: 320 },
        { drawWatts: 10, limitWatts: 320 },
        { drawWatts: 50, limitWatts: 320 },
        { drawWatts: 20, limitWatts: 320 },
        { drawWatts: 40, limitWatts: 320 },
      ]),
    ).toEqual({
      sampleCount: 5,
      p50Watts: 30,
      p95Watts: 50,
      p99Watts: 50,
      maxWatts: 50,
      samplesWatts: [30, 10, 50, 20, 40],
    });
  });

  it('fails closed when no valid observation exists', () => {
    expect(() => summarizeGpuPower([])).toThrow(/at least one valid sample/u);
  });
});
