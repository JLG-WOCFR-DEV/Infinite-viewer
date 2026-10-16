import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { Channel } from '@tauri-apps/api/core';
import { Effect } from 'effect';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import {
  readSourceScanSettings,
  setSourceScanDepth,
  readSourceScans,
  cancelSourceScans,
  scanSource,
} from './source-scan-service';

const ROOT = '00000000-0000-4000-8000-000000000001';
const OTHER = '00000000-0000-4000-8000-000000000002';
const GRANT = '00000000-0000-4000-8000-000000000003';
const GENERATION = '00000000-0000-4000-8000-000000000004';
const scanRequest = { rootId: ROOT, scanId: OTHER, folderGrantId: GRANT };
const progress = {
  rootId: ROOT,
  scanId: OTHER,
  processedCount: 1,
  totalCount: 1,
  discoveredCount: 1,
  skippedCount: 0,
  issueCount: 0,
  committedCount: 1,
  completed: true,
  recoveredFromScanId: null,
};
const scanResult = {
  generationId: GENERATION,
  result: {
    rootId: ROOT,
    scanId: OTHER,
    rootPath: 'Source',
    discoveredCount: 1,
    skippedCount: 0,
    issueCount: 0,
    removedLocationCount: 0,
    recoveredFromScanId: null,
    issues: [],
  },
};

beforeEach(() => Object.defineProperty(globalThis, 'window', { configurable: true, value: globalThis }));
afterEach(() => clearMocks());

describe('source scan IPC', () => {
  it('reads queued generations and cancels only the requested source', async () => {
    const states = [{ rootId: ROOT, scanId: OTHER, generationId: GENERATION, state: 'queued' }];
    const cancellation = {
      rootId: ROOT,
      requests: [{ ...states[0], state: 'cancelling' }],
      discardedGrantCount: 1,
    };
    const calls: Array<{ command: string; args: unknown }> = [];
    mockIPC((command, args) => {
      calls.push({ command, args });
      return command === 'library_source_scan_snapshot' ? states : cancellation;
    });
    await expect(Effect.runPromise(readSourceScans())).resolves.toEqual(states);
    await expect(Effect.runPromise(cancelSourceScans(ROOT))).resolves.toEqual(cancellation);
    expect(calls).toEqual([
      { command: 'library_source_scan_snapshot', args: {} },
      { command: 'library_cancel_source_scan', args: { rootId: ROOT } },
    ]);
  });
  it('validates cancellation before IPC and rejects another source acknowledgement', async () => {
    let calls = 0;
    mockIPC(() => {
      calls += 1;
      return { rootId: OTHER, requests: [], discardedGrantCount: 0 };
    });
    await expect(Effect.runPromise(cancelSourceScans('/source'))).rejects.toThrow(/UUID/u);
    expect(calls).toBe(0);
    await expect(Effect.runPromise(cancelSourceScans(ROOT))).rejects.toThrow('autre source');
  });
  it('receives typed source progress and a distinct native generation', async () => {
    const received: unknown[] = [];
    let channel: Channel | null = null;
    mockIPC((_command, args) => {
      const candidate = Reflect.get(args ?? {}, 'onProgress');
      if (!(candidate instanceof Channel)) throw new Error('Missing progress channel');
      channel = candidate;
      candidate.onmessage(progress);
      return scanResult;
    });
    await expect(
      Effect.runPromise(scanSource(scanRequest, (value) => received.push(value))),
    ).resolves.toEqual(scanResult);
    expect(received).toEqual([progress]);
    (channel as Channel | null)?.onmessage(progress);
    expect(received).toHaveLength(1);
  });
  it.each([
    { ...progress, rootId: GRANT },
    { ...progress, scanId: GRANT },
    { ...progress, processedCount: -1 },
  ])('rejects malformed or cross-source progress %#', async (invalid) => {
    mockIPC((_command, args) => {
      const channel = Reflect.get(args ?? {}, 'onProgress');
      if (!(channel instanceof Channel)) throw new Error('Missing progress channel');
      channel.onmessage(invalid);
      return scanResult;
    });
    await expect(Effect.runPromise(scanSource(scanRequest, () => undefined))).rejects.toThrow(
      'progression reçue',
    );
  });
  it.each([
    { ...scanResult, result: { ...scanResult.result, rootId: GRANT } },
    { ...scanResult, result: { ...scanResult.result, scanId: GRANT } },
  ])('rejects another source or scan result %#', async (invalid) => {
    mockIPC(() => invalid);
    await expect(Effect.runPromise(scanSource(scanRequest, () => undefined))).rejects.toThrow(
      'autre analyse',
    );
  });
  it('reads a typed preference using only the selected source identifier', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_read_source_scan_settings');
      expect(args).toEqual({ rootId: ROOT });
      return { rootId: ROOT, depth: 'recursive' };
    });
    await expect(Effect.runPromise(readSourceScanSettings(ROOT))).resolves.toEqual({
      rootId: ROOT,
      depth: 'recursive',
    });
  });

  it('returns a validated opaque rescan grant without a filesystem path', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_set_source_scan_depth');
      expect(args).toEqual({ rootId: ROOT, depth: 'recursive' });
      return { rootId: ROOT, depth: 'recursive', folderGrantId: GRANT };
    });
    await expect(Effect.runPromise(setSourceScanDepth(ROOT, 'recursive'))).resolves.toEqual({
      rootId: ROOT,
      depth: 'recursive',
      folderGrantId: GRANT,
    });
  });

  it('rejects responses belonging to another source or a different requested scope', async () => {
    mockIPC(() => ({ rootId: OTHER, depth: 'direct' }));
    await expect(Effect.runPromise(readSourceScanSettings(ROOT))).rejects.toThrow('autre dossier');
    mockIPC(() => ({ rootId: ROOT, depth: 'direct', folderGrantId: GRANT }));
    await expect(Effect.runPromise(setSourceScanDepth(ROOT, 'recursive'))).rejects.toThrow(
      'ne correspond pas',
    );
  });

  it('rejects malformed grants and preserves native write failures', async () => {
    mockIPC(() => ({ rootId: ROOT, depth: 'recursive', folderGrantId: '/private/invalid/path' }));
    await expect(Effect.runPromise(setSourceScanDepth(ROOT, 'recursive'))).rejects.toThrow(/UUID/u);
    mockIPC(() => {
      throw new Error('write failed');
    });
    await expect(Effect.runPromise(setSourceScanDepth(ROOT, 'recursive'))).rejects.toThrow(
      'n’a pas pu être enregistrée',
    );
  });
});
