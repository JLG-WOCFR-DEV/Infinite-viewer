import {
  SourceFolderBatchSchema,
  SourceQueryPageSchema,
  type SourceQueryPage,
  type ViewportSceneAsset,
} from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { execFileSync } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { mkdir, mkdtemp, open, readdir, rm, writeFile } from 'node:fs/promises';
import { arch, cpus, hostname, platform, release, tmpdir, totalmem } from 'node:os';
import { join, resolve } from 'node:path';
import { deflateSync } from 'node:zlib';

const destination = process.env['INFINITE_VIEWER_LEASE_BENCHMARK_DIR'];
const repository = resolve(import.meta.dirname, '../../../..');
const PositiveInteger = Schema.Number.pipe(Schema.int(), Schema.nonNegative());
const SampleSchema = Schema.Struct({
  kind: Schema.Literal('residency'),
  generation: PositiveInteger,
  jobId: Schema.String,
  leaseId: Schema.String,
  assetId: Schema.String,
  locationKey: Schema.String,
  lod: PositiveInteger,
  width: PositiveInteger,
  height: PositiveInteger,
  workerStartedUs: PositiveInteger,
  hostCompletedUs: PositiveInteger,
  gpuComplete: Schema.Literal(true),
  hostReleaseBuild: Schema.Literal(true),
  workerReleaseBuild: Schema.Literal(true),
  adapterName: Schema.NonEmptyString,
  backendName: Schema.NonEmptyString,
});
const ClockSchema = Schema.Struct({
  kind: Schema.Literal('clock'),
  generation: PositiveInteger,
  hostSentUs: PositiveInteger,
  hostReceivedUs: PositiveInteger,
  lowerOffsetUs: Schema.Number.pipe(Schema.int()),
  upperOffsetUs: Schema.Number.pipe(Schema.int()),
});
const BudgetSchema = Schema.Struct({
  kind: Schema.Literal('transportBudget'),
  sessionId: Schema.String,
  generation: PositiveInteger,
  hostTicksUs: PositiveInteger,
  usedBytes: PositiveInteger,
  reservations: PositiveInteger,
  peakBytes: PositiveInteger,
  peakReservations: PositiveInteger,
  hostReleaseBuild: Schema.Literal(true),
});
type Budget = typeof BudgetSchema.Type;
type Sample = typeof SampleSchema.Type;
type Clock = typeof ClockSchema.Type;
type Asset = SourceQueryPage['items'][number]['asset'];

function crc32(bytes: Uint8Array): number {
  let value = 0xffff_ffff;
  for (const byte of bytes) {
    value ^= byte;
    for (let bit = 0; bit < 8; bit += 1) value = (value >>> 1) ^ (value & 1 ? 0xedb8_8320 : 0);
  }
  return (value ^ 0xffff_ffff) >>> 0;
}

function chunk(name: string, payload: Buffer): Buffer {
  const kind = Buffer.from(name);
  const result = Buffer.alloc(payload.length + 12);
  result.writeUInt32BE(payload.length);
  kind.copy(result, 4);
  payload.copy(result, 8);
  result.writeUInt32BE(crc32(Buffer.concat([kind, payload])), payload.length + 8);
  return result;
}

// The pixels depend only on the fixture index. Images live in a disposable directory,
// never in evidence; the corpus digest covers the generated PNGs without storing them.
function syntheticPng(index: number): Buffer {
  const width = 640;
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(width, 4);
  header[8] = 8;
  header[9] = 6;
  const rows = Buffer.alloc((width * 4 + 1) * width);
  for (let y = 0; y < width; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const offset = y * (width * 4 + 1) + 1 + x * 4;
      rows[offset] = ((x >>> 4) * 7 + index) & 255;
      rows[offset + 1] = ((y >>> 4) * 11 + (index >>> 8)) & 255;
      rows[offset + 2] = ((x >>> 4) ^ (y >>> 4) ^ index) & 255;
      rows[offset + 3] = 255;
    }
  }
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(rows)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

const evidenceFiles = new Map<string, number>();
type Evidence = { samples: Sample[]; clocks: Clock[]; budgets: Budget[] };
const evidenceRows: Evidence = { samples: [], clocks: [], budgets: [] };

