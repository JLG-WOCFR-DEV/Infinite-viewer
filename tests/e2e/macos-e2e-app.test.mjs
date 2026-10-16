import { join } from 'node:path';
import { describe, expect, it, vi } from 'vitest';

import {
  macosE2eBundlePath,
  macosE2eProcessIds,
  stopMacosE2eAppProcesses,
} from './scripts/macos-e2e-app.mjs';

const repositoryRoot = '/Volumes/Dev/Code/Image-viewer';
const e2eExecutable = join(macosE2eBundlePath(repositoryRoot), 'Contents/MacOS/infinite-viewer');

describe('macOS E2E application lifecycle', () => {
  it('selects the exact E2E bundle executable including startup arguments', () => {
    const processTable = [
      `  42 ${e2eExecutable}`,
      `  43 ${e2eExecutable}-media-worker --parallel 4`,
      '  44 /Applications/Infinite Viewer.app/Contents/MacOS/infinite-viewer',
      `  45 ${e2eExecutable} --unexpected-argument`,
    ].join('\n');

    expect(macosE2eProcessIds(processTable, repositoryRoot)).toEqual([42, 45]);
  });

  it('terminates and waits for every exact orphan before relaunch', async () => {
    const terminate = vi.fn();
    const waitForExit = vi.fn(async () => undefined);

    await expect(
      stopMacosE2eAppProcesses(repositoryRoot, {
        platform: 'darwin',
        processTable: async () => `  42 ${e2eExecutable}\n  46 ${e2eExecutable}\n`,
        terminate,
        waitForExit,
      }),
    ).resolves.toEqual([42, 46]);
    expect(terminate.mock.calls).toEqual([[42], [46]]);
    expect(waitForExit).toHaveBeenCalledTimes(2);
  });
});
