import { execFile } from 'node:child_process';
import { chmod, copyFile, mkdir, rm, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { promisify } from 'node:util';

import { waitForProcessExit } from './native-process-lifecycle.mjs';
import { assertDesktopSessionAvailable } from './desktop-session.mjs';

const execFileAsync = promisify(execFile);

const infoPlist = `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>English</string>
  <key>CFBundleDisplayName</key>
  <string>Infinite Viewer E2E</string>
  <key>CFBundleExecutable</key>
  <string>infinite-viewer</string>
  <key>CFBundleIdentifier</key>
  <string>fr.jlgwocfr.infinite-viewer.e2e</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Infinite Viewer E2E</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.0.1</string>
  <key>CFBundleVersion</key>
  <string>0.0.1</string>
  <key>LSBackgroundOnly</key>
  <false/>
  <key>LSUIElement</key>
  <false/>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
</dict>
</plist>
`;

export function macosE2eBundlePath(repositoryRoot) {
  return resolve(repositoryRoot, 'target/debug/e2e-bundle/Infinite Viewer E2E.app');
}

export function macosE2eProcessIds(processTable, repositoryRoot) {
  const executable = join(macosE2eBundlePath(repositoryRoot), 'Contents/MacOS/infinite-viewer');
  const processIds = [];
  for (const line of processTable.split('\n')) {
    const match = line.match(/^\s*(\d+)\s+(.+?)\s*$/u);
    if (match?.[2] !== executable && !match?.[2]?.startsWith(`${executable} `)) continue;
    const processId = Number(match[1]);
    if (Number.isInteger(processId) && processId > 0) processIds.push(processId);
  }
  return processIds;
}

async function readProcessTable() {
  const { stdout } = await execFileAsync('/bin/ps', ['-ax', '-o', 'pid=,command=']);
  return stdout;
}

function terminateProcess(processId) {
  try {
    process.kill(processId, 'SIGTERM');
  } catch (error) {
    if (typeof error === 'object' && error !== null && Reflect.get(error, 'code') === 'ESRCH') return;
    throw error;
  }
}

export async function stopMacosE2eAppProcesses(
  repositoryRoot,
  {
    platform = process.platform,
    processTable = readProcessTable,
    terminate = terminateProcess,
    waitForExit = waitForProcessExit,
  } = {},
) {
  if (platform !== 'darwin') return [];
  const processIds = macosE2eProcessIds(await processTable(), repositoryRoot);
  for (const processId of processIds) terminate(processId);
  await Promise.all(
    processIds.map((processId) => waitForExit(processId, { phase: 'macOS E2E cleanup', timeoutMs: 15_000 })),
  );
  return processIds;
}

export async function prepareMacosE2eApp(repositoryRoot, desktopBinaryPath) {
  if (process.platform !== 'darwin') return null;
  await assertDesktopSessionAvailable();

  const bundlePath = macosE2eBundlePath(repositoryRoot);
  const contentsPath = join(bundlePath, 'Contents');
  const executableDirectory = join(contentsPath, 'MacOS');
  const bundledExecutable = join(executableDirectory, 'infinite-viewer');
  const workerExecutable = join(dirname(desktopBinaryPath), 'infinite-viewer-media-worker');
  const bundledWorkerExecutable = join(executableDirectory, 'infinite-viewer-media-worker');
  await rm(bundlePath, { recursive: true, force: true });
  await mkdir(executableDirectory, { recursive: true });
  await Promise.all([
    copyFile(desktopBinaryPath, bundledExecutable),
    copyFile(workerExecutable, bundledWorkerExecutable),
  ]);
  await Promise.all([chmod(bundledExecutable, 0o755), chmod(bundledWorkerExecutable, 0o755)]);
  await writeFile(join(contentsPath, 'Info.plist'), infoPlist, 'utf8');
  await execFileAsync('/usr/bin/codesign', ['--force', '--deep', '--sign', '-', bundlePath]);
  return bundlePath;
}
