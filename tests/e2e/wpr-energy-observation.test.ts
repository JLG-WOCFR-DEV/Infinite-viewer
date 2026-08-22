import { execFile } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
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
const namedProcessSnapshot = {
  processes: [
    { processId: 4100, name: 'infinite-viewer.exe' },
    { processId: 4200, name: 'msedgewebview2.exe' },
  ],
  sameNameIsolation: true,
};

async function fixture(name: string): Promise<string> {
  return readFile(resolve(import.meta.dirname, 'fixtures', 'wpr-energy', name), 'utf8');
}

describe('WPR energy observation contract', () => {
  it('measures package energy but stays open when E3 has no exact process identifier', async () => {
    const report = summarizeWprEnergy({
      csvDocuments: [await fixture('attributed.csv')],
      processSnapshot: namedProcessSnapshot,
      traceStartedUnixMs,
      phases,
    });

    expect(report.providerEventCounts).toEqual({
      energyEstimationEngine: 1,
      powerMeterPolling: 5,
    });
    expect(report.process).toEqual({
      attributionAvailable: false,
      attributionBasis: 'app-name-only',
      candidateEventCount: 1,
      sameNameIsolation: true,
      idle: {
        sampleCount: 0,
        meterCount: 0,
        measuredDurationMs: null,
        energyJoules: null,
        averageWatts: null,
      },
      active: {
        sampleCount: 0,
        meterCount: 0,
        measuredDurationMs: null,
        energyJoules: null,
        averageWatts: null,
      },
      activeMinusIdleWatts: null,
    });
    expect(report.system).toEqual({
      measurementAvailable: true,
      unit: 'picowatt-hours',
      idle: {
        sampleCount: 2,
        meterCount: 1,
        measuredDurationMs: 10_000,
        energyJoules: 3.6,
        averageWatts: 0.36,
      },
      active: {
        sampleCount: 2,
        meterCount: 1,
        measuredDurationMs: 10_000,
        energyJoules: 36,
        averageWatts: 3.6,
      },
      activeMinusIdleWatts: 3.24,
    });
    expect(report.energyGateClosed).toBe(false);
  });

  it('keeps the gate open when provider events lack a complete package-meter interval', async () => {
    const report = summarizeWprEnergy({
      csvDocuments: [await fixture('counts-only.csv')],
      processSnapshot: namedProcessSnapshot,
      traceStartedUnixMs,
      phases,
    });

    expect(report.providerEventCounts).toEqual({
      energyEstimationEngine: 1,
      powerMeterPolling: 1,
    });
    expect(report.process.candidateEventCount).toBe(1);
    expect(report.process.attributionAvailable).toBe(false);
    expect(report.system.measurementAvailable).toBe(false);
    expect(report.energyGateClosed).toBe(false);
  });

  it('rejects package deltas that cannot be represented exactly', async () => {
    const csv = (await fixture('attributed.csv')).replace(
      '0x77359400,0xBEBC200',
      '0x200000003B9ACA01,0xBEBC200',
    );
    const report = summarizeWprEnergy({
      csvDocuments: [csv],
      processSnapshot: namedProcessSnapshot,
      traceStartedUnixMs,
      phases,
    });

    expect(report.system.idle.energyJoules).toBeNull();
    expect(report.system.measurementAvailable).toBe(false);
    expect(report.energyGateClosed).toBe(false);
  });

  it('rejects unbounded or inverted phase windows', () => {
    expect(() =>
      summarizeWprEnergy({
        csvDocuments: [],
        processSnapshot: namedProcessSnapshot,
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
      "Join-Path $env:SystemRoot 'System32\\tracerpt.exe'",
      "'-of', 'CSV'",
      "'-en', 'Unicode'",
      'infinite-viewer-energy.wprp',
      '$recordingProfileArgument',
      "'-instancename', $wprInstanceName",
      'git status --porcelain',
      '[AllowEmptyString()] [string]$ConfiguredPath',
      'INFINITE_VIEWER_WPR_PATH',
      "Join-Path $env:SystemRoot 'System32\\wpr.exe'",
      "Join-Path $env:SystemRoot 'System32\\logman.exe'",
      "$eventCollectorName = 'Infinite Viewer Energy Collector'",
      'Stop-ProjectEventCollector -Logman $logman -CollectorName $eventCollectorName',
      'WPR recorder version:',
      "$ErrorActionPreference = 'Continue'",
      '$stopExitCode = $LASTEXITCODE',
      'Remove-Item -LiteralPath $analysisRoot -Recurse -Force',
    ]) {
      expect(runner).toContain(contract);
    }
    expect(runner.indexOf('Invoke-Checked -Executable $traceReporter')).toBeLessThan(
      runner.indexOf('Remove-Item -LiteralPath $recordRoot -Recurse -Force'),
    );
    expect(runner.indexOf('Remove-Item -LiteralPath $recordRoot -Recurse -Force')).toBeLessThan(
      runner.indexOf('write-wpr-energy-report.mjs'),
    );
    expect(runner.indexOf('write-wpr-energy-report.mjs')).toBeLessThan(
      runner.indexOf('The workstation workload failed with exit code'),
    );
    expect(runner).toContain("$recordingTempRoot = Join-Path $recordRoot 'staging'");
    expect(runner).toContain("'-recordtempto', $recordingTempRoot");
    expect(runner).not.toContain("'-recordtempto', $recordRoot");
    expect(
      runner.match(
        /Stop-ProjectEventCollector -Logman \$logman -CollectorName \$eventCollectorName/gu,
      ),
    ).toHaveLength(2);
    expect(runner.lastIndexOf('Remove-Item -LiteralPath $analysisRoot -Recurse -Force')).toBeGreaterThan(
      runner.indexOf('Invoke-Checked -Executable $wpr'),
    );
    expect(profile.match(/<EventProvider\s+Id=/gu)).toHaveLength(2);
    expect(profile).toContain('ddcc3826-a68a-4e0d-bcfd-9c06c27c6948');
    expect(profile).toContain('306c4e0b-e148-543d-315b-c618eb93157c');
    expect(profile).toContain('<BufferSize Value="64" />');
    expect(profile).toContain('<Buffers Value="8" />');
    expect(profile).not.toContain('<SystemCollector');
  });

  it('writes a sanitized fail-closed report from a bounded tracerpt export', async () => {
    const temporaryRoot = await mkdtemp(resolve(tmpdir(), 'infinite-viewer-wpr-energy-test-'));
    const csvPath = resolve(temporaryRoot, 'energy-events.csv');
    const processSnapshotPath = resolve(temporaryRoot, 'process-ids.json');
    const benchmarkPath = resolve(temporaryRoot, 'benchmark.json');
    const outputPath = resolve(temporaryRoot, 'report.json');
    const gitSha = 'a'.repeat(40);
    const machine = 'fixture-windows-machine';
    await Promise.all([
      copyFile(resolve(import.meta.dirname, 'fixtures', 'wpr-energy', 'attributed.csv'), csvPath),
      writeFile(processSnapshotPath, JSON.stringify(namedProcessSnapshot), 'utf8'),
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
        '--tracerpt-csv',
        csvPath,
        '--process-snapshot',
        processSnapshotPath,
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
      expect(report.schemaVersion).toBe(2);
      expect(report.energyGateClosed).toBe(false);
      expect(report.trace).toMatchObject({
        exporter: 'tracerpt',
        csvDocumentCount: 1,
        rawTraceRetained: false,
        recorderVersion: '10.0.28000.1 (WinBuild.160101.0800)',
        profile: 'InfiniteViewerEnergy',
        instanceName: 'InfiniteViewerEnergyGate',
      });
      expect(report.system.measurementAvailable).toBe(true);
      expect(report.limitations).toEqual([
        'E3 process energy exposes app names without exact process identifiers',
      ]);
      expect(JSON.stringify(report)).not.toContain('4100');
      expect(JSON.stringify(report)).not.toContain('infinite-viewer.exe');
    } finally {
      await rm(temporaryRoot, { recursive: true, force: true });
    }
  });
});
