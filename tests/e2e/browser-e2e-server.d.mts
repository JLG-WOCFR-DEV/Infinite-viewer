import type { Server } from 'node:http';

export interface BrowserE2EListener {
  readonly port: number;
  readonly close: () => Promise<void>;
}

export interface BrowserE2EServer extends BrowserE2EListener {
  readonly assertHealthy: () => void;
}

export function listenBrowserE2EServer(server: {
  readonly listen: () => Promise<unknown>;
  readonly close: () => Promise<void>;
  readonly httpServer: Pick<Server, 'address'> | null;
}): Promise<BrowserE2EListener>;
export function startBrowserE2EServer(root: string, port?: number): Promise<BrowserE2EServer>;
