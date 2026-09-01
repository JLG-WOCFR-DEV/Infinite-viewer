import { createServer } from 'node:net';

export function desktopDriverEnvironment(port, environment = process.env) {
  if (!Number.isInteger(port) || port < 1 || port > 65_535) {
    throw new RangeError(`Desktop WebDriver port must be an integer between 1 and 65535; received ${port}`);
  }
  const value = String(port);
  return {
    ...environment,
    INFINITE_VIEWER_E2E_DRIVER_PORT: value,
    TAURI_WEBDRIVER_PORT: value,
  };
}

export async function findAvailableDesktopDriverPort() {
  const server = createServer();
  try {
    await new Promise((resolve, reject) => {
      server.once('error', reject);
      server.listen({ host: '127.0.0.1', port: 0, exclusive: true }, resolve);
    });
    const address = server.address();
    if (typeof address !== 'object' || address === null || !Number.isInteger(address.port)) {
      throw new Error('Unable to allocate a loopback port for the desktop WebDriver.');
    }
    return address.port;
  } finally {
    if (server.listening) {
      await new Promise((resolve, reject) => server.close((error) => (error ? reject(error) : resolve())));
    }
  }
}