async function readEvidence(directory: string): Promise<Evidence> {
  const names = (await readdir(directory)).filter((name) => /^lease-residency-\d+\.jsonl$/u.test(name));
  const additions = await Promise.all(
    names.map(async (name) => {
      const path = join(directory, name);
      const offset = evidenceFiles.get(path) ?? 0;
      const handle = await open(path, 'r');
      try {
        const length = (await handle.stat()).size - offset;
        if (length <= 0) return [];
        if (length > 8 * 1024 * 1024) throw new Error('Evidence writer exceeded the bounded reader batch');
        const buffer = Buffer.alloc(length);
        const result = await handle.read(buffer, 0, length, offset);
        const contents = buffer.toString('utf8', 0, result.bytesRead);
        const completeLength = contents.lastIndexOf('\n') + 1;
        evidenceFiles.set(path, offset + completeLength);
        return contents.slice(0, completeLength).split('\n').filter(Boolean);
      } finally {
        await handle.close();
      }
    }),
  );
  for (const line of additions.flat()) {
    const value: unknown = JSON.parse(line);
    if (Reflect.get(value ?? {}, 'kind') === 'clock')
      evidenceRows.clocks.push(Schema.decodeUnknownSync(ClockSchema)(value));
    else if (Reflect.get(value ?? {}, 'kind') === 'transportBudget')
      evidenceRows.budgets.push(Schema.decodeUnknownSync(BudgetSchema)(value));
    else evidenceRows.samples.push(Schema.decodeUnknownSync(SampleSchema)(value));
  }
  return evidenceRows;
}

function quantiles(values: number[]) {
  const ordered = values.toSorted((left, right) => left - right);
  const percentile = (percent: number) =>
    ordered[Math.max(0, Math.ceil((ordered.length * percent) / 100) - 1)];
  return {
    p50Us: percentile(50),
    p95Us: percentile(95),
    p99Us: percentile(99),
    maxUs: ordered.at(-1),
  };
}

function calibrated(rows: Sample[], clocks: Clock[]) {
  return rows.map((row) => {
    const probes = clocks.filter((clock) => clock.generation === row.generation);
    if (!probes.some((clock) => clock.hostReceivedUs <= row.hostCompletedUs))
      throw new Error('Missing clock calibration before GPU completion');
    if (!probes.some((clock) => clock.hostSentUs >= row.hostCompletedUs))
      throw new Error('Missing clock calibration after GPU completion');
    const lowerOffset = Math.max(...probes.map((clock) => clock.lowerOffsetUs)) - 1;
    const upperOffset = Math.min(...probes.map((clock) => clock.upperOffsetUs)) + 1;
    if (lowerOffset > upperOffset) throw new Error('Clock intervals are inconsistent; campaign is invalid');
    const elapsed = row.hostCompletedUs - row.workerStartedUs;
    const lowerUs = elapsed - upperOffset - 1;
    const upperUs = elapsed - lowerOffset + 1;
    if (lowerUs < 0 || upperUs < lowerUs) throw new Error('Impossible calibrated publication duration');
    return { ...row, lowerUs, upperUs, clockUncertaintyUs: upperUs - lowerUs };
  });
}

