import { execFile } from 'node:child_process';
import { promisify } from 'node:util';

const execFileAsync = promisify(execFile);

export async function readDesktopSessionState({ platform = process.platform, execute = execFileAsync } = {}) {
  if (platform !== 'darwin') return { platform, screenLocked: null, probe: 'not-applicable' };
  try {
    const { stdout } = await execute('/usr/sbin/ioreg', ['-n', 'Root', '-d1', '-l'], {
      encoding: 'utf8',
      timeout: 2_000,
      maxBuffer: 1024 * 1024,
    });
    // Keep only the root console flag. The registry also contains private account/session fields.
    const flags = [...stdout.matchAll(/^\s*"IOConsoleLocked"\s*=\s*(Yes|No)\s*$/gmu)];
    if (flags.length === 1) return { platform, screenLocked: flags[0][1] === 'Yes', probe: 'ok' };
  } catch {
    // Do not retain stdout/stderr or a subprocess exception containing registry/account data.
  }
  return { platform, screenLocked: null, probe: 'unavailable' };
}

export async function assertDesktopSessionAvailable(options) {
  const state = await readDesktopSessionState(options);
  if (state.platform === 'darwin' && state.screenLocked !== false) {
    const reason = state.screenLocked ? 'macOS session is locked' : 'macOS session state is unavailable';
    throw new Error(`Native desktop E2E cannot run: ${reason}. An unlocked interactive session is required.`);
  }
  return state;
}
