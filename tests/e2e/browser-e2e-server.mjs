import { createServer } from 'vite';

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
  const server = await createServer({
    root,
    mode: 'e2e',
    server: { host: '127.0.0.1', port, strictPort: true },
  });
  return listenBrowserE2EServer(server);
}