// Owner: L2. This is an explicit, opt-in release benchmark; it has no retry path.
// Ordinary native suites skip it unless a pre-created evidence directory is supplied.
describe('native lease publication to completed GPU upload benchmark', function () {
  // WDIO captures the timeout before the test body starts.
  this.timeout(30 * 60_000);
  it('records 100 and 1000 previews at 160 and 640 pixels using native clocks', async function () {
    if (!destination) {
      this.skip();
      return;
    }
    const directory = await mkdtemp(join(tmpdir(), 'iv-lease-corpus-'));
    let roots: string[] = [];
    const transport = process.env['INFINITE_VIEWER_LEASE_TRANSPORT'] === 'file' ? 'file' : 'binaryChannel';
    const cases: Array<{ count: number; lod: number; samples: Sample[]; durationMs: number }> = [];
    let corpusDigest = '';
    try {
      await mkdir(destination, { recursive: true });
      const digest = createHash('sha256');
      // Two warmups followed by disjoint 100 and 1000 asset populations.
      for (let index = 0; index < 1102; index += 1) {
        const bytes = syntheticPng(index);
        digest.update(bytes);
        // oxlint-disable-next-line eslint/no-await-in-loop -- Keep fixture memory bounded to one image.
        await writeFile(join(directory, `fixture-${String(index).padStart(4, '0')}.png`), bytes);
      }
      corpusDigest = digest.digest('hex');
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const batch = await browser.tauri.execute(async ({ core }, path) => {
        const batchGrantId = await core.invoke('library_e2e_grant_folders', { paths: [path] });
        const admitted = await core.invoke('library_prepare_source_folders', { batchGrantId });
        const grants = Reflect.get(admitted ?? {}, 'scanGrants');
        if (!Array.isArray(grants) || grants.length !== 1) throw new Error('Missing corpus grant');
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transform = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transform !== 'function') throw new Error('Missing scan callback');
        const callback = Reflect.apply(transform, internals, [() => undefined]);
        await core.invoke('library_scan_source', {
          payload: {
            rootId: Reflect.get(grants[0], 'rootId'),
            folderGrantId: Reflect.get(grants[0], 'folderGrantId'),
            scanId: crypto.randomUUID(),
          },
          onProgress: `__CHANNEL__:${String(callback)}`,
        });
        return admitted;
      }, directory);
      roots = [...Schema.decodeUnknownSync(SourceFolderBatchSchema)(batch).sourceIds];
      const query: unknown = await browser.tauri.execute(
        ({ core }, sourceIds) => core.invoke('library_create_source_query', { sourceIds }),
        roots,
      );
      const assets: Asset[] = [];
      for (let offset = 0; offset < 1102; offset += 200) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Keep the initial catalogue browse load deterministic.
        const page = await browser.tauri.execute(
          async ({ core }, input) =>
            core.invoke('library_browse_source_query', {
              payload: {
                queryId: Reflect.get(input.query ?? {}, 'queryId'),
                expectedRevision: Reflect.get(input.query ?? {}, 'revision'),
                filter: { minimumRating: null, favoriteOnly: false, label: null },
                sort: { field: 'name', direction: 'asc' },
                offset: input.offset,
                limit: 200,
              },
            }),
          { query, offset },
        );
        assets.push(...Schema.decodeUnknownSync(SourceQueryPageSchema)(page).items.map((item) => item.asset));
      }
      expect(assets).toHaveLength(1102);
      expect(new Set(assets.map((asset) => asset.assetId)).size).toBe(1102);
      const geometry = await browser.execute(() => {
        const viewport = document.querySelector('[data-testid="atlas-viewport"]')?.getBoundingClientRect();
        if (!viewport) throw new Error('Missing viewport');
        return {
          windowWidth: window.innerWidth,
          windowHeight: window.innerHeight,
          viewport: { x: viewport.x, y: viewport.y, width: viewport.width, height: viewport.height },
          dpiScale: window.devicePixelRatio,
          theme: 'dark',
          instanceCount: 1,
          layoutMode: 'canvas',
        };
      });
      await browser.tauri.execute(({ core }, payload) => core.invoke('viewport_sync', { payload }), geometry);
      const status = await browser.tauri.execute(({ core }) => core.invoke('media_worker_status'));
      expect(Reflect.get(status ?? {}, 'available')).toBe(true);
      expect(Reflect.get(status ?? {}, 'protocolVersion')).toBe(7);
      expect(Reflect.get(status ?? {}, 'capabilities')).toContain(
        transport === 'file' ? 'lease-file' : 'lease-binary-channel',
      );
      for (const lod of [160, 640]) {
        for (const count of [2, 100, 1000]) {
          const selected =
            count === 2 ? assets.slice(0, 2) : count === 100 ? assets.slice(2, 102) : assets.slice(102);
          const rows: Sample[] = [];
          const measured = performance.now();
          for (const source of selected) {
            const itemId = randomUUID();
            // oxlint-disable-next-line eslint/no-await-in-loop -- One resident target must finish before its replacement.
            const jobId: unknown = await browser.tauri.execute(
              async ({ core }, input) => {
                await core.invoke('viewport_set_scene', {
                  payload: {
                    assets: [
                      {
                        itemId: input.itemId,
                        assetId: input.source.assetId,
                        resource: { rootId: input.source.rootId, locationKey: input.source.locationKey },
                        layoutIndex: 0,
                        aspectRatio: 1,
                        quarterTurns: 0,
                        straightenDegrees: 0,
                        cropRect: [0, 0, 1, 1],
                        cropEditing: false,
                        cropAspectRatio: null,
                        canvasRect: [0, 0, 180, 180],
                        selected: false,
                        active: true,
                        accessibilityLabel: 'Synthetic benchmark resource',
                        vector: false,
                      } satisfies ViewportSceneAsset,
                    ],
                    totalAssets: 1,
                    windowOffset: 0,
                    windowLimit: 32,
                  },
                });
                return core.invoke('media_worker_submit_preview', {
                  assetId: input.source.assetId,
                  locationKey: input.source.locationKey,
                  geometryRevision: input.source.geometryRevision,
                  maxEdge: input.lod,
                  priority: 'focus',
                  destination: 'viewport',
                });
              },
              { source, lod, itemId },
            );
            if (typeof jobId !== 'string') throw new Error('Missing submitted native job identifier');
            let observed: Sample | undefined;
            // oxlint-disable-next-line eslint/no-await-in-loop -- Await this GPU completion before replacing its scene.
            await browser.waitUntil(
              async () => {
                observed = (await readEvidence(destination)).samples.find((row) => row.jobId === jobId);
                if (!observed) await browser.tauri.execute(({ core }) => core.invoke('media_worker_status'));
                return observed !== undefined;
              },
              { timeout: 15_000, interval: 20, timeoutMsg: 'Missing completed native GPU sample' },
            );
            if (!observed) throw new Error('Missing native row');
            expect(observed.assetId).toBe(source.assetId);
            expect(observed.locationKey).toBe(source.locationKey);
            expect(observed.lod).toBe(lod);
            expect(observed.width).toBe(lod);
            expect(observed.height).toBe(lod);
            rows.push(observed);
          }
          if (count !== 2)
            cases.push({ count, lod, samples: rows, durationMs: performance.now() - measured });
        }
      }
      const lastCompletion = Math.max(
        ...cases.flatMap((entry) => entry.samples.map((row) => row.hostCompletedUs)),
      );
      await browser.waitUntil(
        async () => {
          await browser.tauri.execute(({ core }) => core.invoke('media_worker_status'));
          return (await readEvidence(destination)).clocks.some((clock) => clock.hostSentUs >= lastCompletion);
        },
        { timeout: 5_000, interval: 50, timeoutMsg: 'Missing final clock calibration' },
      );
      const evidence = await readEvidence(destination);
      expect(evidence.budgets.length).toBeGreaterThan(0);
      for (const budget of evidence.budgets) {
        expect(budget.usedBytes).toBeLessThanOrEqual(budget.peakBytes);
        expect(budget.peakBytes).toBeLessThanOrEqual(256 * 1024 * 1024);
        expect(budget.reservations).toBeLessThanOrEqual(budget.peakReservations);
        expect(budget.peakReservations).toBeLessThanOrEqual(256);
      }
      const scenarios = cases.map((entry) => {
        const rows = calibrated(entry.samples, evidence.clocks);
        return {
          count: entry.count,
          lod: entry.lod,
          sampleCount: rows.length,
          durationMs: entry.durationMs,
          lowerBounds: quantiles(rows.map((row) => row.lowerUs)),
          upperBounds: quantiles(rows.map((row) => row.upperUs)),
          clockUncertaintyUs: Math.max(...rows.map((row) => row.clockUncertaintyUs)),
          warmupCount: 2,
          cacheState: 'cold at requested LOD',
          samples: rows,
        };
      });
      const gitSha = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repository, encoding: 'utf8' }).trim();
      const gitDirty =
        execFileSync('git', ['status', '--porcelain'], { cwd: repository, encoding: 'utf8' }).trim() !== '';
      await writeFile(
        join(destination, 'publication-gpu-report.json'),
        JSON.stringify(
          {
            schemaVersion: 1,
            benchmark: 'native-lease-publication-to-completed-gpu-upload',
            gitSha,
            gitDirty,
            profile: 'release',
            transport,
            clockQuantizationAllowanceUs: 1,
            corpusSha256: corpusDigest,
            machine: {
              idSha256: createHash('sha256').update(hostname()).digest('hex'),
              platform: platform(),
              architecture: arch(),
              osRelease: release(),
              cpu: cpus()[0]?.model,
              memoryBytes: totalmem(),
            },
            quantileMethod: 'nearest-rank',
            generatedAt: new Date().toISOString(),
            scope:
              'worker publication start through complete native GPU submission; JavaScript only drives load',
            warmup: '2 previews per LOD, excluded from reported populations',
            transportBudget: {
              byteLimit: 256 * 1024 * 1024,
              reservationLimit: 256,
              peakBytes: Math.max(...evidence.budgets.map((row) => row.peakBytes)),
              peakReservations: Math.max(...evidence.budgets.map((row) => row.peakReservations)),
              sampleCount: evidence.budgets.length,
              scope: 'shared transport credit accounting; codec, kernel and renderer allocations excluded',
              samples: evidence.budgets,
            },
            scenarios,
          },
          null,
          2,
        ) + '\n',
      );
    } finally {
      try {
        if (roots.length > 0) {
          await browser.tauri.execute(async ({ core }, ids) => {
            await core.invoke('viewport_set_scene', {
              payload: { assets: [], totalAssets: 0, windowOffset: 0, windowLimit: 32 },
            });
            await Promise.all(ids.map((rootId) => core.invoke('library_remove_chosen_source', { rootId })));
          }, roots);
        }
      } finally {
        await rm(directory, { recursive: true, force: true });
      }
    }
  });
});
