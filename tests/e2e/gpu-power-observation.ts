export interface GpuPowerSample {
  readonly drawWatts: number;
  readonly limitWatts: number;
}

export interface GpuPowerSummary {
  readonly sampleCount: number;
  readonly p50Watts: number;
  readonly p95Watts: number;
  readonly p99Watts: number;
  readonly maxWatts: number;
  readonly samplesWatts: ReadonlyArray<number>;
}

export function parseNvidiaPowerCsv(source: string): Array<GpuPowerSample> {
  const samples: Array<GpuPowerSample> = [];
  for (const line of source.split(/\r?\n/u)) {
    if (!line.trim()) continue;
    const [drawValue, limitValue] = line.split(',', 2).map((value) => value?.trim());
    const drawWatts = Number(drawValue);
    const limitWatts = Number(limitValue);
    if (!Number.isFinite(drawWatts) || drawWatts < 0 || !Number.isFinite(limitWatts) || limitWatts <= 0) {
      continue;
    }
    samples.push({ drawWatts, limitWatts });
  }
  return samples;
}

export function summarizeGpuPower(samples: ReadonlyArray<GpuPowerSample>): GpuPowerSummary {
  if (samples.length === 0) throw new TypeError('GPU power observation requires at least one valid sample.');
  const draws = samples.map(({ drawWatts }) => drawWatts).toSorted((left, right) => left - right);
  return {
    sampleCount: draws.length,
    p50Watts: nearestRank(draws, 0.5),
    p95Watts: nearestRank(draws, 0.95),
    p99Watts: nearestRank(draws, 0.99),
    maxWatts: draws.at(-1) ?? 0,
    samplesWatts: samples.map(({ drawWatts }) => drawWatts),
  };
}

function nearestRank(sortedSamples: ReadonlyArray<number>, percentile: number): number {
  const index = Math.max(Math.ceil(percentile * sortedSamples.length) - 1, 0);
  return sortedSamples[Math.min(index, sortedSamples.length - 1)] ?? 0;
}
