import { describe, expect, it } from 'vitest';

import {
  DIAGNOSTIC_LOG_LIMIT,
  appendDiagnosticEntry,
  countDiagnosticLevels,
  formatDiagnosticArguments,
  formatDiagnosticLine,
  formatDiagnosticValue,
} from './diagnostic-log';
import { formatDiagnosticReport } from './diagnostic-report';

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
    const first = appendDiagnosticEntry([], { atMs: 1_700_000_000_000, level: 'error', source: 'console', message: 'Viewport synchronization failed' }, 1);
    const second = appendDiagnosticEntry(first.entries, { atMs: 1_700_000_000_100, level: 'warn', source: 'console', message: 'Cached preview was invalid' }, first.nextId);

    expect(countDiagnosticLevels(second.entries)).toEqual({ errors: 1, warnings: 1 });
    expect(formatDiagnosticLine(second.entries[0]!)).toContain('ERROR');

    const report = formatDiagnosticReport(
      {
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
        rendererBackend: 'dx12',
        rendererAdapter: 'test-gpu',
        instanceCount: 3,
        lastFrameCpuMs: 1.25,
      },
      second.entries,
    );

    expect(report).toContain('Catalogue ready · 3 images');
    expect(report).toContain('Renderer dx12');
    expect(report).toContain('Viewport synchronization failed');
    expect(report).not.toMatch(/data:image|base64,/i);
  });
});