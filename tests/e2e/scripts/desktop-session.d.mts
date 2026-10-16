export interface DesktopSessionState {
  readonly platform: string;
  readonly screenLocked: boolean | null;
  readonly probe: 'ok' | 'unavailable' | 'not-applicable';
}

export function readDesktopSessionState(): Promise<DesktopSessionState>;
export function assertDesktopSessionAvailable(): Promise<DesktopSessionState>;
