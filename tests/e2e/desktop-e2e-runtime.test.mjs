import { createServer } from 'node:net';
import { afterEach, describe, expect, it } from 'vitest';

import { desktopDriverEnvironment, findAvailableDesktopDriverPort } from './scripts/desktop-e2e-runtime.mjs';

let occupiedServer;

afterEach(async () => {
  if (!occupiedServer?.listening) return;
  await new Promise((resolve, reject) =>
    occupiedServer.close((error) => (error ? reject(error) : resolve())),
  );
  occupiedServer = undefined;
});

describe('desktop E2E runtime', () => {
  it('routes WebDriver sessions and direct Tauri evaluation to the same port', () => {
    expect(desktopDriverEnvironment(49_152, { EXISTING: 'kept' })).toEqual({
      EXISTING: 'kept',
      INFINITE_VIEWER_E2E_DRIVER_PORT: '49152',
      TAURI_WEBDRIVER_PORT: '49152',
    });
    expect(() => desktopDriverEnvironment(0, {})).toThrow(/integer between 1 and 65535/u);
  });

  it('does not reuse the legacy driver port when another process owns it', async () => {
    occupiedServer = createServer();
    await new Promise((resolve, reject) => {
      occupiedServer.once('error', (error) => {
        if (error?.code === 'EADDRINUSE') resolve();
        else reject(error);
      });
      occupiedServer.listen({ host: '127.0.0.1', port: 4445, exclusive: true }, resolve);
    });

    const port = await findAvailableDesktopDriverPort();

    expect(port).toBeGreaterThan(0);
    expect(port).toBeLessThanOrEqual(65_535);
    expect(port).not.toBe(4445);
  });
});
