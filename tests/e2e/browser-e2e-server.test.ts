import { once } from 'node:events';
import { access, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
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
    await writeFile(
      join(root, 'vite.config.mjs'),
      `import { writeFileSync } from 'node:fs';
       export default {
         logLevel: 'silent',
         plugins: [{ name: 'record-fixture-cache', configResolved(config) {
           writeFileSync(new URL('./cache-path.txt', import.meta.url), config.cacheDir);
         } }],
       };`,
    );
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
      expect(() => owned.assertHealthy()).not.toThrow();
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
      const cache = await readFile(join(root, 'cache-path.txt'), 'utf8');
      await expect(access(cache)).rejects.toMatchObject({ code: 'ENOENT' });
      expect(await (await fetch(url)).text()).toBe('foreign-application');
    } finally {
      await new Promise<void>((resolve, reject) => {
        foreign.close((error) => (error ? reject(error) : resolve()));
        foreign.closeAllConnections();
      });
    }
  });

  it('starts with an empty cache for each run and removes only its owned cache on close', async () => {
    const foreignCache = join(root, '.cache', 'foreign-cache');
    await mkdir(foreignCache, { recursive: true });
    await writeFile(join(foreignCache, 'keep.js'), 'foreign cache');
    const first = await startBrowserE2EServer(root);
    const firstCache = await readFile(join(root, 'cache-path.txt'), 'utf8');
    try {
      await mkdir(firstCache, { recursive: true });
      await writeFile(join(firstCache, 'stale-chunk.js'), 'previous run');
    } finally {
      await first.close();
    }
    const second = await startBrowserE2EServer(root);
    const secondCache = await readFile(join(root, 'cache-path.txt'), 'utf8');
    try {
      await expect(access(join(secondCache, 'stale-chunk.js'))).rejects.toMatchObject({ code: 'ENOENT' });
      expect(await (await fetch(`http://127.0.0.1:${second.port}/owned.txt`)).text()).toBe('viewer-owned');
    } finally {
      await second.close();
    }
    await expect(access(firstCache)).rejects.toMatchObject({ code: 'ENOENT' });
    await expect(access(secondCache)).rejects.toMatchObject({ code: 'ENOENT' });
    expect(await readFile(join(foreignCache, 'keep.js'), 'utf8')).toBe('foreign cache');
  });

  it('reports compilation failures even when later requests succeed and still closes cleanly', async () => {
    await writeFile(join(root, 'broken.ts'), 'export const = ;');
    const owned = await startBrowserE2EServer(root);
    const url = `http://127.0.0.1:${owned.port}`;
    try {
      expect((await fetch(`${url}/broken.ts`)).status).toBe(500);
      expect(await (await fetch(`${url}/owned.txt`)).text()).toBe('viewer-owned');
      expect(() => owned.assertHealthy()).toThrow('Vite reported errors during browser E2E');
    } finally {
      await owned.close();
    }
    await expect(fetch(`${url}/owned.txt`)).rejects.toThrow('fetch failed');
  });

  it('rejects an automatic page reload even when HTTP requests finish successfully', async () => {
    await writeFile(
      join(root, 'vite.config.mjs'),
      `export default { logLevel: 'silent', plugins: [{
        name: 'fixture-reload', configureServer(server) {
          server.middlewares.use('/reload', (_request, response) => {
            server.environments.client.hot.send({ type: 'full-reload' });
            response.end('reload-sent');
          });
        },
      }] };`,
    );
    const owned = await startBrowserE2EServer(root);
    try {
      expect(await (await fetch(`http://127.0.0.1:${owned.port}/reload`)).text()).toBe('reload-sent');
      expect(() => owned.assertHealthy()).toThrow('Vite requested full-page reloads during browser E2E');
    } finally {
      await owned.close();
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
