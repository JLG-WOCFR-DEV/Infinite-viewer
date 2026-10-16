import { describe, expect, it, vi } from 'vitest';

import { assertDesktopSessionAvailable, readDesktopSessionState } from './scripts/desktop-session.mjs';

describe('native desktop session prerequisite', () => {
  it('rejects a locked console before attempting native interactions', async () => {
    const execute = vi.fn(async () => ({ stdout: '      "IOConsoleLocked" = Yes\n' }));
    const options = { platform: 'darwin', execute };
    await expect(readDesktopSessionState(options)).resolves.toEqual({
      platform: 'darwin',
      screenLocked: true,
      probe: 'ok',
    });
    await expect(assertDesktopSessionAvailable(options)).rejects.toThrow('macOS session is locked');
    expect(execute).toHaveBeenCalledWith('/usr/sbin/ioreg', ['-n', 'Root', '-d1', '-l'], {
      encoding: 'utf8',
      timeout: 2_000,
      maxBuffer: 1024 * 1024,
    });
  });

  it('accepts the explicit unlocked flag without retaining unrelated account fields', async () => {
    const execute = vi.fn(async () => ({
      stdout:
        '"IOConsoleLocked" = No\n"IOConsoleUsers" = ({"private-session" = "do-not-retain", "CGSSessionScreenIsLocked" = Yes})\n',
    }));
    await expect(assertDesktopSessionAvailable({ platform: 'darwin', execute })).resolves.toEqual({
      platform: 'darwin',
      screenLocked: false,
      probe: 'ok',
    });
  });

  it.each(['', '"IOConsoleLocked" = Maybe\n', '"IOConsoleLocked" = No\n"IOConsoleLocked" = Yes\n'])(
    'does not treat missing, malformed or ambiguous flags as an unlocked console (%j)',
    async (stdout) => {
      const options = { platform: 'darwin', execute: async () => ({ stdout }) };
      await expect(readDesktopSessionState(options)).resolves.toEqual({
        platform: 'darwin',
        screenLocked: null,
        probe: 'unavailable',
      });
      await expect(assertDesktopSessionAvailable(options)).rejects.toThrow('state is unavailable');
    },
  );

  it('does not expose subprocess output if the registry probe fails or times out', async () => {
    const execute = vi.fn(async () => {
      throw new Error('private-session-output');
    });
    const options = { platform: 'darwin', execute };
    await expect(readDesktopSessionState(options)).resolves.toEqual({
      platform: 'darwin',
      screenLocked: null,
      probe: 'unavailable',
    });
    await expect(assertDesktopSessionAvailable(options)).rejects.toThrow('state is unavailable');
  });

  it.each(['win32', 'linux'])('leaves %s to its platform qualification', async (platform) => {
    const execute = vi.fn();
    await expect(assertDesktopSessionAvailable({ platform, execute })).resolves.toEqual({
      platform,
      screenLocked: null,
      probe: 'not-applicable',
    });
    expect(execute).not.toHaveBeenCalled();
  });
});
