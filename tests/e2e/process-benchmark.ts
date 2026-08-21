export interface BenchmarkBudget {
  readonly p95Us: number;
  readonly p99Us: number;
  readonly maxUs: number;
  readonly minimumSamples: number;
  readonly minimumDurationMs: number;
}

export interface QuantileSummary {
  readonly sampleCount: number;
  readonly p50Us: number;
  readonly p95Us: number;
  readonly p99Us: number;
  readonly maxUs: number;
}

export interface CpuSnapshot {
  readonly timestampUnixMs: number;
  readonly cpuSeconds: number;
}

export function summarizeMicroseconds(samples: ReadonlyArray<number>): QuantileSummary {
  if (samples.length === 0 || samples.some((sample) => !Number.isFinite(sample) || sample < 0)) {
    throw new TypeError('Benchmark samples must contain finite non-negative values.');
  }
  const sorted = samples.toSorted((left, right) => left - right);
  return {
    sampleCount: sorted.length,
    p50Us: nearestRank(sorted, 0.5),
    p95Us: nearestRank(sorted, 0.95),
    p99Us: nearestRank(sorted, 0.99),
    maxUs: sorted.at(-1) ?? 0,
  };
}

export function benchmarkPasses(
  summary: QuantileSummary,
  measuredDurationMs: number,
  budget: BenchmarkBudget,
): boolean {
  return (
    summary.sampleCount >= budget.minimumSamples &&
    measuredDurationMs >= budget.minimumDurationMs &&
    summary.p95Us <= budget.p95Us &&
    summary.p99Us <= budget.p99Us &&
    summary.maxUs <= budget.maxUs
  );
}

export function cpuCorePercent(before: CpuSnapshot, after: CpuSnapshot): number {
  const wallSeconds = (after.timestampUnixMs - before.timestampUnixMs) / 1_000;
  const cpuSeconds = after.cpuSeconds - before.cpuSeconds;
  if (!(wallSeconds > 0) || cpuSeconds < 0 || !Number.isFinite(cpuSeconds)) {
    throw new TypeError('CPU snapshots must be finite and monotonic.');
  }
  return (cpuSeconds / wallSeconds) * 100;
}

function nearestRank(sortedSamples: ReadonlyArray<number>, percentile: number): number {
  const index = Math.max(Math.ceil(percentile * sortedSamples.length) - 1, 0);
  return sortedSamples[Math.min(index, sortedSamples.length - 1)] ?? 0;
}
