import type { Server } from 'node:http';

export interface BrowserE2EServer {
  readonly port: number;
  readonly close: () => Promise<void>;
}

export function listenBrowserE2EServer(server: {
  readonly listen: () => Promise<unknown>;
  readonly close: () => Promise<void>;
  readonly httpServer: Pick<Server, 'address'> | null;
}): Promise<BrowserE2EServer>;
export function startBrowserE2EServer(root: string, port?: number): Promise<BrowserE2EServer>;
