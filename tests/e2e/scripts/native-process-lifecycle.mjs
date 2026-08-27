import { setTimeout as delay } from 'node:timers/promises';

function processIsRunning(processId) {
  try {
    process.kill(processId, 0);
    return true;
  } catch (error) {
    if (typeof error === 'object' && error !== null && Reflect.get(error, 'code') === 'ESRCH') {
      return false;
    }
    if (typeof error === 'object' && error !== null && Reflect.get(error, 'code') === 'EPERM') {
      return true;
    }
    throw error;
  }
}

export async function waitForProcessExit(
  processId,
  {
    phase = 'native E2E',
    timeoutMs = 15_000,
    pollIntervalMs = 50,
    isRunning = processIsRunning,
    wait = delay,
  } = {},
) {
  if (!Number.isInteger(processId) || processId <= 0) {
    throw new TypeError(`Invalid ${phase} process identifier: ${String(processId)}`);
  }
  const deadline = Date.now() + timeoutMs;
  while (isRunning(processId)) {
    if (Date.now() >= deadline) {
      throw new Error(`${phase} application process ${processId} did not exit within ${timeoutMs} ms`);
    }
    // The application can outlive WebDriverIO briefly while native windows and workers are released.
    // oxlint-disable-next-line eslint/no-await-in-loop -- Process teardown must settle before relaunch.
    await wait(pollIntervalMs);
  }
}
