import { once } from 'node:events';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { listenBrowserE2EServer, startBrowserE2EServer } from './browser-e2e-server.mjs';

describe('browser E2E server ownership', () => {
  let root: string;

  beforeEach(async () => {
    root = await mkdtemp(join(tmpdir(), 'viewer-e2e-server-'));
    await mkdir(join(root, 'public'));
    await writeFile(join(root, 'public', 'owned.txt'), 'viewer-owned');
    // Keep the fixture independent from the repository and host Vite configuration.
    await writeFile(join(root, 'vite.config.mjs'), 'export default { logLevel: "silent" };');
  });

  afterEach(async () => {
    await rm(root, { recursive: true, force: true });
  });

  it('uses the bound ephemeral port and closes its own listener', async () => {
    const owned = await startBrowserE2EServer(root);
    const url = `http://127.0.0.1:${owned.port}/owned.txt`;
    try {
      expect(owned.port).toBeGreaterThan(0);
      expect(await (await fetch(url)).text()).toBe('viewer-owned');
    } finally {
      await owned.close();
    }
    await expect(fetch(url)).rejects.toThrow('fetch failed');
  });

  it('rejects a port held by a foreign HTTP 200 server without stopping it or falling back', async () => {
    const foreign = createServer((_request, response) => response.end('foreign-application'));
    foreign.listen(0, '127.0.0.1');
    await once(foreign, 'listening');
    const address = foreign.address();
    if (!address || typeof address === 'string') throw new Error('Foreign fixture did not bind');
    const url = `http://127.0.0.1:${address.port}`;
    try {
      await expect(startBrowserE2EServer(root, address.port)).rejects.toThrow('already in use');
      expect(await (await fetch(url)).text()).toBe('foreign-application');
    } finally {
      await new Promise<void>((resolve, reject) => {
        foreign.close((error) => (error ? reject(error) : resolve()));
        foreign.closeAllConnections();
      });
    }
  });

  it('cleans up an owned server that fails before readiness and preserves the failure', async () => {
    const failure = new Error('startup failed');
    const server = {
      listen: vi.fn<() => Promise<void>>().mockRejectedValue(failure),
      close: vi.fn<() => Promise<void>>().mockResolvedValue(undefined),
      httpServer: null,
    };
    await expect(listenBrowserE2EServer(server)).rejects.toBe(failure);
    expect(server.close).toHaveBeenCalledOnce();
  });

  it('rejects a server that finishes startup without owning a TCP listener', async () => {
    const server = {
      listen: vi.fn<() => Promise<void>>().mockResolvedValue(undefined),
      close: vi.fn<() => Promise<void>>().mockResolvedValue(undefined),
      httpServer: null,
    };
    await expect(listenBrowserE2EServer(server)).rejects.toThrow('did not bind a TCP port');
    expect(server.close).toHaveBeenCalledOnce();
  });
});
