import { describe, expect, it } from 'vitest';

import {
  DIAGNOSTIC_LOG_LIMIT,
  appendDiagnosticEntry,
  countDiagnosticLevels,
  formatDiagnosticArguments,
  formatDiagnosticLine,
  formatDiagnosticValue,
} from './diagnostic-log';
import { diagnosticReportFileName, formatDiagnosticReport } from './diagnostic-report';

describe('diagnostic log', () => {
  it('serializes errors and drops a bounded oldest prefix', () => {
    const error = new Error('ingest failed');
    expect(formatDiagnosticValue(error)).toContain('ingest failed');
    expect(formatDiagnosticArguments(['Preview', error])).toContain('Preview');

    let entries: ReturnType<typeof appendDiagnosticEntry>['entries'] = [];
    let nextId = 1;
    for (let index = 0; index < DIAGNOSTIC_LOG_LIMIT + 5; index += 1) {
      const next = appendDiagnosticEntry(
        entries,
        { atMs: 1_700_000_000_000 + index, level: 'info', source: 'test', message: `ligne ${index}` },
        nextId,
      );
      entries = next.entries;
      nextId = next.nextId;
    }

    expect(entries).toHaveLength(DIAGNOSTIC_LOG_LIMIT);
    expect(entries[0]?.message).toBe('ligne 5');
    expect(entries.at(-1)?.message).toBe(`ligne ${DIAGNOSTIC_LOG_LIMIT + 4}`);
  });

  it('counts levels and formats a pasteable report without source pixels', () => {
    const first = appendDiagnosticEntry(
      [],
      {
        atMs: 1_700_000_000_000,
        level: 'error',
        source: 'console',
        message: 'Viewport synchronization failed',
      },
      1,
    );
    const second = appendDiagnosticEntry(
      first.entries,
      { atMs: 1_700_000_000_100, level: 'warn', source: 'console', message: 'Cached preview was invalid' },
      first.nextId,
    );

    expect(countDiagnosticLevels(second.entries)).toEqual({ errors: 1, warnings: 1 });
    expect(formatDiagnosticLine(second.entries[0]!)).toContain('ERROR');

    const report = formatDiagnosticReport(
      {
        runtime: 'tauri',
        libraryStatus: 'ready',
        libraryTotal: 3,
        libraryError: null,
        scanIssueCount: 0,
        selectedCount: 1,
        mediaHealth: 'ready',
        mediaAvailable: true,
        mediaActiveJobs: 0,
        mediaQueuedJobs: 0,
        mediaCompletedJobs: 0,
        mediaFailedJobs: 0,
        mediaRestartCount: 0,
        rendererReady: true,
        rendererBackend: 'dx12',
        rendererAdapter: 'test-gpu',
        instanceCount: 3,
        frameIndex: 12,
        lastFrameCpuMs: 1.25,
        probe: {
          sceneRevision: 4,
          visibleCount: 0,
          overscanCount: 0,
          candidateCount: 0,
          assetCount: 3,
          displayed: {
            itemId: 'item-photo',
            fileName: 'photo.jpg',
            sourceWidth: 6000,
            sourceHeight: 4000,
            requestedLods: [160, 640, 1280, 4096],
            lods: [{ lod: 160, origin: 'cache' }],
            gpu: null,
          },
        },
      },
      second.entries,
    );

    expect(report).toContain('Runtime tauri (fenêtre native)');
    expect(report).toContain('Catalogue ready · 3 images');
    expect(report).toContain('Renderer prêt · dx12');
    expect(report).toContain('visibles 0');
    expect(report).toContain('Affichage photo.jpg · source 6000×4000');
    expect(report).toContain('Viewport synchronization failed');
    expect(report).not.toMatch(/data:image|base64,/i);
    expect(diagnosticReportFileName(1_700_000_000_000)).toBe('infinite-viewer-diagnostic-1700000000000.txt');
  });
});
