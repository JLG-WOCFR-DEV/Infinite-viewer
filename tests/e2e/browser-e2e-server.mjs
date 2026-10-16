import { createServer } from 'vite';
import { mkdir, mkdtemp, rm } from 'node:fs/promises';
import { join } from 'node:path';

// Await the server we own, never a successful HTTP response from an unrelated listener.
export async function listenBrowserE2EServer(server) {
  try {
    await server.listen();
    const address = server.httpServer?.address();
    if (!address || typeof address === 'string' || address.port < 1) {
      throw new Error('Browser E2E server did not bind a TCP port');
    }
    return { port: address.port, close: () => server.close() };
  } catch (error) {
    await server.close();
    throw error;
  }
}

export async function startBrowserE2EServer(root, port = 0) {
  // Every campaign exercises a cold bootstrap, even when checkouts share node_modules.
  // Keep prebundled dependencies under node_modules so source-transform plugins skip them.
  const cacheRoot = join(root, 'node_modules', '.vite-e2e');
  await mkdir(cacheRoot, { recursive: true });
  const cacheDir = await mkdtemp(join(cacheRoot, 'browser-e2e-'));
  try {
    const server = await createServer({
      root,
      cacheDir,
      mode: 'e2e',
      server: { host: '127.0.0.1', port, strictPort: true },
    });
    const errors = [];
    let errorCount = 0;
    const logError = server.config.logger.error.bind(server.config.logger);
    server.config.logger.error = (message, options) => {
      errorCount += 1;
      if (errors.length < 3) errors.push(message);
      logError(message, options);
    };
    let reloadCount = 0;
    const channel = server.environments.client.hot;
    const send = channel.send.bind(channel);
    channel.send = (...args) => {
      if (args[0]?.type === 'full-reload') reloadCount += 1;
      return send(...args);
    };
    const owned = await listenBrowserE2EServer(server);
    return {
      port: owned.port,
      assertHealthy: () => {
        if (errorCount > 0) {
          throw new Error(`Vite reported errors during browser E2E (${errorCount}):\n${errors.join('\n')}`);
        }
        if (reloadCount > 0) {
          throw new Error(`Vite requested full-page reloads during browser E2E (${reloadCount})`);
        }
      },
      close: async () => {
        try {
          await owned.close();
        } finally {
          await rm(cacheDir, { recursive: true, force: true });
        }
      },
    };
  } catch (error) {
    await rm(cacheDir, { recursive: true, force: true });
    throw error;
  }
}
