import { execFile } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { promisify } from 'node:util';
import { describe, expect, it } from 'vitest';

import { summarizeWprEnergy } from './wpr-energy-observation.mjs';

const traceStartedUnixMs = 1_000_000;
const execFileAsync = promisify(execFile);
const phases = {
  idle: { startedUnixMs: 1_010_000, endedUnixMs: 1_020_000 },
  active: { startedUnixMs: 1_030_000, endedUnixMs: 1_040_000 },
};

async function fixture(name: string): Promise<string> {
  return readFile(resolve(import.meta.dirname, 'fixtures', 'wpr-energy', name), 'utf8');
}

describe('WPR energy observation contract', () => {
  it('closes only when process-tree and system energy cover idle and active windows', async () => {
    const report = summarizeWprEnergy({
      csvDocuments: [await fixture('attributed.csv')],
      targetProcessIds: [4100, 4200],
      traceStartedUnixMs,
      phases,
    });

    expect(report.providerEventCounts).toEqual({
      energyEstimationEngine: 3,
      powerMeterPolling: 4,
    });
    expect(report.process).toEqual({
      attributionAvailable: true,
      idle: { sampleCount: 1, energyJoules: 2, averageWatts: 0.2 },
      active: { sampleCount: 1, energyJoules: 30, averageWatts: 3 },
      activeMinusIdleWatts: 2.8,
    });
    expect(report.system).toEqual({
      measurementAvailable: true,
      idle: { sampleCount: 2, energyJoules: 10, averageWatts: 1 },
      active: { sampleCount: 2, energyJoules: 60, averageWatts: 6 },
      activeMinusIdleWatts: 5,
    });
    expect(report.energyGateClosed).toBe(true);
  });

  it('keeps the gate closed when providers emit events without attributable values', async () => {
    const report = summarizeWprEnergy({
      csvDocuments: [await fixture('counts-only.csv')],
      targetProcessIds: [4100],
      traceStartedUnixMs,
      phases,
    });

    expect(report.providerEventCounts).toEqual({
      energyEstimationEngine: 1,
      powerMeterPolling: 1,
    });
    expect(report.process.attributionAvailable).toBe(false);
    expect(report.system.measurementAvailable).toBe(false);
    expect(report.energyGateClosed).toBe(false);
  });

  it('rejects unbounded or inverted phase windows', () => {
    expect(() =>
      summarizeWprEnergy({
        csvDocuments: [],
        targetProcessIds: [4100],
        traceStartedUnixMs,
        phases: {
          idle: { startedUnixMs: 1_020_000, endedUnixMs: 1_010_000 },
          active: phases.active,
        },
      }),
    ).toThrow(/phase window/u);
  });

  it('keeps WPR lifecycle and raw-trace deletion inside the committed runner', async () => {
    const [runner, profile] = await Promise.all([
      readFile(resolve(import.meta.dirname, 'scripts', 'run-wpr-power-benchmark.ps1'), 'utf8'),
      readFile(resolve(import.meta.dirname, 'scripts', 'infinite-viewer-energy.wprp'), 'utf8'),
    ]);
    for (const contract of [
      '$wpr -status -instancename $wprInstanceName',
      '$wpr -stop $rawTrace -skipPdbGen -compress -instancename $wprInstanceName',
      '$wpr -cancel -instancename $wprInstanceName',
      'finally {',
      'Catalog\\TelemetryEvents.wpaProfile',
      'New-WpaEnergyExportProfile',
      'SelectNodes("//*[local-name()=\'TraceLoggingGraphTreeItem\']")',
      "SetAttribute('InitialFilterQuery', '')",
      'infinite-viewer-energy.wprp',
      '$recordingProfileArgument',
      "'-instancename', $wprInstanceName",
      'git status --porcelain',
      '[AllowEmptyString()] [string]$ConfiguredPath',
      'INFINITE_VIEWER_WPR_PATH',
      "Join-Path $env:SystemRoot 'System32\\wpr.exe'",
      'WPR recorder version:',
      "$ErrorActionPreference = 'Continue'",
      '$stopExitCode = $LASTEXITCODE',
      'Remove-Item -LiteralPath $analysisRoot -Recurse -Force',
    ]) {
      expect(runner).toContain(contract);
    }
    expect(runner.indexOf('Remove-Item -LiteralPath $recordRoot -Recurse -Force')).toBeLessThan(
      runner.indexOf('write-wpr-energy-report.mjs'),
    );
    expect(runner.lastIndexOf('Remove-Item -LiteralPath $analysisRoot -Recurse -Force')).toBeGreaterThan(
      runner.indexOf('Invoke-Checked -Executable $wpr'),
    );
    expect(profile.match(/<EventProvider\s+Id=/gu)).toHaveLength(2);
    expect(profile).toContain('ddcc3826-a68a-4e0d-bcfd-9c06c27c6948');
    expect(profile).toContain('306c4e0b-e148-543d-315b-c618eb93157c');
    expect(profile).toContain('<BufferSize Value="64" />');
    expect(profile).toContain('<Buffers Value="8" />');
    expect(profile).not.toContain('<SystemCollector');
    expect(runner.indexOf('New-WpaEnergyExportProfile -SourceProfile')).toBeLessThan(
      runner.indexOf('Invoke-Checked -Executable $wpaExporter'),
    );
  });

  it('writes a sanitized gate report from bounded temporary exporter inputs', async () => {
    const temporaryRoot = await mkdtemp(resolve(tmpdir(), 'infinite-viewer-wpr-energy-test-'));
    const csvDirectory = resolve(temporaryRoot, 'csv');
    const processSnapshot = resolve(temporaryRoot, 'process-ids.json');
    const benchmarkPath = resolve(temporaryRoot, 'benchmark.json');
    const outputPath = resolve(temporaryRoot, 'report.json');
    const gitSha = 'a'.repeat(40);
    const machine = 'fixture-windows-machine';
    await mkdir(csvDirectory);
    await Promise.all([
      copyFile(
        resolve(import.meta.dirname, 'fixtures', 'wpr-energy', 'attributed.csv'),
        resolve(csvDirectory, 'power.csv'),
      ),
      writeFile(processSnapshot, JSON.stringify([4100, 4200]), 'utf8'),
      writeFile(
        benchmarkPath,
        JSON.stringify({
          profile: 'workstation',
          machine,
          gitSha,
          evidenceValid: true,
          passed: true,
          scenarios: [
            {
              name: 'native-pan-zoom-60s',
              sampleCount: 360,
              measuredDurationMs: 60_000,
              details: { energyObservationWindows: phases },
            },
          ],
        }),
        'utf8',
      ),
    ]);

    try {
      await execFileAsync(process.execPath, [
        resolve(import.meta.dirname, 'scripts', 'write-wpr-energy-report.mjs'),
        '--csv-directory',
        csvDirectory,
        '--process-snapshot',
        processSnapshot,
        '--benchmark',
        benchmarkPath,
        '--trace-started-unix-ms',
        String(traceStartedUnixMs),
        '--output',
        outputPath,
        '--machine',
        machine,
        '--git-sha',
        gitSha,
        '--recorder-version',
        '10.0.28000.1 (WinBuild.160101.0800)',
        '--recording-profile',
        'InfiniteViewerEnergy',
        '--recording-instance',
        'InfiniteViewerEnergyGate',
      ]);
      const report = JSON.parse(await readFile(outputPath, 'utf8'));
      expect(report.energyGateClosed).toBe(true);
      expect(report.trace).toMatchObject({
        csvDocumentCount: 1,
        rawTraceRetained: false,
        recorderVersion: '10.0.28000.1 (WinBuild.160101.0800)',
        profile: 'InfiniteViewerEnergy',
        instanceName: 'InfiniteViewerEnergyGate',
      });
      expect(report.limitations).toEqual([]);
      expect(JSON.stringify(report)).not.toContain('4100');
    } finally {
      await rm(temporaryRoot, { recursive: true, force: true });
    }
  });
});
