import { spawn } from 'node:child_process';
import { access } from 'node:fs/promises';

const bundlePath = process.env['INFINITE_VIEWER_E2E_APP_BUNDLE'];
if (!bundlePath) throw new Error('INFINITE_VIEWER_E2E_APP_BUNDLE is required by the macOS E2E launcher.');
await access(bundlePath);

const forwardedVariables = [
  'TAURI_WEBDRIVER_PORT',
  'WDIO_EMBEDDED_SERVER',
  'INFINITE_VIEWER_TEST_PROFILE_ROOT',
  'INFINITE_VIEWER_MEDIA_WORKER_PATH',
  'ATLAS_MEDIA_WORKER_PATH',
  'RUST_BACKTRACE',
];
const launchArguments = ['-W', '-n', '-F'];
for (const variableName of forwardedVariables) {
  const value = process.env[variableName];
  if (value !== undefined) launchArguments.push('--env', `${variableName}=${value}`);
}
launchArguments.push(bundlePath);

const application = spawn('/usr/bin/open', launchArguments, { stdio: 'inherit' });
application.once('error', (error) => {
  throw error;
});
application.once('exit', (code, signal) => {
  if (signal) console.error(`macOS E2E app launcher stopped by ${signal}.`);
  process.exitCode = code ?? 1;
});
